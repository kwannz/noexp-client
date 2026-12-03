//! 职责：实现 `pi --mode rpc` 严格 LF（`0x0A`，兼容单前导 `\r`）JSONL 分帧器与单行编码器。
//! 边界与依赖：位于 `crates/drivers/src/pi`，仅依赖标准库、`serde`、`serde_json` 与 `super::error::PiError`。
//! 核心不变量/约束：严禁按 `U+2028`/`U+2029` 切分记录；空行、非 UTF-8、超长帧（> 32 MiB）及流尾残缺半帧一律作为致命分帧错误（`PI-003`）拒绝，绝不静默丢弃。

use std::fmt;

use serde::Serialize;

use super::error::PiError;

/// Maximum JSONL record size accepted from or sent to `pi` (`32 MiB`).
pub const MAX_PI_RECORD_BYTES: usize = 32 * 1024 * 1024;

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
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooLong { limit } => write!(formatter, "pi record exceeded {limit} bytes"),
            Self::InvalidUtf8 => formatter.write_str("pi record is not valid UTF-8"),
            Self::EmptyLine => formatter.write_str("pi stream contained an empty record"),
            Self::Incomplete { bytes } => write!(
                formatter,
                "pi stream ended with {bytes} bytes of a partial record"
            ),
            Self::Encode { detail } => {
                write!(formatter, "pi record serialization failed: {detail}")
            }
        }
    }
}

impl std::error::Error for FrameError {}

impl From<FrameError> for PiError {
    fn from(err: FrameError) -> Self {
        Self::Framing {
            detail: err.to_string(),
        }
    }
}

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
        for (index, byte) in chunk.iter().enumerate() {
            if *byte != b'\n' {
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
            let text = String::from_utf8(line).map_err(|_| FrameError::InvalidUtf8)?;
            lines.push(text);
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

/// Encodes one serializable command or UI response as a single LF-terminated JSONL record.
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
    use super::*;

    #[test]
    fn splits_records_and_keeps_a_partial_tail() {
        let mut framer = LineFramer::new(MAX_PI_RECORD_BYTES);
        let lines = framer.push(b"{\"a\":1}\n{\"a\":").expect("first chunk");
        assert_eq!(lines, vec!["{\"a\":1}"]);
        let lines = framer.push(b"2}\n").expect("second chunk");
        assert_eq!(lines, vec!["{\"a\":2}"]);
        assert!(framer.finish().expect("clean eof").is_empty());
    }

    #[test]
    fn strips_single_cr_and_rejects_empty_lines() {
        let mut framer = LineFramer::new(MAX_PI_RECORD_BYTES);
        assert_eq!(
            framer.push(b"{\"a\":1}\r\n").expect("crlf"),
            vec!["{\"a\":1}"]
        );
        let mut empty_lf = LineFramer::new(MAX_PI_RECORD_BYTES);
        assert_eq!(empty_lf.push(b"\n").unwrap_err(), FrameError::EmptyLine);
        let mut empty_crlf = LineFramer::new(MAX_PI_RECORD_BYTES);
        assert_eq!(empty_crlf.push(b"\r\n").unwrap_err(), FrameError::EmptyLine);
    }

    #[test]
    fn unicode_u2028_and_u2029_never_split_a_record() {
        let mut framer = LineFramer::new(MAX_PI_RECORD_BYTES);
        let payload = "{\"text\":\"before\u{2028}middle\u{2029}after\"}\n";
        let lines = framer.push(payload.as_bytes()).expect("single record");
        assert_eq!(
            lines,
            vec!["{\"text\":\"before\u{2028}middle\u{2029}after\"}"]
        );
    }

    #[test]
    fn multibyte_utf8_across_chunk_boundaries_reassembles_cleanly() {
        let mut framer = LineFramer::new(MAX_PI_RECORD_BYTES);
        let raw = "{\"msg\":\"你好🌍\"}\n".as_bytes();
        let mid = raw.len() - 5;
        assert!(framer.push(&raw[..mid]).expect("prefix").is_empty());
        let lines = framer.push(&raw[mid..]).expect("suffix");
        assert_eq!(lines, vec!["{\"msg\":\"你好🌍\"}"]);
    }

    #[test]
    fn oversized_invalid_utf8_and_partial_eof_fail_closed() {
        let mut small = LineFramer::new(4);
        assert_eq!(
            small.push(b"12345").unwrap_err(),
            FrameError::TooLong { limit: 4 }
        );
        let mut bad_utf8 = LineFramer::new(MAX_PI_RECORD_BYTES);
        assert_eq!(
            bad_utf8.push(b"\xff\n").unwrap_err(),
            FrameError::InvalidUtf8
        );
        let mut partial = LineFramer::new(MAX_PI_RECORD_BYTES);
        assert!(partial.push(b"{\"x\":1").expect("partial").is_empty());
        assert_eq!(
            partial.finish().unwrap_err(),
            FrameError::Incomplete { bytes: 6 }
        );
    }
}
