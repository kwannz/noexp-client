use kernel::{
    published_context_window, published_reasoning_efforts, AppError, AppResult, ErrorClass,
    GlobalConfig, ModelSpec,
};
use serde::Deserialize;

#[derive(Deserialize)]
struct Directory {
    data: Vec<Entry>,
}

/// One `GET /v1/models` entry. NOEXP sends `id`, `object`, `created`, `owned_by`, `type` and
/// `display_name`; only the three fields below carry anything the product uses.
#[derive(Deserialize)]
struct Entry {
    id: String,
    owned_by: Option<String>,
    display_name: Option<String>,
}

/// Image models are served at `/v1/images/*`, which the product does not implement.
const IMAGE_MODEL_PREFIX: &str = "gpt-image";

/// GW-MODELS: whether a directory entry is a chat model, i.e. a text model usable over
/// `/v1/responses`. The directory has no capability field (every entry has `type: "model"`), so
/// the rule is by id: NOEXP names its image models `gpt-image*` (https://ai.noexp.net/docs/),
/// and every other entry is offered as a chat model.
fn is_chat_model(id: &str) -> bool {
    !id.trim().is_empty() && !id.starts_with(IMAGE_MODEL_PREFIX)
}

fn chat_model(entry: Entry) -> ModelSpec {
    let context_window = published_context_window(&entry.id);
    ModelSpec {
        name: match entry.display_name {
            Some(name) if !name.trim().is_empty() => name,
            Some(_) | None => entry.id.clone(),
        },
        // An entry without `owned_by` names no provider; the UI then shows none.
        provider: match entry.owned_by {
            Some(owner) => owner,
            None => String::new(),
        },
        context_window,
        is_estimated: context_window.is_none(),
        supported_efforts: published_reasoning_efforts(&entry.id),
        id: entry.id,
    }
}

/// Reads the live NOEXP directory and returns its chat models in directory order.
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
        // The directory sits behind the gateway's API key middleware, so it is refused for the
        // same reasons as `/v1/responses`; a refusal the body names keeps its own code
        // (GWA-ERR-03), and the gateway's words are kept either way.
        let retry_after = crate::sse::reply_retry_after(response.headers());
        let (reason, refusal) = match crate::sse::error_body(response).await {
            Some(body) => crate::sse::error_body_reason(&body, retry_after),
            None => (None, None),
        };
        let (code, class) = match (refusal, status.as_u16()) {
            (Some(refusal), _) => (refusal.code, refusal.class),
            (None, 401 | 403) => ("NET-401", ErrorClass::UserFixable),
            (None, 429) => ("NET-429", ErrorClass::Transient),
            (None, 400..=499) => ("NET-012", ErrorClass::UserFixable),
            (None, _status) => ("NET-012", ErrorClass::Transient),
        };
        let mut detail = format!("NOEXP model directory returned HTTP {}", status.as_u16());
        if let Some(reason) = reason {
            detail.push_str(": ");
            detail.push_str(&reason);
        }
        return Err(AppError::coded(code, class, detail));
    }
    let directory: Directory = response
        .json()
        .await
        .map_err(|_| AppError::Gateway("Invalid model directory response".into()))?;
    let models: Vec<ModelSpec> = directory
        .data
        .into_iter()
        .filter(|entry| is_chat_model(&entry.id))
        .map(chat_model)
        .collect();
    if models.is_empty() {
        return Err(AppError::coded(
            "NET-011",
            ErrorClass::UserFixable,
            "The NOEXP model directory lists no chat model",
        ));
    }
    Ok(models)
}

/// The chat model `model_id` among `models`, or `NET-011` naming it.
pub(crate) fn find(models: &[ModelSpec], model_id: &str) -> AppResult<ModelSpec> {
    let id = model_id.trim();
    models
        .iter()
        .find(|model| model.id == id)
        .cloned()
        .ok_or_else(|| {
            AppError::coded(
                "NET-011",
                ErrorClass::UserFixable,
                format!("{id} is not a chat model in the NOEXP model directory"),
            )
        })
}
