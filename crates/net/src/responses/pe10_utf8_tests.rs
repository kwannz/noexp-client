//! 职责：PE10-UTF8-01 核验任意字节分片与缓存键字符截断。
//! 边界与依赖：直接执行生产 SSE 累积器及请求序列化器，不替换被测代码。
//! 核心不变量：中文、emoji、组合字符跨字节边界无损；64 字符限制不按字节截断。

use super::super::{events::Accumulator, request::CreateResponse, EventStream};
use proptest::prelude::*;
use serde_json::json;
use std::sync::Mutex;

fn check(text: &str, chunk_size: usize) {
    let events = [
        json!({"type":"response.output_text.delta","item_id":"m","output_index":0,"content_index":0,"delta":text}),
        json!({"type":"response.completed","response":{"id":"r","status":"completed","output":[{"type":"message","id":"m","role":"assistant","content":[{"type":"output_text","text":text}]}]}}),
    ];
    let wire = events
        .iter()
        .map(|event| format!("data: {event}\r\n\r\n"))
        .collect::<String>();
    let mut parser = EventStream::default();
    let mut state = Accumulator::new(None);
    let shown = Mutex::new(String::new());
    for chunk in wire.as_bytes().chunks(chunk_size) {
        parser
            .consume(chunk, &mut state, &|_, delta| {
                shown.lock().unwrap().push_str(delta)
            })
            .unwrap();
    }
    assert_eq!(state.finish(false).unwrap().content, text);
    assert_eq!(*shown.lock().unwrap(), text);
    let cfg = kernel::GlobalConfig::default();
    let req = kernel::ModelStreamRequest {
        prompt_cache_key: Some(text),
        ..super::request(&cfg, &[], &[])
    };
    let body = serde_json::to_value(CreateResponse::new(&req, true)).unwrap();
    assert_eq!(
        body["prompt_cache_key"],
        text.chars().take(64).collect::<String>()
    );
}

#[test]
fn every_byte_boundary_preserves_multibyte_and_combining_text() {
    let text = "中👩‍💻é".repeat(32);
    for size in 1..=16 {
        check(&text, size);
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 512, failure_persistence: None, ..Default::default() })]
    #[test]
    fn arbitrary_unicode_streams_and_cache_keys_keep_scalar_boundaries(text in ".{1,130}", size in 1usize..64) {
        check(&text, size);
    }
}
