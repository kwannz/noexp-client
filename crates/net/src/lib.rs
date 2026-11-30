pub mod catalog;
pub mod embeddings;
pub mod enhancer;
pub mod protocol;
pub mod qdrant;
pub mod report;
pub mod sse;
pub mod think_tags;

pub use catalog::{default_models, find_model, sync_gateway_models, synthesize_model_spec};
pub use embeddings::{resolve_embeddings_url, HttpEmbedder};
pub use qdrant::{
    qdrant_collection_name, PalaceEndpointResolver, PalaceIdLister, QdrantMemoryStore,
    QdrantPalaceEndpoint,
};
pub use protocol::{
    extract_json_error_message, is_claude_provider, is_stream_options_rejection,
    normalize_claude_messages, process_claude_sse_line, process_openai_sse_line,
    resolve_claude_messages_url, resolve_models_url, resolve_openai_chat_url,
    should_use_native_claude_api, ANTHROPIC_VERSION,
};
pub use report::{
    build_stats_records, build_telemetry_preview, flush_telemetry, sanitize_log_line,
    StatsTelemetryRecord, FULL_LOGS_WARNING, STATS_EVENT_ALLOWLIST,
};
pub use sse::{
    effective_first_byte_timeout, is_protocol_error_retryable, parse_retry_after_header,
    HttpModelClient, DEFAULT_CHUNK_IDLE_TIMEOUT, DEFAULT_FIRST_BYTE_TIMEOUT,
    MAX_FIRST_BYTE_TIMEOUT,
};
pub use think_tags::{ParsedChunk, ThinkStreamParser};
