//! 职责：Layer 1 提示词与自定义角色校验辅助入口，暴露润色/提交信息辅助生成与 Layer 3 技能/角色组装。
//! 边界与依赖：位于 `crates/core/src/prompt`（Layer 1），仅向下依赖 `kernel` 与 `crate::context`（Layer 0）。
//! 核心不变量/约束：严守单向分层，不引用同层 `tools` 或上层 `orchestrate`。

pub mod custom_roles;
pub mod skill_and_role;
pub mod text_gen;

pub use text_gen::{
    enhance_prompt_via_gateway, generate_branch_name_via_gateway,
    generate_commit_message_via_gateway, CommitMessageDraft, PromptEnhanceResult,
};
