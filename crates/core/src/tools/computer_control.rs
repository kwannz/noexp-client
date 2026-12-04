//! M7 desktop control boundary shared by the model tools and the desktop IPC commands.
//!
//! - Per-app authorization bound to the actual target window, asked through `AskGate`
//!   (`RuleLayer::Fixed`, so YOLO still asks for every new window). A grant names the app,
//!   its process and the window; a closed or replaced window needs a new decision.
//! - Plan mode keeps only a screenshot of one authorised window.
//! - A whole-display capture is allowed only when every visible window is authorised.
//! - Every input action is written to the run trajectory (action, app, coordinates; never
//!   screenshot bytes), announced to the UI while in flight, and registered for global stop.

use std::collections::hash_map::DefaultHasher;
use std::collections::{HashMap, HashSet, VecDeque};
use std::hash::{Hash, Hasher};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};

use chrono::Utc;
use tokio::sync::watch;
use uuid::Uuid;

use crate::guard::computer_guard::enforce_computer_target_privacy;
use crate::guard::mode_policy::{require_mode_capability, ModeCapability};
use crate::guard::{AskGate, AskOutcome};
use crate::tools::registry::COMPUTER_SCREENSHOT_TOOL_NAME;
use kernel::{
    AppError, AppResult, AskKind, AskRequest, ComputerAction, ComputerBounds,
    ComputerControlPayload, ComputerDriver, ComputerScreenshotRequest, ComputerScreenshotResult,
    ComputerWindowInfo, ErrorClass, EventSink, PermissionMode, RiskCategory, RuleLayer, RunEvent,
    RunPhase, RunPhasePayload, RunTraceEvent, Store,
};

pub const RULE_COMPUTER_APP_ACCESS: &str = "computer_app_access";

/// How many recent snapshots keep their element references usable.
const REMEMBERED_SNAPSHOTS: usize = 256;

/// One approved window: the app, the process that owns it and the window itself.
#[derive(Debug, Clone, PartialEq, Eq)]
struct WindowGrant {
    app_key: String,
    pid: u32,
    window_id: String,
}

impl WindowGrant {
    fn of(window: &ComputerWindowInfo) -> Self {
        Self {
            app_key: window.app_name.trim().to_lowercase(),
            pid: window.pid,
            window_id: window.id.clone(),
        }
    }
}

/// Snapshot ids handed out by the desktop driver and the windows their references are pinned to.
#[derive(Default)]
struct SnapshotMemory {
    /// Which window each recent authorised snapshot read; its element references are pinned there.
    refs: VecDeque<(String, String)>,
    /// A digest of every snapshot id seen since the driver state last restarted, kept beyond
    /// the `refs` window so a reissued id is noticed however old it is. A digest collision only
    /// forgets references early, never keeps a stale one.
    issued: HashSet<u64>,
}

