use kernel::{ModelStreamRequest, ReasoningEffort, DEFAULT_MODEL_ID};
use serde::Serialize;
use serde_json::Value;

#[derive(Serialize)]
pub(super) struct CreateResponse {
    model: &'static str,
    store: bool,
    include: [&'static str; 1],
    #[serde(skip_serializing_if = "String::is_empty")]
    pub(super) instructions: String,
    pub input: Vec<Value>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(super) tools: Vec<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reasoning: Option<Reasoning>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) previous_response_id: Option<String>,
}

#[derive(Serialize)]
struct Reasoning {
    effort: ReasoningEffort,
}

impl From<&ModelStreamRequest<'_>> for CreateResponse {
    fn from(request: &ModelStreamRequest<'_>) -> Self {
        Self {
            model: DEFAULT_MODEL_ID,
            store: false,
            include: ["reasoning.encrypted_content"],
            previous_response_id: None,
            instructions: request.instructions.to_owned(),
            input: request.input.to_vec(),
            tools: request.tools.to_vec(),
            reasoning: (request.reasoning_effort != ReasoningEffort::Default).then_some(Reasoning {
                effort: request.reasoning_effort,
            }),
        }
    }
}
