//! M7 global stop: a system-wide shortcut that works while noexp is not focused, and the
//! in-app stop control, both routed to the one `StopComputerControl` command.

use app::{AppContext, Command};
use kernel::AppResult;
use serde_json::Value;
use tauri::{AppHandle, Manager, State, Wry};
use tauri_plugin_global_shortcut::{Code, GlobalShortcutExt, Modifiers, Shortcut, ShortcutState};

use crate::bridge::{dispatch_tauri, make_tauri_event_sink};

/// Ctrl+Alt+Shift+Esc on every platform: no operating system reserves it, and it cannot be
/// typed by accident.
fn stop_shortcut() -> Shortcut {
    Shortcut::new(
        Some(Modifiers::CONTROL | Modifiers::ALT | Modifiers::SHIFT),
        Code::Escape,
    )
}

/// The plugin that turns the stop shortcut into a `StopComputerControl` dispatch.
pub fn plugin() -> tauri::plugin::TauriPlugin<Wry> {
    tauri_plugin_global_shortcut::Builder::new()
        .with_handler(|app, shortcut, event| {
            if event.state() != ShortcutState::Pressed || shortcut != &stop_shortcut() {
                return;
            }
            let Some(ctx) = app.try_state::<AppContext>().map(|s| s.inner().clone()) else {
                tracing::error!(code = "CMP-074", "Desktop stop shortcut pressed before the application finished starting");
                return;
            };
            let sink = make_tauri_event_sink(app.clone());
            tauri::async_runtime::spawn(async move {
                match ctx.dispatch(Command::StopComputerControl, sink).await {
                    Ok(stopped) => tracing::info!(code = "CMP-074", stopped = %stopped, "Desktop control stopped by the global shortcut"),
                    Err(err) => tracing::error!(code = "CMP-074", error = %err, "Desktop stop shortcut failed"),
                }
            });
        })
        .build()
}

/// Registers the stop shortcut. Failure (another program holds it, or the session does not
/// allow global shortcuts) is logged; the in-app stop control keeps working.
pub fn register(app: &AppHandle) {
    if let Err(err) = app.global_shortcut().register(stop_shortcut()) {
        tracing::error!(code = "CMP-074", error = %err, "Could not register the desktop stop shortcut; use the stop button instead");
    }
}

#[tauri::command]
pub async fn stop_computer_control(
    app: AppHandle,
    state: State<'_, AppContext>,
) -> AppResult<Value> {
    dispatch_tauri(app, state, Command::StopComputerControl).await
}