fn id_digest(snapshot_id: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    snapshot_id.hash(&mut hasher);
    hasher.finish()
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Session state for desktop control: window grants per conversation, in-flight operations
/// and the runs that used desktop control (both for the global stop).
#[derive(Default)]
pub struct ComputerControl {
    grants: Mutex<HashMap<String, Vec<WindowGrant>>>,
    ops: Mutex<HashMap<u64, watch::Sender<bool>>>,
    runs: Mutex<HashSet<String>>,
    snapshots: Mutex<SnapshotMemory>,
    next_op: AtomicU64,
}

impl ComputerControl {
    fn is_granted(&self, conversation_id: &str, window: &ComputerWindowInfo) -> bool {
        let grant = WindowGrant::of(window);
        lock(&self.grants)
            .get(conversation_id)
            .is_some_and(|grants| grants.contains(&grant))
    }

    fn app_was_granted(&self, conversation_id: &str, window: &ComputerWindowInfo) -> bool {
        let key = window.app_name.trim().to_lowercase();
        lock(&self.grants)
            .get(conversation_id)
            .is_some_and(|grants| grants.iter().any(|g| g.app_key == key))
    }

    fn grant(&self, conversation_id: &str, window: &ComputerWindowInfo) {
        let grant = WindowGrant::of(window);
        let mut all = lock(&self.grants);
        let list = all.entry(conversation_id.to_string()).or_default();
        // A window replaced under the same app keeps only the newest approval.
        list.retain(|g| g.app_key != grant.app_key || g.pid == grant.pid);
        if !list.contains(&grant) {
            list.push(grant);
        }
    }

    /// cua-driver hands out each snapshot id once per lifetime of its state, so an id seen
    /// again means the driver restarted (or its state was reset): every reference remembered
    /// before is dead and may now name another window, so all of them are forgotten.
    /// Every id seen since the last restart is tracked (not only the remembered references),
    /// so the restart is noticed even when the reissued id is older than `REMEMBERED_SNAPSHOTS`.
    fn remember_snapshot(&self, snapshot_id: &str, window_id: &str) {
        let mut memory = lock(&self.snapshots);
        if !memory.issued.insert(id_digest(snapshot_id)) {
            tracing::warn!(
                code = "CMP-075",
                snapshot_id,
                forgotten = memory.refs.len(),
                "Desktop driver reused a snapshot id; references from earlier snapshots are no longer accepted"
            );
            memory.refs.clear();
            memory.issued.clear();
            memory.issued.insert(id_digest(snapshot_id));
        }
        if memory.refs.len() >= REMEMBERED_SNAPSHOTS {
            memory.refs.pop_front();
        }
        memory
            .refs
            .push_back((snapshot_id.to_string(), window_id.to_string()));
    }

    fn snapshot_window(&self, snapshot_id: &str) -> Option<String> {
        lock(&self.snapshots)
            .refs
            .iter()
            .find(|(sid, _)| sid == snapshot_id)
            .map(|(_, wid)| wid.clone())
    }

    /// Global stop: signals every in-flight operation and hands back (and forgets) the runs
    /// that used desktop control, so the caller can cancel them.
    pub fn stop_all(&self) -> Vec<String> {
        for stop in lock(&self.ops).values() {
            if stop.send(true).is_err() {
                tracing::debug!(
                    code = "CMP-073",
                    "Desktop operation finished before the global stop reached it"
                );
            }
        }
        lock(&self.runs).drain().collect()
    }

    fn begin<'a>(
        &'a self,
        ctx: &'a ComputerCallContext<'a>,
        action: &str,
        app: Option<&str>,
    ) -> ComputerOp<'a> {
        let id = self.next_op.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = watch::channel(false);
        lock(&self.ops).insert(id, tx);
        if let Some(run_id) = ctx.run_id {
            lock(&self.runs).insert(run_id.to_string());
        }
        let op = ComputerOp {
            ctx,
            id,
            stop_rx: rx,
            action: action.to_string(),
            app: app.map(ToString::to_string),
        };
        op.announce(true);
        op
    }
}

/// Everything one desktop call needs: who asks, in which conversation and mode.
pub struct ComputerCallContext<'a> {
    pub driver: &'a dyn ComputerDriver,
    pub approvals: &'a AskGate,
    pub control: &'a ComputerControl,
    pub store: Option<&'a dyn Store>,
    pub run_id: Option<&'a str>,
    pub conversation_id: &'a str,
    pub message_id: Option<&'a str>,
    pub mode: PermissionMode,
    pub sink: &'a dyn EventSink,
}

impl ComputerCallContext<'_> {
    pub(crate) fn emit_phase(&self, phase: RunPhase, detail: String) {
        if let (Some(run_id), Some(message_id)) = (self.run_id, self.message_id) {
            self.sink.emit(RunEvent::Phase(RunPhasePayload {
                run_id: run_id.to_string(),
                conversation_id: self.conversation_id.to_string(),
                message_id: message_id.to_string(),
                phase,
                detail: Some(detail),
                seq: None,
                terminal: phase.is_terminal(),
            }));
        }
    }

    /// Appends one trajectory entry to the run trace. Desktop IPC calls have no run.
    pub(crate) fn record_trace(&self, event: &str, error_code: Option<&str>, summary: String) {
        let (Some(store), Some(run_id)) = (self.store, self.run_id) else {
            return;
        };
        if let Err(err) = store.append_run_trace(&RunTraceEvent {
            run_id: run_id.to_string(),
            parent_run_id: None,
            conversation_id: self.conversation_id.to_string(),
            seq: 0,
            ts: Utc::now().to_rfc3339(),
            phase: "executing_tool".to_string(),
            turn: 0,
            attempt: 0,
            step: 0,
            role: Some("assistant".to_string()),
            event: event.to_string(),
            error_code: error_code.map(ToString::to_string),
            summary,
        }) {
            tracing::warn!(code = "TRC-002", error = %err, event, "Failed to record desktop control run_trace");
        }
    }
}

