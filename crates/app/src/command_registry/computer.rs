//! Command declarations, computer domain: computer control (status, windows, snapshots, screenshots, actions); desktop shell only.
//! Lookup, validation and dispatch live in the registry (`command_registry.rs`).

command_domain! { "computer";
    direct "get_computer_status", GetComputerStatus {} => |ctx| ctx.get_computer_status().await?, desktop_only;
    direct "list_computer_windows", ListComputerWindows { app } => |ctx| ctx.list_computer_windows(app.as_deref()).await?, desktop_only;
    direct "snapshot_computer", SnapshotComputer { req } => |ctx, sink| ctx.snapshot_computer(req, sink).await?, desktop_only;
    direct "capture_computer_screenshot", CaptureComputerScreenshot { req } => |ctx, sink| ctx.capture_computer_screenshot(req, sink).await?, desktop_only;
    direct "execute_computer_action", ExecuteComputerAction { conversation_id, req } => |ctx, sink| ctx.execute_computer_action(conversation_id.as_deref(), req, sink).await?, desktop_only;
    direct "stop_computer_control", StopComputerControl {} => |ctx| ctx.stop_computer_control().await?, desktop_only;
}
