use kernel::{
    AppError, AppResult, ErrorClass, GlobalConfig, ModelSpec, ReasoningEffort, DEFAULT_MODEL_ID,
};
use serde::Deserialize;
use serde_json::Value;

#[derive(Deserialize)]
struct Directory {
    data: Vec<Value>,
}

#[derive(Deserialize)]
struct Metadata {
    #[serde(alias = "displayName", alias = "name")]
    display_name: Option<String>,
    owned_by: Option<String>,
    #[serde(
        alias = "context_length",
        alias = "max_context_tokens",
        alias = "max_model_len"
    )]
    context_window: Option<u32>,
    #[serde(alias = "inputPricePer1k")]
    input_price_per_1k: Option<f64>,
    #[serde(alias = "outputPricePer1k")]
    output_price_per_1k: Option<f64>,
    #[serde(alias = "billingMultiplier")]
    billing_multiplier: Option<f64>,
    #[serde(default)]
    tags: Vec<String>,
}

pub(crate) async fn discover(
    client: &reqwest::Client,
    origin: &str,
    config: &GlobalConfig,
) -> AppResult<ModelSpec> {
    let mut request = client
        .get(format!("{origin}/models"))
        .header("Accept", "application/json");
    if !config.api_key.trim().is_empty() {
        request = request.bearer_auth(config.api_key.trim());
    }
    let response = request
        .send()
        .await
        .map_err(|_| AppError::Gateway("Could not contact the NOEXP model directory".into()))?;
    let status = response.status();
    if !status.is_success() {
        let (code, class) = match status.as_u16() {
            401 | 403 => ("NET-401", ErrorClass::UserFixable),
            429 => ("NET-429", ErrorClass::Transient),
            400..=499 => ("NET-012", ErrorClass::UserFixable),
            _status => ("NET-012", ErrorClass::Transient),
        };
        return Err(AppError::coded(
            code,
            class,
            format!("NOEXP model directory returned HTTP {}", status.as_u16()),
        ));
    }
    let directory: Directory = response
        .json()
        .await
        .map_err(|_| AppError::Gateway("Invalid model directory response".into()))?;
    let row = directory
        .data
        .iter()
        .find(|row| row.get("id").and_then(Value::as_str) == Some(DEFAULT_MODEL_ID))
        .ok_or_else(|| {
            AppError::coded(
                "NET-011",
                ErrorClass::UserFixable,
                "gpt-6.1-terra was absent from the NOEXP model directory",
            )
        })?;
    let meta = Metadata::deserialize(row)
        .map_err(|_| AppError::Gateway("Invalid metadata for gpt-6.1-terra".into()))?;
    for value in [
        meta.billing_multiplier,
        meta.input_price_per_1k,
        meta.output_price_per_1k,
    ]
    .into_iter()
    .flatten()
    {
        if !value.is_finite() || value < 0.0 {
            return Err(AppError::Gateway(
                "Invalid price metadata for gpt-6.1-terra".into(),
            ));
        }
    }
    Ok(ModelSpec {
        id: DEFAULT_MODEL_ID.into(),
        name: match meta.display_name {
            Some(name) if !name.trim().is_empty() => name,
            Some(_) | None => DEFAULT_MODEL_ID.into(),
        },
        provider: match meta.owned_by {
            Some(owner) => owner,
            None => String::new(),
        },
        tags: meta.tags,
        context_window: meta.context_window,
        billing_multiplier: meta.billing_multiplier,
        input_price_per_1k: meta.input_price_per_1k,
        output_price_per_1k: meta.output_price_per_1k,
        is_estimated: matches!(meta.context_window, None | Some(0)),
        supported_efforts: ReasoningEffort::ALL.to_vec(),
    })
}