/// An in-flight desktop operation; announced to the UI until dropped.
pub(crate) struct ComputerOp<'a> {
    ctx: &'a ComputerCallContext<'a>,
    id: u64,
    pub(crate) stop_rx: watch::Receiver<bool>,
    action: String,
    app: Option<String>,
}

impl ComputerOp<'_> {
    fn announce(&self, active: bool) {
        self.ctx
            .sink
            .emit(RunEvent::ComputerControl(ComputerControlPayload {
                run_id: self.ctx.run_id.map(ToString::to_string),
                conversation_id: self.ctx.conversation_id.to_string(),
                active,
                action: self.action.clone(),
                app: self.app.clone(),
            }));
    }
}

impl Drop for ComputerOp<'_> {
    fn drop(&mut self) {
        lock(&self.ctx.control.ops).remove(&self.id);
        self.announce(false);
    }
}

pub(crate) fn begin_op<'a>(
    ctx: &'a ComputerCallContext<'a>,
    action: &str,
    app: Option<&str>,
) -> ComputerOp<'a> {
    ctx.control.begin(ctx, action, app)
}

pub(crate) fn unresolved(detail: impl std::fmt::Display) -> AppError {
    AppError::coded(
        "CMP-045",
        ErrorClass::UserFixable,
        format!("Cannot tell which desktop window this targets: {detail}"),
    )
}

fn target_changed(detail: impl std::fmt::Display) -> AppError {
    AppError::coded(
        "CMP-046",
        ErrorClass::UserFixable,
        format!(
            "The authorised desktop window changed: {detail}. Approve the new window to continue."
        ),
    )
}

/// A stopped driver call stays a cancellation instead of reading as an unresolved target.
pub(crate) fn keep_cancel(err: AppError, otherwise: impl FnOnce(AppError) -> AppError) -> AppError {
    match err {
        AppError::Cancelled(_) => err,
        other => otherwise(other),
    }
}

fn clean(value: Option<&str>) -> Option<&str> {
    value.map(str::trim).filter(|v| !v.is_empty())
}

fn pick_window(windows: Vec<ComputerWindowInfo>) -> Option<ComputerWindowInfo> {
    let focused = windows.iter().position(|w| w.is_focused);
    let visible = windows.iter().position(|w| w.visible);
    let idx = focused.or(visible).or((!windows.is_empty()).then_some(0))?;
    windows.into_iter().nth(idx)
}

async fn live_windows(driver: &dyn ComputerDriver) -> AppResult<Vec<ComputerWindowInfo>> {
    driver.list_windows(None).await.map_err(|err| {
        keep_cancel(err, |err| {
            unresolved(format!("listing live windows failed ({err})"))
        })
    })
}

async fn app_windows(
    driver: &dyn ComputerDriver,
    all: &[ComputerWindowInfo],
    app: &str,
) -> AppResult<Vec<ComputerWindowInfo>> {
    let matching: Vec<_> = all
        .iter()
        .filter(|w| w.app_name.trim().eq_ignore_ascii_case(app))
        .cloned()
        .collect();
    if !matching.is_empty() {
        return Ok(matching);
    }
    // A bundle id (e.g. `com.apple.calculator`) only resolves through the driver's own lookup.
    match driver.list_windows(Some(app)).await {
        Ok(scoped) => Ok(scoped),
        Err(err)
            if err
                .to_string()
                .to_ascii_lowercase()
                .contains("app_not_found") =>
        {
            Ok(Vec::new())
        }
        Err(err) => Err(keep_cancel(err, |err| {
            unresolved(format!("looking up '{app}' failed ({err})"))
        })),
    }
}

