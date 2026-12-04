//! 职责：向 `drivers::pi` 导出共享严格 LF（`0x0A`，兼容 `\r\n`）JSONL 分帧器与编码器，并桥接 `PiError` 错误转换。
//! 边界与依赖：位于 `crates/drivers/src/pi`，委托 `crate::jsonl_frame` 实现并转换错误至 `super::error::PiError`。
//! 核心不变量/约束：单帧上限 32 MiB；空行、非 UTF-8、超长帧与流尾残缺半帧一律映射为 `PiError::Framing`（`PI-003`）。

pub use crate::jsonl_frame::{
    encode_jsonl_record, FrameError, LineFramer, MAX_JSONL_RECORD_BYTES as MAX_PI_RECORD_BYTES,
};

use super::error::PiError;

impl From<FrameError> for PiError {
    fn from(err: FrameError) -> Self {
        Self::Framing {
            detail: err.to_string(),
        }
    }
}
