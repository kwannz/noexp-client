//! Device-key state used by the account HTTP peer. It handles only bootstrap; the enclosing
//! peer owns OAuth access-token validation before reaching this handler.
use super::Request;
use serde_json::{json, Value};
use std::collections::HashMap;

#[derive(Default)]
pub struct BootstrapState {
    keys: HashMap<String, String>,
}

pub fn route(state: &mut BootstrapState, request: &Request) -> (&'static str, Value) {
    let body = &request.body;
    let device_id = body["device_id"].as_str().unwrap_or_default();
    let device_name = body["device_name"].as_str().unwrap_or_default().trim();
    let json_request = request
        .headers
        .iter()
        .any(|(k, v)| k == "content-type" && v.starts_with("application/json"));
    if !json_request
        || body.as_object().is_none_or(|v| v.len() != 2)
        || !(16..=64).contains(&device_id.len())
        || !device_id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        || !(1..=60).contains(&device_name.chars().count())
        || device_name.chars().any(char::is_control)
    {
        return (
            "400 Bad Request",
            json!({"code":400,"reason":"APP_DEVICE_INVALID","message":"Invalid device"}),
        );
    }
    let created = !state.keys.contains_key(device_id);
    let key = state
        .keys
        .entry(device_id.to_string())
        .or_insert_with(|| format!("sk-test-device-{device_id}"));
    (
        "200 OK",
        json!({"code":0,"message":"success","data":{
            "api_key":{"id":1,"key":key,"name":format!("noexp-app · {device_name}"),"source":"app","status":"active","created":created},
            "group":{"id":7,"name":"Test App","platform":"anthropic"},
            "balance":0,"currency":"USD","low_balance_threshold":null,
            "beta_credit":{"status":"disabled","granted_now":false,"amount":null,"granted_at":null}
        }}),
    )
}