/// Resolves the live window an app / window id names; with neither, the focused window.
pub(crate) async fn resolve_target_window(
    driver: &dyn ComputerDriver,
    app: Option<&str>,
    window_id: Option<&str>,
) -> AppResult<ComputerWindowInfo> {
    let windows = live_windows(driver).await?;
    if let Some(wid) = clean(window_id) {
        let found = windows
            .iter()
            .find(|w| w.id == wid)
            .cloned()
            .ok_or_else(|| unresolved(format!("window '{wid}' is not open")))?;
        if let Some(app) = clean(app) {
            if !app_windows(driver, &windows, app)
                .await?
                .iter()
                .any(|w| w.id == wid)
            {
                return Err(target_changed(format!(
                    "window '{wid}' does not belong to '{app}'"
                )));
            }
        }
        return Ok(found);
    }
    if let Some(app) = clean(app) {
        return pick_window(app_windows(driver, &windows, app).await?)
            .ok_or_else(|| unresolved(format!("'{app}' has no open window")));
    }
    windows
        .into_iter()
        .find(|w| w.is_focused)
        .ok_or_else(|| unresolved("no window is focused; name the app or window_id"))
}

/// Whether `b` covers `area`; an area of zero size is a single screen point.
fn covers(b: &ComputerBounds, area: &ComputerBounds) -> bool {
    let spans = |start: f64, len: f64, lo: f64, area_len: f64| {
        if area_len <= 0.0 {
            start <= lo && lo < start + len
        } else {
            start < lo + area_len && lo < start + len
        }
    };
    spans(b.x, b.width, area.x, area.width) && spans(b.y, b.height, area.y, area.height)
}

/// The one window that receives physical input on `area`. Every visible window whose bounds
/// cover `area` may receive it, and so may a visible window that reports no bounds, since its
/// position is unknown. When more than one window may lie there (even if one is focused, a
/// floating window may lie on top) the receiver is unknown; a lone candidate proves itself
/// only when its own bounds cover `area`.
fn sole_receiver<'a>(
    live: &'a [ComputerWindowInfo],
    area: &ComputerBounds,
    what: &str,
) -> AppResult<&'a ComputerWindowInfo> {
    let over: Vec<&ComputerWindowInfo> = live
        .iter()
        .filter(|w| w.visible && w.bounds.as_ref().is_none_or(|b| covers(b, area)))
        .collect();
    let unplaced: Vec<&str> = over
        .iter()
        .filter(|w| w.bounds.is_none())
        .map(|w| w.app_name.as_str())
        .collect();
    let unplaced_note = if unplaced.is_empty() {
        String::new()
    } else {
        format!("; {} report no position", unplaced.join(", "))
    };
    match over.as_slice() {
        [only] if only.bounds.is_some() => Ok(only),
        [] => Err(unresolved(format!("no visible window lies under {what}"))),
        many => Err(unresolved(format!(
            "{} may lie over {what} and the desktop does not report which is on top{unplaced_note}, so the receiver cannot be proven",
            many.iter().map(|w| w.app_name.as_str()).collect::<Vec<_>>().join(", ")
        ))),
    }
}

fn point(x: f64, y: f64) -> ComputerBounds {
    ComputerBounds {
        x,
        y,
        width: 0.0,
        height: 0.0,
    }
}

/// The window that receives a click at screen point (`x`, `y`), when exactly one visible
/// window lies there.
async fn window_at_point(
    driver: &dyn ComputerDriver,
    x: f64,
    y: f64,
) -> AppResult<ComputerWindowInfo> {
    let live = live_windows(driver).await?;
    sole_receiver(&live, &point(x, y), &format!("({x:.0}, {y:.0})")).cloned()
}

/// Where a physical (`--headed`) event lands.
enum PhysicalInput {
    /// A pointer event at a screen point.
    Point(f64, f64),
    /// A drag path spanning `area`.
    Area(ComputerBounds),
    /// A pointer event somewhere on an element of the window (its position is not reported).
    Element,
    /// Keystrokes, which go to whichever window holds keyboard focus.
    Keys,
}

fn physical_input(action: &ComputerAction, headed: bool) -> Option<PhysicalInput> {
    match action {
        ComputerAction::MouseClick { x, y, .. } => Some(PhysicalInput::Point(*x, *y)),
        ComputerAction::Drag {
            from_x,
            from_y,
            to_x,
            to_y,
            ..
        } if headed => Some(PhysicalInput::Area(ComputerBounds {
            x: from_x.min(*to_x),
            y: from_y.min(*to_y),
            width: (to_x - from_x).abs(),
            height: (to_y - from_y).abs(),
        })),
        _ if !headed => None,
        ComputerAction::PressKey { .. }
        | ComputerAction::Type { .. }
        | ComputerAction::SetValue { .. }
        | ComputerAction::Clear { .. } => Some(PhysicalInput::Keys),
        other if action_ref(other).is_some() => Some(PhysicalInput::Element),
        _ => None,
    }
}

