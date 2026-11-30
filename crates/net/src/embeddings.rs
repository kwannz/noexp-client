use std::time::Duration;

use async_trait::async_trait;
use reqwest::Client;
use serde::{Deserialize, Serialize};

use kernel::{AppError, AppResult, Embedder, Secret};

const DEFAULT_EMBEDDINGS_TIMEOUT: Duration = Duration::from_secs(30);

/// Resolves the OpenAI-compatible `/embeddings` endpoint from any gateway base URL.
pub fn resolve_embeddings_url(base_url: &str) -> AppResult<String> {
    let trimmed = base_url.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return Err(AppError::InvalidInput(
            "Gateway base URL is required for embeddings".to_string(),
        ));
    }
    if trimmed.ends_with("/embeddings") {
        return Ok(trimmed.to_string());
    }
    if trimmed.ends_with("/v1") {
        return Ok(format!("{trimmed}/embeddings"));
    }
    Ok(format!("{trimmed}/v1/embeddings"))
}

/// OpenAI-compatible HTTP embeddings client (`crates/net`, Section 6.6).
pub struct HttpEmbedder {
    client: Client,
    base_url: String,
    api_key: Option<Secret>,
    model: String,
}

#[derive(Serialize)]
struct EmbeddingsRequest<'a> {
    model: &'a str,
    input: &'a [String],
}

#[derive(Deserialize)]
struct EmbeddingsResponse {
    data: Vec<EmbeddingItem>,
}

#[derive(Deserialize)]
struct EmbeddingItem {
    index: usize,
    embedding: Vec<f32>,
}

impl HttpEmbedder {
    pub fn new(
        base_url: impl Into<String>,
        api_key: Option<Secret>,
        model: impl Into<String>,
    ) -> AppResult<Self> {
        let client = Client::builder()
            .timeout(DEFAULT_EMBEDDINGS_TIMEOUT)
            .build()
            .map_err(|e| AppError::Gateway(format!("Failed to build embeddings HTTP client: {e}")))?;
        Ok(Self {
            client,
            base_url: base_url.into(),
            api_key,
            model: model.into(),
        })
    }
}

#[async_trait]
impl Embedder for HttpEmbedder {
    async fn embed(&self, texts: &[String]) -> AppResult<Vec<Vec<f32>>> {
        if texts.is_empty() {
            return Ok(Vec::new());
        }
        let url = resolve_embeddings_url(&self.base_url)?;
        let model = self.model.trim();
        if model.is_empty() {
            return Err(AppError::InvalidInput(
                "Embedding model name cannot be empty".to_string(),
            ));
        }

        let mut req = self
            .client
            .post(&url)
            .json(&EmbeddingsRequest { model, input: texts });
        if let Some(ref secret) = self.api_key {
            if !secret.is_empty() {
                req = req.bearer_auth(secret.expose());
            }
        }

        let resp = req
            .send()
            .await
            .map_err(|e| AppError::Gateway(format!("Embeddings request failed: {e}")))?;
        let status = resp.status();
        let body = resp
            .text()
            .await
            .map_err(|e| AppError::Gateway(format!("Failed to read embeddings response: {e}")))?;
        if !status.is_success() {
            let preview: String = body.chars().take(240).collect();
            return Err(AppError::Gateway(format!(
                "Embeddings endpoint returned HTTP {}: {}",
                status.as_u16(),
                preview
            )));
        }

        let mut parsed: EmbeddingsResponse = serde_json::from_str(&body).map_err(|e| {
            AppError::Gateway(format!("Invalid embeddings JSON response: {e}"))
        })?;
        parsed.data.sort_by_key(|item| item.index);
        if parsed.data.len() != texts.len() {
            return Err(AppError::Gateway(format!(
                "Embeddings count mismatch: expected {}, got {}",
                texts.len(),
                parsed.data.len()
            )));
        }
        Ok(parsed.data.into_iter().map(|item| item.embedding).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    #[test]
    fn resolves_embeddings_url_variants() {
        assert_eq!(
            resolve_embeddings_url("https://api.openai.com").unwrap(),
            "https://api.openai.com/v1/embeddings"
        );
        assert_eq!(
            resolve_embeddings_url("https://api.openai.com/v1/").unwrap(),
            "https://api.openai.com/v1/embeddings"
        );
        assert_eq!(
            resolve_embeddings_url("http://127.0.0.1:11434/v1/embeddings").unwrap(),
            "http://127.0.0.1:11434/v1/embeddings"
        );
    }

    #[tokio::test]
    async fn http_embedder_sends_bearer_token_and_orders_vectors_by_index() {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");

        let server = tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.expect("accept");
            let mut buf = vec![0u8; 4096];
            let n = sock.read(&mut buf).await.expect("read");
            let req_text = String::from_utf8_lossy(&buf[..n]).to_string();
            assert!(req_text.contains("POST /v1/embeddings"));
            assert!(req_text.contains("authorization: Bearer sk-emb-test") || req_text.contains("Authorization: Bearer sk-emb-test"));

            // Return out-of-order indices to verify sorting
            let body = r#"{"data":[{"index":1,"embedding":[0.0,1.0]},{"index":0,"embedding":[1.0,0.0]}]}"#;
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            sock.write_all(resp.as_bytes()).await.expect("write");
        });

        let embedder = HttpEmbedder::new(
            format!("http://{addr}"),
            Some(Secret::new("sk-emb-test")),
            "text-embedding-3-small",
        )
        .expect("new embedder");
        let vecs = embedder
            .embed(&["first".to_string(), "second".to_string()])
            .await
            .expect("embed");
        server.await.expect("server join");

        assert_eq!(vecs, vec![vec![1.0, 0.0], vec![0.0, 1.0]]);
    }
}
