//! 职责：调用 NOEXP 网关 `/v1/images/generations` 接口完成图像生成并返回可直接渲染的 data URL 附件。
//! 边界与依赖：归属 `crates/net`，复用 `crate::outbound::PinnedResolver`、`crate::ensure_rustls_provider` 与 `kernel::AppError`。
//! 核心不变量/约束：禁用自动重定向并固定出站解析防 SSRF；所有非 2xx 响应按标准 `NET-*` 错误码显式分类，绝不吞错或静默降级。

use std::time::Duration;

use base64::Engine;
use kernel::{AppError, AppResult, ErrorClass};
use serde::Deserialize;
use serde_json::json;

use crate::outbound::{system_dns_lookup, PinnedResolver};

const IMAGE_REQUEST_TIMEOUT: Duration = Duration::from_secs(120);
const MAX_DOWNLOADED_IMAGE_BYTES: usize = 20 * 1024 * 1024;

/// Image payload produced by `/v1/images/generations`, ready for assistant attachment storage.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GeneratedImage {
    pub mime_type: String,
    pub data_url: String,
    pub revised_prompt: Option<String>,
    pub size_bytes: usize,
}

#[derive(Deserialize)]
struct ImagesResponse {
    data: Vec<ImageItem>,
}

#[derive(Deserialize)]
struct ImageItem {
    b64_json: Option<String>,
    url: Option<String>,
    revised_prompt: Option<String>,
}

fn normalize_images_endpoint(base_url: &str) -> String {
    let trimmed = base_url.trim().trim_end_matches('/');
    if trimmed.ends_with("/v1") {
        format!("{trimmed}/images/generations")
    } else {
        format!("{trimmed}/v1/images/generations")
    }
}

fn map_http_status(status: u16, detail: &str) -> AppError {
    let (code, class) = match status {
        401 | 403 => ("NET-081", ErrorClass::UserFixable),
        402 => ("NET-082", ErrorClass::UserFixable),
        429 => ("NET-083", ErrorClass::Transient),
        400..=499 => ("NET-084", ErrorClass::UserFixable),
        _ => ("NET-085", ErrorClass::Transient),
    };
    let clean = kernel::redact(detail.trim());
    let summary = if clean.is_empty() {
        format!("Image generation failed with HTTP {status}")
    } else {
        format!("Image generation failed (HTTP {status}): {clean}")
    };
    AppError::coded(code, class, summary)
}

fn build_client(resolver: &std::sync::Arc<PinnedResolver>) -> AppResult<reqwest::Client> {
    crate::ensure_rustls_provider();
    reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .dns_resolver(std::sync::Arc::clone(resolver))
        .timeout(IMAGE_REQUEST_TIMEOUT)
        .build()
        .map_err(|e| AppError::Internal(format!("Could not initialize image HTTP client: {e}")))
}