/// The single receiver proof for every action that ends in a physical pointer or keyboard
/// event: the approved window must be the one that receives it. A pointer event needs the
/// approved window alone at the point (or, for an element, over the whole window, since the
/// element's position is not reported); keystrokes need the approved window to hold focus.
/// An overlap that hides the receiver is refused with CMP-045, another receiver with CMP-046.
pub(crate) async fn prove_physical_receiver(
    driver: &dyn ComputerDriver,
    action: &ComputerAction,
    headed: bool,
    window: &ComputerWindowInfo,
) -> AppResult<()> {
    let Some(input) = physical_input(action, headed) else {
        return Ok(());
    };
    let live = live_windows(driver).await?;
    let (area, what) = match input {
        PhysicalInput::Keys => {
            return match live.iter().find(|w| w.is_focused) {
                Some(focused) if focused.id == window.id => Ok(()),
                Some(focused) => Err(target_changed(format!(
                    "keystrokes would go to the focused {} window, not to the approved {} window; focus the approved window first",
                    focused.app_name, window.app_name
                ))),
                None => Err(unresolved("no window holds keyboard focus, so the keystrokes' receiver cannot be proven")),
            };
        }
        PhysicalInput::Point(x, y) => (point(x, y), format!("the click at ({x:.0}, {y:.0})")),
        PhysicalInput::Area(bounds) => (bounds, "the drag path".to_string()),
        PhysicalInput::Element => {
            let bounds = live.iter().find(|w| w.id == window.id).and_then(|w| w.bounds).ok_or_else(|| {
                unresolved(format!("the {} window reports no position, so where the pointer lands cannot be proven", window.app_name))
            })?;
            (bounds, format!("the {} window", window.app_name))
        }
    };
    let receiver = sole_receiver(&live, &area, &what)?;
    if receiver.id == window.id {
        return Ok(());
    }
    Err(target_changed(format!(
        "pointer input on {what} would land in '{}', not in the approved {} window",
        receiver.app_name, window.app_name
    )))
}

/// The element reference an action acts on, if any.
fn action_ref(action: &ComputerAction) -> Option<&str> {
    match action {
        ComputerAction::Click { target_ref }
        | ComputerAction::Type { target_ref, .. }
        | ComputerAction::SetValue { target_ref, .. }
        | ComputerAction::Clear { target_ref }
        | ComputerAction::Focus { target_ref }
        | ComputerAction::Select { target_ref, .. }
        | ComputerAction::Toggle { target_ref }
        | ComputerAction::Check { target_ref }
        | ComputerAction::Uncheck { target_ref }
        | ComputerAction::Expand { target_ref }
        | ComputerAction::Collapse { target_ref }
        | ComputerAction::ScrollTo { target_ref }
        | ComputerAction::Scroll { target_ref, .. }
        | ComputerAction::RightClick { target_ref }
        | ComputerAction::DoubleClick { target_ref }
        | ComputerAction::TripleClick { target_ref }
        | ComputerAction::Hover { target_ref } => Some(target_ref.as_str()),
        ComputerAction::PressKey { .. }
        | ComputerAction::MouseClick { .. }
        | ComputerAction::Drag { .. }
        | ComputerAction::FocusWindow { .. }
        | ComputerAction::LaunchApp { .. }
        | ComputerAction::CloseApp { .. } => None,
    }
}

fn parse_cua_element_token(raw: &str) -> Option<&str> {
    let (sid, idx) = raw.trim().split_once(':')?;
    let hex = sid.strip_prefix('s')?;
    let valid = hex.len() == 8
        && hex
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        && !idx.is_empty()
        && idx.bytes().all(|b| b.is_ascii_digit());
    valid.then_some(sid)
}

