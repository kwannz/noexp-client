use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use app::update_transport::{secure_url, transport};
use kernel::{AppError, AppResult, ErrorClass};
use serde::Serialize;
use tauri::{async_runtime::Mutex, utils::config::BundleType, Manager, Url, WebviewWindow};
use tauri_plugin_updater::{Update, UpdaterBuilder, UpdaterExt};

#[cfg(test)]
mod tests;

const VALID_FOR: Duration = Duration::from_secs(30 * 60);

/// Every desktop update failure reaches the window as a coded `AppError`, so the settings page
/// shows its localized explanation and keeps the reason (UPD-001..UPD-013, FE-STATE-05).
#[track_caller]
fn failure(code: &str, class: ErrorClass, detail: impl Into<String>) -> AppError {
    AppError::coded(code, class, detail)
}

fn busy() -> AppError {
    failure(
        "UPD-007",
        ErrorClass::Transient,
        "An update operation is already in progress.",
    )
}

pub(crate) fn public_key() -> Option<&'static str> {
    if kernel::GATEWAY_IS_GRAY {
        return None;
    }
    kernel::env::UPDATE_PUBLIC_KEY.get()
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum PackageKind {
    Native,
    PackageManager,
}

fn package_kind(bundle: Option<BundleType>) -> PackageKind {
    match bundle {
        Some(
            BundleType::App
            | BundleType::Nsis
            | BundleType::Msi
            | BundleType::AppImage
            | BundleType::Deb,
        ) => PackageKind::Native,
        _ => PackageKind::PackageManager,
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct UpdateInfo {
    enabled: bool,
    current_version: String,
    default_endpoint: Option<String>,
    custom_endpoint: Option<String>,
    source_error: Option<String>,
    package_kind: PackageKind,
}

fn endpoint_url(input: &str) -> AppResult<Url> {
    let url = Url::parse(input.trim()).map_err(|err| {
        failure(
            "UPD-001",
            ErrorClass::UserFixable,
            format!("Invalid update URL: {err}"),
        )
    })?;
    if !secure_url(&url) {
        return Err(failure(
            "UPD-002",
            ErrorClass::UserFixable,
            "An HTTPS update URL without credentials or a fragment is required.",
        ));
    }
    Ok(url)
}

fn local_window(window: &WebviewWindow) -> AppResult<()> {
    let url = window.url().map_err(|error| {
        failure(
            "UPD-004",
            ErrorClass::Bug,
            format!("Could not read the window address: {error}"),
        )
    })?;
    let packaged = url.port().is_none()
        && match (url.scheme(), url.host_str()) {
            ("tauri", Some("localhost")) => true,
            ("http" | "https", Some("tauri.localhost")) => cfg!(windows),
            _ => false,
        };
    let dev = cfg!(debug_assertions)
        && window
            .config()
            .build
            .dev_url
            .as_ref()
            .is_some_and(|dev| dev.origin() == url.origin());
    if window.label() == "main" && (packaged || dev) {
        Ok(())
    } else {
        Err(failure(
            "UPD-003",
            ErrorClass::UserFixable,
            "Desktop updates require the local main window.",
        ))
    }
}

#[tauri::command]
pub(crate) fn desktop_update_info(window: WebviewWindow) -> AppResult<UpdateInfo> {
    local_window(&window)?;
    let package_kind = package_kind(tauri::utils::platform::bundle_type());
    let default_endpoint = kernel::env::UPDATE_ENDPOINT
        .get()
        .map(endpoint_url)
        .transpose()?
        .map(|url| url.to_string());
    Ok(window
        .state::<Updates>()
        .info(package_kind, default_endpoint))
}

#[derive(Serialize)]
pub(crate) struct Offer {
    version: String,
    notes: Option<String>,
}

struct Checked {
    endpoint: Url,
    seen: Instant,
    update: Update,
}

pub(crate) struct Updates {
    offer: Mutex<Option<Checked>>,
    source_file: PathBuf,
}

impl Updates {
    pub(crate) fn new(data_dir: &Path) -> Self {
        Self {
            offer: Mutex::default(),
            source_file: data_dir.join("desktop-update-source.url"),
        }
    }

    fn info(&self, package_kind: PackageKind, default_endpoint: Option<String>) -> UpdateInfo {
        let (custom_endpoint, source_error) = match self.read_source() {
            Ok(source) => (source, None),
            Err(error) => {
                tracing::warn!(%error, "Could not load the saved desktop update source");
                (None, Some(error))
            }
        };
        UpdateInfo {
            enabled: package_kind == PackageKind::Native && public_key().is_some(),
            current_version: env!("CARGO_PKG_VERSION").to_string(),
            package_kind,
            default_endpoint,
            custom_endpoint,
            source_error,
        }
    }

    /// The saved source, or why it cannot be used; the reason is also shown on the settings page.
    fn read_source(&self) -> Result<Option<String>, String> {
        match fs::read_to_string(&self.source_file) {
            Ok(source) => endpoint_url(&source)
                .map(|url| Some(url.into()))
                .map_err(|err| err.detail().to_string()),
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(err) => Err(format!("Could not read the desktop update source: {err}")),
        }
    }

    fn set_source(&self, endpoint: Option<&str>) -> AppResult<()> {
        let mut offer = self.offer.try_lock().map_err(|_| busy())?;
        if let Some(input) = endpoint {
            let url = endpoint_url(input)?;
            self.replace_source(&url).map_err(|err| {
                failure(
                    "UPD-006",
                    ErrorClass::Transient,
                    format!("Could not save the desktop update source: {err}"),
                )
            })?;
        } else if let Err(err) = fs::remove_file(&self.source_file) {
            if err.kind() != io::ErrorKind::NotFound {
                return Err(failure(
                    "UPD-006",
                    ErrorClass::Transient,
                    format!("Could not clear the desktop update source: {err}"),
                ));
            }
        }
        *offer = None;
        Ok(())
    }

    fn replace_source(&self, url: &Url) -> io::Result<()> {
        let dir = self
            .source_file
            .parent()
            .ok_or_else(|| io::Error::other("Update source has no parent directory"))?;
        let mut file = tempfile::NamedTempFile::new_in(dir)?;
        file.write_all(url.as_str().as_bytes())?;
        file.as_file().sync_all()?;
        file.persist(&self.source_file)?;
        Ok(())
    }
}

#[tauri::command]
pub(crate) async fn desktop_set_update_source(
    window: WebviewWindow,
    state: tauri::State<'_, Updates>,
    endpoint: Option<String>,
) -> AppResult<()> {
    local_window(&window)?;
    state.set_source(endpoint.as_deref())
}

impl UpdateInfo {
    fn ensure_ready(self) -> AppResult<()> {
        if let Some(error) = self.source_error {
            return Err(failure("UPD-005", ErrorClass::UserFixable, error));
        }
        if !self.enabled {
            return Err(failure(
                "UPD-008",
                ErrorClass::UserFixable,
                "This package does not support signed desktop updates.",
            ));
        }
        Ok(())
    }
}

#[tauri::command]
pub(crate) async fn desktop_check_update(
    window: WebviewWindow,
    state: tauri::State<'_, Updates>,
    endpoint: String,
) -> AppResult<Option<Offer>> {
    desktop_update_info(window.clone())?.ensure_ready()?;
    let bundle = tauri::utils::platform::bundle_type();
    let mut builder = window.updater_builder().configure_client(transport);
    // Windows and Linux can have several installer formats for one architecture.
    if let Some(bundle) = bundle.filter(|b| *b != BundleType::App) {
        let target = tauri_plugin_updater::target().ok_or_else(|| {
            failure(
                "UPD-009",
                ErrorClass::UserFixable,
                "Unsupported update platform.",
            )
        })?;
        builder = builder.target(format!("{target}-{bundle}"));
    }
    state.check(builder, &endpoint).await
}

impl Updates {
    async fn check(&self, builder: UpdaterBuilder, endpoint: &str) -> AppResult<Option<Offer>> {
        let mut slot = self.offer.try_lock().map_err(|_| busy())?;
        *slot = None;
        let endpoint = endpoint_url(endpoint)?;
        let check_failed = |err: tauri_plugin_updater::Error| {
            failure("UPD-010", ErrorClass::Transient, err.to_string())
        };
        let updater = builder
            .timeout(Duration::from_secs(180))
            .endpoints(vec![endpoint.clone()])
            .and_then(|b| b.build())
            .map_err(check_failed)?;
        let Some(update) = updater.check().await.map_err(check_failed)? else {
            return Ok(None);
        };
        if !secure_url(&update.download_url) {
            return Err(failure(
                "UPD-011",
                ErrorClass::Transient,
                "The update package requires an HTTPS URL without credentials.",
            ));
        }
        let offer = Offer {
            version: update.version.clone(),
            notes: update.body.clone(),
        };
        *slot = Some(Checked {
            endpoint,
            seen: Instant::now(),
            update,
        });
        Ok(Some(offer))
    }
}

fn matches_offer(checked: (&Url, &str), requested: (&Url, &str), age: Duration) -> bool {
    age < VALID_FOR && checked == requested
}

#[tauri::command]
pub(crate) async fn desktop_install_update(
    window: WebviewWindow,
    state: tauri::State<'_, Updates>,
    endpoint: String,
    version: String,
) -> AppResult<()> {
    desktop_update_info(window.clone())?.ensure_ready()?;
    state.install(&endpoint, &version).await?;
    window.app_handle().restart();
}

impl Updates {
    async fn install(&self, endpoint: &str, version: &str) -> AppResult<()> {
        let endpoint = endpoint_url(endpoint)?;
        let mut slot = self.offer.try_lock().map_err(|_| busy())?;
        let checked = slot
            .as_ref()
            .filter(|checked| {
                matches_offer(
                    (&checked.endpoint, &checked.update.version),
                    (&endpoint, version),
                    checked.seen.elapsed(),
                )
            })
            .ok_or_else(|| {
                failure(
                    "UPD-012",
                    ErrorClass::UserFixable,
                    "Check for this update again before installing it.",
                )
            })?;
        checked
            .update
            .download_and_install(|_, _| {}, || {})
            .await
            .map_err(|err| failure("UPD-013", ErrorClass::Transient, err.to_string()))?;
        *slot = None;
        Ok(())
    }
}
