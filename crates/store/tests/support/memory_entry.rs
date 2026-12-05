//! 职责：为真实记忆库测试统一构造输入条目。
//! 边界与依赖：只供单元与集成测试复用，不进入产品构建。
//! 核心不变量：输入使用调用者指定的宫殿与内容，不替代被测存储实现。

use kernel::{MemoryEntry, MemorySource};

pub fn make_entry(
    palace_id: &str,
    room: &str,
    content: &str,
    source: MemorySource,
    conv_id: Option<&str>,
) -> MemoryEntry {
    MemoryEntry {
        id: String::new(),
        palace_id: palace_id.to_string(),
        room: room.to_string(),
        content: content.to_string(),
        source,
        conversation_id: conv_id.map(ToString::to_string),
        message_id: Some("msg-1".to_string()),
        created_at: String::new(),
    }
}
