//! 子代理角色校验使用的第一方工具目录。
//! 直接借用唯一注册表；模型工具的 Schema 由 `sidecar/pi-extension/tools.ts` 声明。

use super::registry::{ToolDescriptor, ALL_TOOLS};

pub(crate) fn all_canonical_tool_specs() -> &'static [ToolDescriptor] {
    &ALL_TOOLS
}