/// The live window an element reference (`s<hex8>:<idx>`) is pinned to: the window its
/// authorised snapshot read. A reference from any other source cannot prove its window.
pub(crate) async fn ref_owner_window(
    ctx: &ComputerCallContext<'_>,
    target_ref: &str,
    app: Option<&str>,
    window_id: Option<&str>,
) -> AppResult<ComputerWindowInfo> {
    let snapshot_id = parse_cua_element_token(target_ref).ok_or_else(|| {
        unresolved(format!(
            "'{target_ref}' is not a snapshot element_token (s<hex8>:<idx>)"
        ))
    })?;
    let owner_id = ctx.control.snapshot_window(snapshot_id).ok_or_else(|| {
        unresolved(format!("'{target_ref}' does not come from a snapshot taken here; take a snapshot of the window first"))
    })?;
    let owner = live_windows(ctx.driver)
        .await?
        .into_iter()
        .find(|w| w.id == owner_id)
        .ok_or_else(|| {
            target_changed(format!(
                "the window that '{target_ref}' belongs to was closed"
            ))
        })?;
    if clean(app).is_some() || clean(window_id).is_some() {
        let named = resolve_target_window(ctx.driver, app, window_id).await?;
        if named.id != owner.id {
            return Err(target_changed(format!(
                "'{target_ref}' belongs to the {} window \"{}\", not to the named window",
                owner.app_name, owner.title
            )));
        }
    }
    Ok(owner)
}

/// The window an input action will be delivered to.
pub(crate) async fn action_target_window(
    ctx: &ComputerCallContext<'_>,
    action: &ComputerAction,
    app: Option<&str>,
    window_id: Option<&str>,
) -> AppResult<ComputerWindowInfo> {
    let driver = ctx.driver;
    if let Some(target_ref) = action_ref(action) {
        return ref_owner_window(ctx, target_ref, app, window_id).await;
    }
    match action {
        // Focusing changes which window receives the user's input, so it never defaults to
        // whatever window is focused now; a title alone does not identify one window.
        ComputerAction::FocusWindow { .. }
            if clean(app).is_none() && clean(window_id).is_none() =>
        {
            Err(unresolved(
                "name the app or window_id of the window to focus",
            ))
        }
        // A named window is proven to receive the point by `prove_physical_receiver`.
        ComputerAction::MouseClick { x, y, .. }
            if clean(app).is_none() && clean(window_id).is_none() =>
        {
            window_at_point(driver, *x, *y).await
        }
        _ => resolve_target_window(driver, app, window_id).await,
    }
}

/// Pins delivery to the authorised window: the driver is told exactly that window (and its
/// app), never a name it would resolve again at delivery time.
pub(crate) fn bind_to_window(req: &mut kernel::ComputerActionRequest, window: &ComputerWindowInfo) {
    req.app = Some(window.app_name.clone());
    req.window_id = Some(window.id.clone());
    match &mut req.action {
        ComputerAction::PressKey { app, window_id, .. } => {
            *app = Some(window.app_name.clone());
            *window_id = Some(window.id.clone());
        }
        ComputerAction::FocusWindow {
            app,
            window_id,
            title,
        } => {
            *app = Some(window.app_name.clone());
            *window_id = Some(window.id.clone());
            *title = None;
        }
        _ => {}
    }
}

/// One Fixed-layer desktop access question through the unified `AskGate`.
/// `Ok(Err(_))` means the wait was cancelled.
async fn ask_access(
    ctx: &ComputerCallContext<'_>,
    summary: String,
    why_asked: String,
    snippet: String,
    preview: String,
    cancel_rx: &mut watch::Receiver<bool>,
) -> AppResult<Result<(), Option<String>>> {
    ctx.emit_phase(RunPhase::AwaitingApproval, summary.clone());
    let request = AskRequest {
        request_id: Uuid::new_v4().to_string(),
        conversation_id: ctx.conversation_id.to_string(),
        space_id: None,
        kind: AskKind::EnableCapability,
        category: RiskCategory::ComputerControl,
        summary,
        why_asked,
        rule_id: Some(RULE_COMPUTER_APP_ACCESS.to_string()),
        rule_layer: Some(RuleLayer::Fixed),
        matched_snippet: Some(snippet),
        merged_items: Vec::new(),
        target_url: None,
        actions_preview: vec![preview],
        created_at: Utc::now().to_rfc3339(),
    };
    match ctx
        .approvals
        .ask_and_wait(ctx.run_id, request, Some(cancel_rx), ctx.sink)
        .await
    {
        AskOutcome::Approved { .. } => Ok(Ok(())),
        AskOutcome::Denied { error, .. } => Err(error),
        AskOutcome::Cancelled => Ok(Err(None)),
    }
}

