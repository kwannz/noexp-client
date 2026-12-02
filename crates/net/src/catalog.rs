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
) -> AppResult<Vec<ModelSpec>> {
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
            400..=499 => ("NET-011", ErrorClass::UserFixable),
            _status => ("NET-011", ErrorClass::Transient),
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
    let mut models = Vec::with_capacity(directory.data.len());
    for row in &directory.data {
        let id = row
            .get("id")
            .and_then(Value::as_str)
            .filter(|id| !id.trim().is_empty())
            .ok_or_else(|| AppError::Gateway("Model directory row has no model ID".into()))?;
        models.push(spec(id, row)?);
    }
    let default = models
        .iter()
        .position(|model| model.id == DEFAULT_MODEL_ID)
        .ok_or_else(|| {
            AppError::coded(
                "NET-011",
                ErrorClass::UserFixable,
                "gpt-6.1-terra was absent from the NOEXP model directory",
            )
        })?;
    let terra = models.remove(default);
    models.insert(0, terra);
    Ok(models)
}

/// One directory row. Only the default model's reasoning levels are verified (GW-01);
/// other rows report none until the directory states them.
fn spec(id: &str, row: &Value) -> AppResult<ModelSpec> {
    let meta = Metadata::deserialize(row)
        .map_err(|_| AppError::Gateway(format!("Invalid metadata for {id}")))?;
    for value in [
        meta.billing_multiplier,
        meta.input_price_per_1k,
        meta.output_price_per_1k,
    ]
    .into_iter()
    .flatten()
    {
        if !value.is_finite() || value < 0.0 {
            return Err(AppError::coded(
                "NET-011",
                ErrorClass::Transient,
                format!("Invalid price metadata for {id}"),
            ));
        }
    }
    Ok(ModelSpec {
        id: id.into(),
        name: match meta.display_name {
            Some(name) if !name.trim().is_empty() => name,
            Some(_) | None => id.into(),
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
        supported_efforts: if id == DEFAULT_MODEL_ID {
            ReasoningEffort::ALL.to_vec()
        } else {
            Vec::new()
        },
    })
}
