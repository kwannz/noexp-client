//! 职责：提供严格 LF（`0x0A`，兼容单前导 `\r`）JSONL 字节分帧器与单行序列化编码器。
//! 边界与依赖：位于 `crates/drivers`，供 `jsonrpc` 与 `pi::frame` 共同复用，仅依赖标准库、`serde` 与 `serde_json`。
//! 核心不变量/约束：严禁按 `U+2028`/`U+2029` 切分记录；空行、非 UTF-8、超长帧（> 32 MiB）及流尾残缺半帧均失败闭合，零静默丢弃。

use std::fmt;

use serde::Serialize;

/// Maximum JSONL record size accepted or emitted over stdio (`32 MiB`).
pub const MAX_JSONL_RECORD_BYTES: usize = 32 * 1024 * 1024;

/// Strict LF framing failure categories.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FrameError {
    TooLong { limit: usize },
    InvalidUtf8,
    EmptyLine,
    Incomplete { bytes: usize },
    Encode { detail: String },
}

impl fmt::Display for FrameError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooLong { limit } => write!(f, "JSONL record exceeded {limit} bytes"),
            Self::InvalidUtf8 => f.write_str("JSONL record is not valid UTF-8"),
            Self::EmptyLine => f.write_str("JSONL stream contained an empty record"),
            Self::Incomplete { bytes } => {
                write!(
                    f,
                    "JSONL stream ended with {bytes} bytes of a partial record"
                )
            }
            Self::Encode { detail } => write!(f, "JSONL record serialization failed: {detail}"),
        }
    }
}

impl std::error::Error for FrameError {}

/// Byte-level JSONL line framer splitting strictly on `0x0A` (`\n`) with optional `\r\n`.
pub struct LineFramer {
    buffer: Vec<u8>,
    limit: usize,
}

impl LineFramer {
    pub fn new(limit: usize) -> Self {
        Self {
            buffer: Vec::new(),
            limit,
        }
    }

    /// Appends `chunk` and returns every complete JSONL record terminated by `\n`.
    /// Refuses oversized records immediately even before `\n` arrives.
    pub fn push(&mut self, chunk: &[u8]) -> Result<Vec<String>, FrameError> {
        let mut lines = Vec::new();
        let mut start = 0;
        for (index, &byte) in chunk.iter().enumerate() {
            if byte != b'\n' {
                continue;
            }
            let segment = &chunk[start..index];
            if self.buffer.len().saturating_add(segment.len()) > self.limit {
                return Err(FrameError::TooLong { limit: self.limit });
            }
            self.buffer.extend_from_slice(segment);
            let mut line = std::mem::take(&mut self.buffer);
            if line.last() == Some(&b'\r') {
                line.pop();
            }
            if line.is_empty() {
                return Err(FrameError::EmptyLine);
            }
            lines.push(String::from_utf8(line).map_err(|_| FrameError::InvalidUtf8)?);
            start = index + 1;
        }
        let tail = &chunk[start..];
        if self.buffer.len().saturating_add(tail.len()) > self.limit {
            return Err(FrameError::TooLong { limit: self.limit });
        }
        self.buffer.extend_from_slice(tail);
        Ok(lines)
    }

    /// Marks stream EOF; fails if any unterminated bytes remain buffered.
    pub fn finish(&mut self) -> Result<Vec<String>, FrameError> {
        if self.buffer.is_empty() {
            return Ok(Vec::new());
        }
        Err(FrameError::Incomplete {
            bytes: self.buffer.len(),
        })
    }
}

/// Encodes one serializable message as a single LF-terminated JSONL record.
pub fn encode_jsonl_record<T: Serialize>(value: &T, limit: usize) -> Result<Vec<u8>, FrameError> {
    let mut bytes = serde_json::to_vec(value).map_err(|err| FrameError::Encode {
        detail: err.to_string(),
    })?;
    if bytes.is_empty() {
        return Err(FrameError::EmptyLine);
    }
    if bytes.len() > limit {
        return Err(FrameError::TooLong { limit });
    }
    if bytes.contains(&b'\n') || bytes.contains(&b'\r') {
        return Err(FrameError::Encode {
            detail: "encoded JSON record contained raw CR/LF bytes".to_string(),
        });
    }
    bytes.push(b'\n');
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use serde_json::{json, Value};

    use super::*;

    #[test]
    fn splits_multibyte_utf8_preserves_u2028_u2029_and_rejects_bad_frames() {
        let mut framer = LineFramer::new(1024);
        let payload = json!({ "txt": "你好\u{2028}middle\u{2029}🌍" });
        let wire = encode_jsonl_record(&payload, 1024).expect("encode");
        let mut collected = Vec::new();
        for chunk in wire.chunks(3) {
            collected.extend(framer.push(chunk).expect("push chunk"));
        }
        assert_eq!(collected.len(), 1);
        assert!(framer.finish().expect("clean eof").is_empty());
        assert_eq!(
            serde_json::from_str::<Value>(&collected[0]).expect("json"),
            payload
        );
        assert_eq!(
            LineFramer::new(MAX_JSONL_RECORD_BYTES)
                .push(b"{\"a\":1}\r\n")
                .expect("crlf"),
            vec!["{\"a\":1}"]
        );
        assert_eq!(
            LineFramer::new(64).push(b"\r\n").unwrap_err(),
            FrameError::EmptyLine
        );
        assert_eq!(
            LineFramer::new(4).push(b"12345").unwrap_err(),
            FrameError::TooLong { limit: 4 }
        );
        assert_eq!(
            LineFramer::new(64).push(b"\xff\n").unwrap_err(),
            FrameError::InvalidUtf8
        );
        let mut partial = LineFramer::new(64);
        assert!(partial.push(b"{\"x\":1").expect("partial").is_empty());
        assert_eq!(
            partial.finish().unwrap_err(),
            FrameError::Incomplete { bytes: 6 }
        );
    }
}
