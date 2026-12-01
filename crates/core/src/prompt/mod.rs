pub mod compiler;
pub mod custom_roles;
pub mod project_context;
pub mod skill_and_role;
pub mod skill_loader;
pub mod templates;
pub mod text_gen;

#[cfg(test)]
mod tests_compiler;
#[cfg(test)]
mod tests_memory_prompt;

pub use compiler::{
    build_layer1_protocol, compile_prompt, compile_prompt_with_rag, compile_prompt_with_segments,
    enhance_prompt_via_gateway, CompiledMessage, CompiledPrompt, PromptCompileInput,
};
pub use project_context::{
    build_project_context_block, build_project_context_block_with_limit, truncate_chars,
    DEFAULT_MAX_CONTEXT_CHANGED_FILES, DEFAULT_MAX_PROJECT_DOC_CHARS, PROJECT_CONTEXT_TAG,
};
pub use templates::{
    escape_untrusted_boundary, format_runtime_info, permission_mode_prompt_label,
    render_layer1_protocol, sanitize_single_line_metadata, wrap_untrusted_block,
    L1_PROTOCOL_TEMPLATE, L1_PROTOCOL_VERSION, PLAN_MODE_PROTOCOL_APPENDIX,
};