/// Asks once per window (per conversation) before any desktop access to it.
pub(crate) async fn authorize_window(
    ctx: &ComputerCallContext<'_>,
    window: &ComputerWindowInfo,
    purpose: &str,
    cancel_rx: &mut watch::Receiver<bool>,
) -> AppResult<Result<(), Option<String>>> {
    enforce_computer_target_privacy(Some(&window.app_name), Some(&window.title))?;
    if ctx.control.is_granted(ctx.conversation_id, window) {
        return Ok(Ok(()));
    }
    let why_asked = if ctx.control.app_was_granted(ctx.conversation_id, window) {
        format!("The {} window approved earlier was closed or replaced. Approval covers one window only.", window.app_name)
    } else {
        "Desktop control is approved one application window at a time.".to_string()
    };
    let decision = ask_access(
        ctx,
        format!(
            "Allow desktop control of {} (window \"{}\")",
            window.app_name, window.title
        ),
        why_asked,
        format!(
            "{} pid={} window={}",
            window.app_name, window.pid, window.id
        ),
        purpose.to_string(),
        cancel_rx,
    )
    .await?;
    if decision.is_ok() {
        ctx.control.grant(ctx.conversation_id, window);
    }
    Ok(decision)
}

/// Launching has no window to bind yet, so every launch is its own decision.
pub(crate) async fn authorize_launch(
    ctx: &ComputerCallContext<'_>,
    app: &str,
    cancel_rx: &mut watch::Receiver<bool>,
) -> AppResult<Result<(), Option<String>>> {
    enforce_computer_target_privacy(Some(app), None)?;
    ask_access(
        ctx,
        format!("Allow noexp to open {app}"),
        "Opening an application starts desktop control of it; its window is approved separately."
            .to_string(),
        app.to_string(),
        format!("launch {app}"),
        cancel_rx,
    )
    .await
}

/// Records which window an authorised snapshot read, so its element references stay pinned
/// there. A snapshot that reports another window than the authorised one is refused.
pub(crate) fn remember_snapshot(
    ctx: &ComputerCallContext<'_>,
    snapshot: &kernel::ComputerSnapshotResult,
    window: &ComputerWindowInfo,
) -> AppResult<()> {
    if let Some(reported) = clean(snapshot.window_id.as_deref()).filter(|wid| *wid != window.id) {
        return Err(target_changed(format!(
            "the snapshot read window '{reported}' instead of the authorised {} window",
            window.app_name
        )));
    }
    ctx.control
        .remember_snapshot(&snapshot.snapshot_id, &window.id);
    Ok(())
}

/// Immediately before delivery: the authorised window must still be the same live window.
pub(crate) async fn reverify_window(
    driver: &dyn ComputerDriver,
    window: &ComputerWindowInfo,
) -> AppResult<()> {
    let live = live_windows(driver).await?;
    match live.iter().find(|w| w.id == window.id) {
        Some(w) if w.pid == window.pid && w.app_name == window.app_name => {
            enforce_computer_target_privacy(Some(&w.app_name), Some(&w.title))
        }
        Some(w) => Err(target_changed(format!(
            "window '{}' now belongs to '{}'",
            window.id, w.app_name
        ))),
        None => Err(target_changed(format!(
            "the {} window was closed",
            window.app_name
        ))),
    }
}

/// Immediately before delivery: the authorised window is still the same live window and, for
/// physical input, still the window that receives it.
pub(crate) async fn reverify_target(
    driver: &dyn ComputerDriver,
    req: &kernel::ComputerActionRequest,
    window: &ComputerWindowInfo,
) -> AppResult<()> {
    reverify_window(driver, window).await?;
    prove_physical_receiver(driver, &req.action, req.headed, window).await
}

/// A screenshot ready for single-use model input: metadata for the tool output, the image
/// itself, and a digest used to notice a screen that stopped changing.
pub(crate) struct AuthorizedScreenshot {
    pub(crate) shot: ComputerScreenshotResult,
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) digest: u64,
}

/// Captures exactly one authorised window, or the whole display when every visible window is
/// authorised. Plan mode allows only the single-window form.
pub async fn capture_authorized_screenshot(
    ctx: &ComputerCallContext<'_>,
    req: &ComputerScreenshotRequest,
    cancel_rx: Option<&mut watch::Receiver<bool>>,
) -> AppResult<Result<ComputerScreenshotResult, Option<String>>> {
    Ok(capture_screenshot(ctx, req, cancel_rx)
        .await?
        .map(|s| s.shot))
}

