//! 职责：Tauri 原生桌面壳层入口，绑定应用目录单实例锁、自定义预览协议、原生键鼠停止钩子与后台调度器。
//! 边界与依赖：位于 `crates/desktop`，依赖 `app`、`kernel` 与 `tauri`，与 `server` 共享同一 `AppContext`。
//! 核心不变量/约束：强校验 `APP_IDENTIFIER` 隔离灰度与正式版数据；孤儿工作树清理在窗口就绪后异步执行不阻塞冷启动。

mod bridge;
mod computer_stop;
mod desktop_update;
pub mod preview;

use tauri::Manager;

use app::{init_logging, DesktopProfile, SecretBackendMode, DEFAULT_SCHEDULER_POLL_SECS};

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let override_dir = kernel::env::DATA_DIR.get();
    let mut shell = tauri::generate_context!();
    if override_dir.is_some() {
        for window in &mut shell.config_mut().app.windows {
            window.incognito = true;
        }
    }
    let mut builder = tauri::Builder::default();
    if let Some(key) = desktop_update::public_key() {
        builder = builder.plugin(tauri_plugin_updater::Builder::new().pubkey(key).build());
    }
    let builder = builder
        .plugin(computer_stop::plugin())
        .register_uri_scheme_protocol(preview::PREVIEW_SCHEME, |_ctx, _req| {
            preview::build_preview_sandbox_response()
        })
        .setup(move |app_handle| {
            // ADR-016: the bundle identifier names the data directory Tauri resolves; it must be
            // the identifier this build was compiled for, or gray and official data would mix.
            let identifier = &app_handle.config().identifier;
            if identifier != kernel::APP_IDENTIFIER {
                return Err(kernel::AppError::Storage(format!(
                    "This build expects the application identifier {}, but its bundle says {identifier}",
                    kernel::APP_IDENTIFIER
                )).into());
            }
            let profile = DesktopProfile::resolve(override_dir, || {
                app_handle.path().app_data_dir().map_err(|err| {
                    kernel::AppError::Storage(format!(
                        "Cannot resolve desktop data directory: {err}"
                    ))
                })
            })?;
            init_logging(profile.root())?;
            app::hydrate_system_proxy();
            let (instance_lock, ctx) = profile.open(SecretBackendMode::from_entrypoint_env)?;
            let scheduler = tauri::async_runtime::handle().block_on(async {
                // Forward `BackgroundTaskUpdated` plus scheduler-emitted `AskRequired`,
                // `AskResolved`, `Done`, and `Error` events into the Tauri webview.
                ctx.spawn_background_event_forwarder(bridge::make_tauri_event_sink(
                    app_handle.handle().clone(),
                ));
                ctx.start_scheduler(std::time::Duration::from_secs(DEFAULT_SCHEDULER_POLL_SECS))
            });
            ctx.spawn_startup_cleanup();
            app_handle.manage(desktop_update::Updates::new(&ctx.data_dir));
            app_handle.manage(instance_lock);
            app_handle.manage(scheduler);
            app_handle.manage(ctx);
            computer_stop::register(app_handle.handle());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            desktop_update::desktop_update_info,
            desktop_update::desktop_set_update_source,
            desktop_update::desktop_check_update,
            desktop_update::desktop_install_update,
            bridge::invoke_command,
        ]);

    match builder.build(shell) {
        Ok(app) => app.run(|handle, event| {
            if matches!(event, tauri::RunEvent::Exit) {
                if let Some(ctx) = handle.try_state::<app::AppContext>() {
                    let _reported = tauri::async_runtime::block_on(ctx.shutdown());
                }
            }
        }),
        Err(err) => {
            tracing::error!(code = "IPC-001", error = %err, "noexp Desktop failed to start")
        }
    }
}
