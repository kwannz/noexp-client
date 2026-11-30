pub mod compiler;
pub mod custom_roles;
pub mod skill_and_role;
pub mod templates;

#[cfg(test)]
mod tests_stage5;

pub use compiler::{
    build_layer1_protocol, compile_prompt, compile_prompt_with_rag, compile_prompt_with_segments,
    enhance_prompt_via_gateway, CompiledMessage, CompiledPrompt,
};
pub use templates::{
    escape_untrusted_boundary, render_layer1_protocol, wrap_untrusted_block, L1_PROTOCOL_TEMPLATE,
    L1_PROTOCOL_VERSION,
};
