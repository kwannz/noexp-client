//! Which desktop tools the model is offered, per permission mode (M7: Plan keeps only a
//! screenshot). The driver is the real `AgentDesktopDriver` spawning a local agent-desktop
//! protocol program.

use kernel::{CapabilityKind, PermissionMode};
use store::SqliteStore;

use crate::run::workspace_hooks::build_response_tools;
use crate::tools::computer_tools::{
    COMPUTER_ACT_TOOL_NAME, COMPUTER_OBSERVE_TOOL_NAME, COMPUTER_SCREENSHOT_TOOL_NAME,
};
use crate::tools::plugin_tool::PluginToolSnapshot;
use crate::tools::spec::ActiveToolFlags;

#[path = "../../../../tests/support/agent_desktop_peer.rs"]
mod peer;

#[tokio::test]
async fn plan_mode_offers_the_model_only_the_screenshot_tool() {
    let dir = tempfile::tempdir().expect("tempdir");
    let desktop = peer::DesktopPeer::start(
        dir.path(),
        vec![peer::window("w-10", "Calculator", "Calculator", 1, true)],
    );
    let driver = desktop.driver();
    let store = SqliteStore::open_in_memory().expect("store");
    let conv = store
        .create_conversation(Some("Desktop".into()), None, None)
        .expect("conv")
        .id;
    store
        .grant_conversation_capability(&conv, CapabilityKind::Computer)
        .expect("grant");
    for (mode, expected) in [
        (PermissionMode::Plan, vec![COMPUTER_SCREENSHOT_TOOL_NAME]),
        (
            PermissionMode::Collaborate,
            vec![
                COMPUTER_OBSERVE_TOOL_NAME,
                COMPUTER_ACT_TOOL_NAME,
                COMPUTER_SCREENSHOT_TOOL_NAME,
            ],
        ),
    ] {
        let conversation = store
            .update_conversation_permission(&conv, mode)
            .expect("mode");
        let tools = build_response_tools(
            ActiveToolFlags::default(),
            false,
            &conversation,
            None,
            &store,
            Some(&driver),
            false,
            &PluginToolSnapshot::default(),
        )
        .await;
        let names: Vec<&str> = tools
            .iter()
            .filter_map(|t| t["name"].as_str())
            .filter(|n| n.starts_with("computer_"))
            .collect();
        assert_eq!(names, expected, "{mode:?}");
    }
}