pub(crate) async fn capture_screenshot(
    ctx: &ComputerCallContext<'_>,
    req: &ComputerScreenshotRequest,
    cancel_rx: Option<&mut watch::Receiver<bool>>,
) -> AppResult<Result<AuthorizedScreenshot, Option<String>>> {
    let shot = if let Some(screen) = req.screen {
        require_mode_capability(ctx.mode, ModeCapability::ComputerInput)?;
        let unapproved: Vec<String> = live_windows(ctx.driver)
            .await?
            .into_iter()
            .filter(|w| w.visible || w.is_focused)
            .filter(|w| !ctx.control.is_granted(ctx.conversation_id, w))
            .map(|w| w.app_name)
            .collect();
        if !unapproved.is_empty() {
            return Err(AppError::coded(
                "CMP-047",
                ErrorClass::UserFixable,
                format!(
                    "A whole-display capture would include windows that are not authorised ({}). Capture one authorised window instead.",
                    unapproved.join(", ")
                ),
            ));
        }
        let _op = begin_op(ctx, "screenshot", None);
        ctx.driver
            .screenshot(&ComputerScreenshotRequest {
                screen: Some(screen),
                ..Default::default()
            })
            .await?
    } else {
        if clean(req.app.as_deref()).is_none() && clean(req.window_id.as_deref()).is_none() {
            return Err(unresolved("name the app or window_id to capture"));
        }
        let window =
            resolve_target_window(ctx.driver, req.app.as_deref(), req.window_id.as_deref()).await?;
        let op = begin_op(ctx, "screenshot", Some(&window.app_name));
        let mut own_stop = op.stop_rx.clone();
        let rx = cancel_rx.unwrap_or(&mut own_stop);
        if let Err(reason) = authorize_window(ctx, &window, "capture a screenshot", rx).await? {
            return Ok(Err(reason));
        }
        reverify_window(ctx.driver, &window).await?;
        let mut shot = ctx
            .driver
            .screenshot(&ComputerScreenshotRequest {
                window_id: Some(window.id.clone()),
                ..Default::default()
            })
            .await?;
        shot.app = Some(window.app_name.clone());
        shot.window_id = Some(window.id.clone());
        shot
    };
    let mut hasher = DefaultHasher::new();
    shot.base64_png.hash(&mut hasher);
    ctx.record_trace(
        COMPUTER_SCREENSHOT_TOOL_NAME,
        None,
        format!(
            "app={} window={} width={} height={}",
            shot.app.as_deref().unwrap_or("display"),
            shot.window_id.as_deref().unwrap_or("-"),
            shot.width.unwrap_or(0),
            shot.height.unwrap_or(0)
        ),
    );
    Ok(Ok(AuthorizedScreenshot {
        shot,
        digest: hasher.finish(),
    }))
}

#[cfg(test)]
mod tests {
    use super::ComputerControl;

    #[test]
    fn a_snapshot_id_reissued_after_eviction_still_forgets_every_earlier_reference() {
        let control = ComputerControl::default();
        control.remember_snapshot("s1", "w-10");
        control.remember_snapshot("s2", "w-20");
        for n in 3..=257 {
            control.remember_snapshot(&format!("s{n}"), "w-10");
        }
        assert_eq!(
            control.snapshot_window("s1"),
            None,
            "s1 is past the remembered references"
        );
        assert_eq!(control.snapshot_window("s3").as_deref(), Some("w-10"));

        // The driver restarted and hands out `s1` again, long after it left the deque.
        control.remember_snapshot("s1", "w-20");
        for n in 2..=257 {
            assert_eq!(
                control.snapshot_window(&format!("s{n}")),
                None,
                "s{n} is from before the restart"
            );
        }
        assert_eq!(control.snapshot_window("s1").as_deref(), Some("w-20"));

        // Within the new driver state, fresh ids are remembered as usual.
        control.remember_snapshot("s2", "w-10");
        assert_eq!(control.snapshot_window("s1").as_deref(), Some("w-20"));
        assert_eq!(control.snapshot_window("s2").as_deref(), Some("w-10"));
    }
}
