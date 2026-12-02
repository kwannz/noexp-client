//! The desktop window's command entry (CRATE-01): one Tauri command, `invoke_command`, takes the
//! same JSON envelope the HTTP shell receives on `POST /api/command` and hands it to the shared
//! registry dispatch with the desktop source, so `desktop_only` commands stay desktop-only and
//! argument validation, unknown-command errors and results are identical in both shells.

use std::sync::Arc;

use serde_json::Value;
use tauri::{AppHandle, Emitter, State};

use app::AppContext;
use kernel::{AppResult, EventSink, RunEvent};

pub(crate) fn make_tauri_event_sink(app: AppHandle) -> Arc<dyn EventSink> {
    Arc::new(move |event: RunEvent| {
        let name = event.event_name();
        match event.payload_json() {
            Ok(payload) => {
                if let Err(err) = app.emit(name, payload) {
                    tracing::warn!(
                        code = "IPC-002",
                        event = name,
                        error = %err,
                        "Failed to emit Tauri event to webview"
                    );
                }
            }
            Err(err) => {
                tracing::warn!(
                    code = "IPC-003",
                    event = name,
                    error = %err,
                    "Failed to serialize Tauri event payload"
                );
            }
        }
    })
}

#[tauri::command]
pub async fn invoke_command(
    app: AppHandle,
    state: State<'_, AppContext>,
    payload: Value,
) -> AppResult<Value> {
    state
        .dispatch_desktop(payload, make_tauri_event_sink(app))
        .await
}
