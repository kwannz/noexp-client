//! 职责：调用 NOEXP 网关 `/v1/images/generations` 接口完成图像生成并返回可直接渲染的 data URL 附件。
//! 边界与依赖：归属 `crates/net`，复用 `HttpModelClient` 的共享 `reqwest::Client`（含代理、连接池与 TLS）、`crate::outbound::PinnedResolver` 与 `kernel::AppError`。
//! 核心不变量/约束：严格校验 `b64_json` 与远端 `url` 字节大小上限（20 MiB），通过文件魔数识别真实 MIME，所有非 2xx 与损坏负载按 `NET-081..085` 显式报错。

use std::time::Duration;

use base64::Engine;
use kernel::{AppError, AppResult, ErrorClass};
use serde::Deserialize;
use serde_json::json;

use crate::outbound::{system_dns_lookup, PinnedResolver};

const IMAGE_REQUEST_TIMEOUT: Duration = Duration::from_secs(120);
const MAX_IMAGE_BYTES: usize = 20 * 1024 * 1024;
const MAX_BASE64_CHARS: usize = (MAX_IMAGE_BYTES / 3 + 2) * 4;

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

fn detect_image_mime(bytes: &[u8]) -> Option<&'static str> {
    if bytes.len() >= 8 && bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        return Some("image/png");
    }
    if bytes.len() >= 3 && bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return Some("image/jpeg");
    }
    if bytes.len() >= 12 && bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WEBP" {
        return Some("image/webp");
    }
    if bytes.len() >= 6 && (bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a")) {
        return Some("image/gif");
    }
    None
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

/// Calls `POST {origin}/images/generations` using the caller's shared proxy-aware HTTP client.
pub async fn generate_image(
    client: &reqwest::Client,
    origin: &str,
    api_key: &str,
    model: &str,
    prompt: &str,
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

    let endpoint = format!("{}/images/generations", origin.trim().trim_end_matches('/'));
    let response = client
        .post(&endpoint)
        .timeout(IMAGE_REQUEST_TIMEOUT)
        .bearer_auth(key_clean)
        .header("Accept", "application/json")
        .json(&json!({
            "model": model.trim(),
            "prompt": prompt_clean,
            "n": 1,
            "size": "1024x1024",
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
        if b64.len() > MAX_BASE64_CHARS {
            return Err(AppError::coded(
                "NET-084",
                ErrorClass::Transient,
                "Generated image base64 payload exceeds 20 MiB safety limit",
            ));
        }
        let decoded = base64::engine::general_purpose::STANDARD
            .decode(b64)
            .map_err(|e| {
                AppError::coded(
                    "NET-084",
                    ErrorClass::Transient,
                    format!("Generated image returned invalid base64 payload: {e}"),
                )
            })?;
        if decoded.is_empty() || decoded.len() > MAX_IMAGE_BYTES {
            return Err(AppError::coded(
                "NET-084",
                ErrorClass::Transient,
                "Generated image size is empty or exceeds 20 MiB safety limit",
            ));
        }
        let mime = detect_image_mime(&decoded).unwrap_or("image/png");
        return Ok(GeneratedImage {
            mime_type: mime.to_string(),
            data_url: format!("data:{mime};base64,{b64}"),
            revised_prompt: item.revised_prompt,
            size_bytes: decoded.len(),
        });
    }

    if let Some(url) = item.url.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        let resolver = PinnedResolver::new(system_dns_lookup(), allow_loopback);
        let (safe_url, _img_lease) = resolver.prepare_base_url(url, allow_loopback).await?;
        crate::ensure_rustls_provider();
        let img_client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .proxy(crate::proxy::for_reqwest())
            .dns_resolver(std::sync::Arc::clone(&resolver))
            .timeout(IMAGE_REQUEST_TIMEOUT)
            .build()
            .map_err(|e| AppError::Internal(format!("Could not build image fetch client: {e}")))?;
        let img_res = img_client.get(&safe_url).send().await.map_err(|e| {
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
        let header_mime = img_res
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.split(';').next())
            .map(str::trim)
            .filter(|s| s.starts_with("image/"))
            .map(str::to_string);
        let bytes = img_res.bytes().await.map_err(|e| {
            AppError::coded(
                "NET-001",
                ErrorClass::Transient,
                format!("Could not read generated image bytes: {e}"),
            )
        })?;
        if bytes.is_empty() || bytes.len() > MAX_IMAGE_BYTES {
            return Err(AppError::coded(
                "NET-084",
                ErrorClass::Transient,
                "Generated image size is empty or exceeds 20 MiB safety limit",
            ));
        }
        let mime = detect_image_mime(&bytes)
            .map(str::to_string)
            .or(header_mime)
            .unwrap_or_else(|| "image/png".to_string());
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
    use axum::{
        http::{header, StatusCode},
        routing::{get, post},
        Json, Router,
    };
    use tokio::net::TcpListener;

    const TINY_PNG_B64: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";

    fn test_client() -> reqwest::Client {
        crate::ensure_rustls_provider();
        reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap()
    }

    #[tokio::test]
    async fn generates_b64_image_and_rejects_corrupt_base64() {
        let app = Router::new().route(
            "/v1/images/generations",
            post(|Json(body): Json<serde_json::Value>| async move {
                if body["prompt"] == "corrupt" {
                    return Json(json!({ "data": [{ "b64_json": "!!!not-base64!!!" }] }));
                }
                Json(json!({
                    "data": [{
                        "b64_json": TINY_PNG_B64,
                        "revised_prompt": "A glossy red cube"
                    }]
                }))
            }),
        );
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

        let origin = format!("http://127.0.0.1:{}/v1", addr.port());
        let out = generate_image(
            &test_client(),
            &origin,
            "sk-test",
            "gpt-image-2",
            "a red cube",
            true,
        )
        .await
        .expect("image generated");
        assert_eq!(out.mime_type, "image/png");
        assert!(out.data_url.starts_with("data:image/png;base64,"));
        assert_eq!(out.revised_prompt.as_deref(), Some("A glossy red cube"));

        let err = generate_image(
            &test_client(),
            &origin,
            "sk-test",
            "gpt-image-2",
            "corrupt",
            true,
        )
        .await
        .expect_err("corrupt base64 must fail");
        assert_eq!(err.code(), "NET-084");
        server.abort();
    }

    #[tokio::test]
    async fn downloads_and_encodes_url_image_response() {
        let png_bytes = base64::engine::general_purpose::STANDARD
            .decode(TINY_PNG_B64)
            .unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let img_url = format!("http://127.0.0.1:{}/cdn/out.png", addr.port());
        let img_url_clone = img_url.clone();
        let app = Router::new()
            .route(
                "/v1/images/generations",
                post(move || {
                    let u = img_url_clone.clone();
                    async move { Json(json!({ "data": [{ "url": u }] })) }
                }),
            )
            .route(
                "/cdn/out.png",
                get(move || {
                    let b = png_bytes.clone();
                    async move { (StatusCode::OK, [(header::CONTENT_TYPE, "image/png")], b) }
                }),
            );
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

        let out = generate_image(
            &test_client(),
            &format!("http://127.0.0.1:{}/v1", addr.port()),
            "sk-test",
            "gpt-image-2",
            "url test",
            true,
        )
        .await
        .expect("url image fetched");
        server.abort();

        assert_eq!(out.mime_type, "image/png");
        assert!(out.data_url.starts_with("data:image/png;base64,"));
        assert!(out.size_bytes > 0);
    }
}