/// Calls `POST {base_url}/v1/images/generations` (or `{base_url}/images/generations` if `/v1` is present).
pub async fn generate_image(
    base_url: &str,
    api_key: &str,
    model: &str,
    prompt: &str,
    size: Option<&str>,
    allow_loopback: bool,
) -> AppResult<GeneratedImage> {
    let prompt_clean = prompt.trim();
    if prompt_clean.is_empty() {
        return Err(AppError::InvalidInput(
            "Image generation prompt must not be empty".into(),
        ));
    }
    let key_clean = api_key.trim();
    if key_clean.is_empty() {
        return Err(AppError::coded(
            "NET-081",
            ErrorClass::UserFixable,
            "Configure a NOEXP API key or sign in before generating images",
        ));
    }

    let resolver = PinnedResolver::new(system_dns_lookup(), allow_loopback);
    let (pinned_base, _lease) = resolver.prepare_base_url(base_url, allow_loopback).await?;
    let endpoint = normalize_images_endpoint(&pinned_base);
    let client = build_client(&resolver)?;

    let response = client
        .post(&endpoint)
        .bearer_auth(key_clean)
        .header("Accept", "application/json")
        .json(&json!({
            "model": model.trim(),
            "prompt": prompt_clean,
            "n": 1,
            "size": size.unwrap_or("1024x1024"),
        }))
        .send()
        .await
        .map_err(|e| {
            AppError::coded(
                "NET-001",
                ErrorClass::Transient,
                format!("Could not reach image generation endpoint: {e}"),
            )
        })?;

    let status = response.status();
    if !status.is_success() {
        let body = match response.text().await {
            Ok(text) => text,
            Err(err) => format!("(unreadable error body: {err})"),
        };
        return Err(map_http_status(status.as_u16(), &body));
    }

    let parsed: ImagesResponse = response.json().await.map_err(|e| {
        AppError::coded(
            "NET-084",
            ErrorClass::Transient,
            format!("Invalid image generation response payload: {e}"),
        )
    })?;
    let item = parsed.data.into_iter().next().ok_or_else(|| {
        AppError::coded(
            "NET-084",
            ErrorClass::Transient,
            "Image generation response returned no image items",
        )
    })?;

    if let Some(b64) = item
        .b64_json
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let decoded_len = base64::engine::general_purpose::STANDARD
            .decode(b64)
            .map(|b| b.len())
            .unwrap_or_else(|_| b64.len() * 3 / 4);
        return Ok(GeneratedImage {
            mime_type: "image/png".to_string(),
            data_url: format!("data:image/png;base64,{b64}"),
            revised_prompt: item.revised_prompt,
            size_bytes: decoded_len,
        });
    }

    if let Some(url) = item.url.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        let (safe_url, _img_lease) = resolver.prepare_base_url(url, allow_loopback).await?;
        let img_res = client.get(&safe_url).send().await.map_err(|e| {
            AppError::coded(
                "NET-001",
                ErrorClass::Transient,
                format!("Could not download generated image: {e}"),
            )
        })?;
        if !img_res.status().is_success() {
            return Err(map_http_status(
                img_res.status().as_u16(),
                "Failed to fetch generated image URL",
            ));
        }
        let mime = img_res
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.split(';').next())
            .map(str::trim)
            .filter(|s| s.starts_with("image/"))
            .unwrap_or("image/png")
            .to_string();
        let bytes = img_res.bytes().await.map_err(|e| {
            AppError::coded(
                "NET-001",
                ErrorClass::Transient,
                format!("Could not read generated image bytes: {e}"),
            )
        })?;
        if bytes.is_empty() || bytes.len() > MAX_DOWNLOADED_IMAGE_BYTES {
            return Err(AppError::coded(
                "NET-084",
                ErrorClass::Transient,
                "Generated image size is empty or exceeds 20 MiB safety limit",
            ));
        }
        let encoded = base64::engine::general_purpose::STANDARD.encode(&bytes);
        return Ok(GeneratedImage {
            mime_type: mime.clone(),
            data_url: format!("data:{mime};base64,{encoded}"),
            revised_prompt: item.revised_prompt,
            size_bytes: bytes.len(),
        });
    }

    Err(AppError::coded(
        "NET-084",
        ErrorClass::Transient,
        "Image generation response omitted both b64_json and url",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{routing::post, Json, Router};
    use tokio::net::TcpListener;

    #[test]
    fn normalizes_images_endpoint_with_or_without_v1() {
        assert_eq!(
            normalize_images_endpoint("https://ai.noexp.net"),
            "https://ai.noexp.net/v1/images/generations"
        );
        assert_eq!(
            normalize_images_endpoint("https://ai.noexp.net/v1/"),
            "https://ai.noexp.net/v1/images/generations"
        );
    }

    #[tokio::test]
    async fn generates_b64_image_from_local_mock_gateway() {
        let tiny_png_b64 = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";
        let app = Router::new().route(
            "/v1/images/generations",
            post(move |Json(body): Json<serde_json::Value>| async move {
                assert_eq!(body["model"], "gpt-image-2");
                assert_eq!(body["prompt"], "a red cube");
                Json(json!({
                    "data": [{
                        "b64_json": tiny_png_b64,
                        "revised_prompt": "A glossy red cube on white background"
                    }]
                }))
            }),
        );
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

        let out = generate_image(
            &format!("http://127.0.0.1:{}/v1", addr.port()),
            "sk-test-image-key",
            "gpt-image-2",
            "a red cube",
            None,
            true,
        )
        .await
        .expect("image generated");
        server.abort();

        assert_eq!(out.mime_type, "image/png");
        assert!(out.data_url.starts_with("data:image/png;base64,"));
        assert_eq!(
            out.revised_prompt.as_deref(),
            Some("A glossy red cube on white background")
        );
        assert!(out.size_bytes > 0);
    }
}
