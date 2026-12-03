//! Unified static command registry shared by both `desktop` and `server` shells (M12 #4).
//!
//! Commands are declared by domain in `command_registry/<domain>.rs`, one `command_domain!`
//! block per file, so feature branches touching different domains edit different files
//! (HOTSPOT-CMD-01). This module is still the only registry: one entry type, one lookup,
//! one validation (`validate_command_registry`, run at startup) that checks every `Command`
//! variant is declared in exactly one domain under its serde wire name, and one dispatch path
//! (`dispatch_command` / `dispatch_raw_command`).

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, OnceLock};

use serde::de::value::MapDeserializer;
use serde::Deserialize;
use serde_json::Value;
use ts_rs::TS;

use crate::Command;
use kernel::{AppError, AppResult, EventSink};

use crate::wiring::AppContext;

pub type CommandFuture<'a> = Pin<Box<dyn Future<Output = AppResult<Value>> + Send + 'a>>;
pub(crate) type CommandHandler =
    fn(&AppContext, Command, Arc<dyn EventSink>, CommandSource) -> CommandFuture<'_>;

pub(crate) struct CommandEntry {
    pub name: &'static str,
    pub handler: CommandHandler,
    available_over_http: bool,
    loopback_peer_only: bool,
    /// The TypeScript type of the handler's answer, derived from the handler body's Rust type.
    #[cfg(test)]
    result_binding: result_types::ResultBindingFn,
}

/// FE-STATE-07: a command answer whose shape the Rust code does not declare (a JSON value a
/// driver produced or a handler built with `json!`). TypeScript sees `unknown` and must check
/// the value before reading it; the wire JSON is the inner value unchanged.
#[derive(serde::Serialize)]
#[serde(transparent)]
pub struct UntypedJson(pub Value);

impl TS for UntypedJson {
    type WithoutGenerics = Self;

    fn name() -> String {
        "unknown".to_owned()
    }

    fn inline() -> String {
        Self::name()
    }

    fn inline_flattened() -> String {
        panic!("an untyped command result cannot be flattened into another type")
    }

    fn decl() -> String {
        format!("type UntypedJson = {};", Self::name())
    }

    fn decl_concrete() -> String {
        Self::decl()
    }
}

impl CommandEntry {
    const fn desktop_only(mut self) -> Self {
        self.available_over_http = false;
        self
    }

    /// Over HTTP, only a client on this machine may call it (ACCT-SIGNIN-01: sign-in opens a
    /// loopback callback port that only this machine's browser can reach). A LAN client gets
    /// `ACC-040`. The `Host` header is never trusted for this; the peer address is.
    const fn loopback_peer_only(mut self) -> Self {
        self.loopback_peer_only = true;
        self
    }
}

/// The declarations of one domain file. `name_of` maps the domain's own variants to their
/// wire names and answers `None` for every other variant.
struct CommandDomain {
    name: &'static str,
    entries: &'static [CommandEntry],
    name_of: fn(&Command) -> Option<&'static str>,
}

/// Who sent a command. `Native` is the desktop window and in-process callers (scheduler, global
/// shortcut, tests): every command is available. `Http` is the HTTP shell: `desktop_only`
/// commands are rejected as unknown, and `loopback_peer_only` commands need a peer on this
/// machine.
#[derive(Clone, Copy)]
pub(crate) enum CommandSource {
    Native,
    Http { loopback_peer: bool },
}

fn command_variant_mismatch(expected: &str, actual: &str) -> AppError {
    AppError::bug(
        "APP-011",
        format!("Command dispatch table mismatch: expected '{expected}', received '{actual}'"),
        file!(),
        line!(),
    )
}

/// Builds one `CommandEntry`. `direct` handlers run on the caller's async task;
/// `blocking` handlers move to `spawn_blocking` because they hold SQLite for long reads.
macro_rules! command_entry {
    (direct $name:literal, $pat:pat => |$ctx:ident $(, $sink:ident $(, $source:ident)?)?| $body:expr) => {
        $crate::command_registry::CommandEntry {
            name: $name,
            available_over_http: true,
            loopback_peer_only: false,
            #[cfg(test)]
            result_binding: |dir| {
                $crate::command_registry::result_types::result_binding_of(dir, |ctx_owned, cmd, _sink| async move {
                    let $ctx = &ctx_owned;
                    $(let $sink = _sink; $(let $source = $crate::command_registry::CommandSource::Native;)?)?
                    match cmd {
                        $pat => kernel::AppResult::Ok($body),
                        other => Err($crate::command_registry::command_variant_mismatch(
                            $name,
                            $crate::command_registry::command_name(&other).unwrap_or("<undeclared>"),
                        )),
                    }
                })
            },
            handler: |$ctx, cmd, _sink, _source| {
                Box::pin(async move {
                    $(let $sink = _sink; $(let $source = _source;)?)?
                    match cmd {
                        $pat => Ok(serde_json::to_value($body)?),
                        other => Err($crate::command_registry::command_variant_mismatch(
                            $name,
                            $crate::command_registry::command_name(&other).unwrap_or("<undeclared>"),
                        )),
                    }
                })
            },
        }
    };
    (blocking $name:literal, $pat:pat => |$ctx:ident| $body:expr) => {
        $crate::command_registry::CommandEntry {
            name: $name,
            available_over_http: true,
            loopback_peer_only: false,
            #[cfg(test)]
            result_binding: |dir| {
                $crate::command_registry::result_types::result_binding_of(dir, |ctx_owned, cmd, _sink| async move {
                    let $ctx = &ctx_owned;
                    match cmd {
                        $pat => kernel::AppResult::Ok($body),
                        other => Err($crate::command_registry::command_variant_mismatch(
                            $name,
                            $crate::command_registry::command_name(&other).unwrap_or("<undeclared>"),
                        )),
                    }
                })
            },
            handler: |$ctx, cmd, _sink, _source| {
                let ctx_owned = $ctx.clone();
                Box::pin(async move {
                    let result = tokio::task::spawn_blocking(
                        move || -> kernel::AppResult<serde_json::Value> {
                            let $ctx = &ctx_owned;
                            match cmd {
                                $pat => Ok(serde_json::to_value($body)?),
                                other => Err($crate::command_registry::command_variant_mismatch(
                                    $name,
                                    $crate::command_registry::command_name(&other)
                                        .unwrap_or("<undeclared>"),
                                )),
                            }
                        },
                    )
                    .await
                    .map_err(|err| {
                        kernel::AppError::Internal(format!(
                            "Blocking SQLite task '{}' panicked or cancelled: {err}",
                            $name
                        ))
                    })?;
                    result
                })
            },
        }
    };
}

/// Declares one domain's commands (GOV-002). Each line produces both the variant-to-name
/// mapping used by typed dispatch and the entry used by raw dispatch, so a command's wire
/// name is written once next to its handler. Expands to the domain's `DOMAIN` static, which
/// the registry lists in `COMMAND_DOMAINS`.
macro_rules! command_domain {
    ($domain:literal; $(
        $kind:ident $name:literal, $variant:ident { $($fields:tt)* }
            => |$ctx:ident $(, $sink:ident $(, $source:ident)?)?| $body:expr $(, $flag:ident)? ;
    )*) => {
        fn name_of(cmd: &$crate::Command) -> Option<&'static str> {
            match cmd {
                $($crate::Command::$variant { .. } => Some($name),)*
                _ => None,
            }
        }

        pub(super) static DOMAIN: $crate::command_registry::CommandDomain =
            $crate::command_registry::CommandDomain {
                name: $domain,
                name_of,
                entries: &[
                    $(
                        command_entry!($kind $name, $crate::Command::$variant { $($fields)* } => |$ctx $(, $sink $(, $source)?)?| $body)
                            $(.$flag())?,
                    )*
                ],
            };
    };
}

mod account;
mod approvals;
mod browser;
mod chat;
mod computer;
mod config;
mod group;
mod memory;
mod plugins;
#[cfg(test)]
mod result_types;
mod schedule;
mod skills;
mod ssh;
mod studio;
mod tasks;
mod workspace;

/// Every domain file. A domain missing here leaves its variants undeclared, which
/// `validate_command_registry` reports at startup.
static COMMAND_DOMAINS: &[&CommandDomain] = &[
    &account::DOMAIN,
    &approvals::DOMAIN,
    &browser::DOMAIN,
    &chat::DOMAIN,
    &computer::DOMAIN,
    &config::DOMAIN,
    &group::DOMAIN,
    &memory::DOMAIN,
    &plugins::DOMAIN,
    &schedule::DOMAIN,
    &skills::DOMAIN,
    &ssh::DOMAIN,
    &studio::DOMAIN,
    &tasks::DOMAIN,
    &workspace::DOMAIN,
];

fn command_name(cmd: &Command) -> Option<&'static str> {
    COMMAND_DOMAINS
        .iter()
        .find_map(|domain| (domain.name_of)(cmd))
}

/// Captures the variant list serde reports for an unknown tag; every other error is `None`.
#[derive(Debug)]
struct WireNameProbe(Option<&'static [&'static str]>);

impl fmt::Display for WireNameProbe {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("command wire-name probe")
    }
}

impl std::error::Error for WireNameProbe {}

impl serde::de::Error for WireNameProbe {
    fn custom<T: fmt::Display>(_msg: T) -> Self {
        WireNameProbe(None)
    }

    fn unknown_variant(_variant: &str, expected: &'static [&'static str]) -> Self {
        WireNameProbe(Some(expected))
    }
}

/// The wire names of every `Command` variant, as the derived `Deserialize` impl knows them.
fn command_wire_names() -> AppResult<&'static [&'static str]> {
    let probe = MapDeserializer::<_, WireNameProbe>::new(std::iter::once(("cmd", "")));
    match Command::deserialize(probe) {
        Err(WireNameProbe(Some(names))) => Ok(names),
        _ => Err(AppError::bug(
            "APP-010",
            "Could not read the Command wire names from its Deserialize impl",
            file!(),
            line!(),
        )),
    }
}

fn registry_violation(detail: String) -> AppError {
    AppError::bug(
        "APP-010",
        format!("Command registry invariant violated: {detail}"),
        file!(),
        line!(),
    )
}

/// Checks that every entry has a non-empty name, no name is declared twice (within or across
/// domains), every declared name is a `Command` wire name, and every wire name is declared.
fn validate_domains(domains: &[&CommandDomain], wire_names: &[&str]) -> AppResult<()> {
    let mut owner: HashMap<&str, &str> = HashMap::with_capacity(wire_names.len());
    for domain in domains {
        for entry in domain.entries {
            if entry.name.trim().is_empty() {
                return Err(registry_violation(format!(
                    "empty command name entry in domain '{}'",
                    domain.name
                )));
            }
            if let Some(previous) = owner.insert(entry.name, domain.name) {
                return Err(registry_violation(format!(
                    "duplicate command name '{}' (declared in '{previous}' and '{}')",
                    entry.name, domain.name
                )));
            }
        }
    }
    let wire: HashSet<&str> = wire_names.iter().copied().collect();
    for domain in domains {
        for entry in domain.entries {
            if !wire.contains(entry.name) {
                return Err(registry_violation(format!(
                    "'{}' declared in '{}' is not a Command wire name",
                    entry.name, domain.name
                )));
            }
        }
    }
    for name in wire_names {
        if !owner.contains_key(name) {
            return Err(registry_violation(format!(
                "Command variant '{name}' is not declared in any command domain"
            )));
        }
    }
    Ok(())
}

static COMMAND_INDEX: OnceLock<HashMap<&'static str, &'static CommandEntry>> = OnceLock::new();

/// Startup validation of the registry (Card 2.3 / M12 #4, HOTSPOT-CMD-01): unique names and
/// exactly one declaration per `Command` variant. Builds the lookup index on success.
pub fn validate_command_registry() -> AppResult<()> {
    let validation =
        command_wire_names().and_then(|wire_names| validate_domains(COMMAND_DOMAINS, wire_names));
    debug_assert!(
        validation.is_ok(),
        "APP-010: command registry invariant violated: {:?}",
        validation.as_ref().err()
    );
    validation?;
    COMMAND_INDEX.get_or_init(|| {
        COMMAND_DOMAINS
            .iter()
            .flat_map(|domain| domain.entries)
            .map(|entry| (entry.name, entry))
            .collect()
    });
    Ok(())
}

fn command_index() -> AppResult<&'static HashMap<&'static str, &'static CommandEntry>> {
    if let Some(map) = COMMAND_INDEX.get() {
        return Ok(map);
    }
    validate_command_registry()?;
    COMMAND_INDEX.get().ok_or_else(|| {
        AppError::bug(
            "APP-010",
            "Command dispatch index failed to initialize",
            file!(),
            line!(),
        )
    })
}

fn lookup_command(name: &str, source: CommandSource) -> AppResult<Option<CommandHandler>> {
    let Some(entry) = command_index()?
        .get(name)
        .filter(|entry| matches!(source, CommandSource::Native) || entry.available_over_http)
    else {
        return Ok(None);
    };
    if entry.loopback_peer_only
        && matches!(
            source,
            CommandSource::Http {
                loopback_peer: false
            }
        )
    {
        return Err(AppError::coded(
            "ACC-040",
            kernel::ErrorClass::UserFixable,
            format!("'{name}' is only available on the computer running noexp; on this device, enter a key manually"),
        ));
    }
    Ok(Some(entry.handler))
}

pub async fn dispatch_command(
    ctx: &AppContext,
    cmd: Command,
    sink: Arc<dyn EventSink>,
) -> AppResult<Value> {
    let name = command_name(&cmd).ok_or_else(|| {
        registry_violation("a Command variant is not declared in any command domain".to_string())
    })?;
    let handler = lookup_command(name, CommandSource::Native)?
        .ok_or_else(|| AppError::NotFound(format!("Unknown command: {name}")))?;
    handler(ctx, cmd, sink, CommandSource::Native).await
}

/// Dispatches one JSON envelope (`{"cmd": ..., "args": ...}`). Both shells send their envelopes
/// here: the HTTP shell with `CommandSource::Http`, the desktop window's single `invoke_command`
/// with `CommandSource::Native`.
pub(crate) async fn dispatch_raw_command(
    ctx: &AppContext,
    payload: Value,
    source: CommandSource,
    sink: Arc<dyn EventSink>,
) -> AppResult<Value> {
    let cmd_name = payload
        .get("cmd")
        .and_then(Value::as_str)
        .ok_or_else(|| AppError::InvalidInput("Missing string field 'cmd'".to_string()))?;
    let handler = lookup_command(cmd_name, source)?
        .ok_or_else(|| AppError::NotFound(format!("Unknown command: {cmd_name}")))?;
    let cmd_name_owned = cmd_name.to_string();
    let parsed: Command = serde_json::from_value(payload).map_err(|err| {
        AppError::InvalidInput(format!(
            "Invalid arguments for command '{cmd_name_owned}': {err}"
        ))
    })?;
    handler(ctx, parsed, sink, source).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn dummy_handler(
        _ctx: &AppContext,
        _cmd: Command,
        _sink: Arc<dyn EventSink>,
        _source: CommandSource,
    ) -> CommandFuture<'_> {
        Box::pin(async { Ok(Value::Null) })
    }

    fn no_names(_cmd: &Command) -> Option<&'static str> {
        None
    }

    fn no_result(
        dir: &std::path::Path,
    ) -> Result<result_types::CommandResultBinding, ts_rs::ExportError> {
        result_types::result_binding_of(dir, |_ctx, _cmd, _sink| async { AppResult::Ok(()) })
    }

    static DUP_A: CommandDomain = CommandDomain {
        name: "dup_a",
        name_of: no_names,
        entries: &[CommandEntry {
            name: "get_config",
            handler: dummy_handler,
            available_over_http: true,
            loopback_peer_only: false,
            result_binding: no_result,
        }],
    };
    static DUP_B: CommandDomain = CommandDomain {
        name: "dup_b",
        name_of: no_names,
        entries: &[CommandEntry {
            name: "get_config",
            handler: dummy_handler,
            available_over_http: true,
            loopback_peer_only: false,
            result_binding: no_result,
        }],
    };

    #[test]
    fn registry_is_valid_and_indexes_every_command_variant() {
        validate_command_registry().expect("command registry must be valid");
        let wire_names = command_wire_names().expect("wire names");
        let index = command_index().expect("command index initialized");
        assert!(
            wire_names.len() > 100,
            "probe returned {} names",
            wire_names.len()
        );
        assert_eq!(index.len(), wire_names.len());
        for name in wire_names {
            assert!(index.contains_key(name), "'{name}' missing from the index");
        }
    }

    /// Derived from the real enum: every `Command` variant is declared in exactly one domain.
    #[test]
    fn every_command_variant_is_declared_in_exactly_one_domain() {
        for name in command_wire_names().expect("wire names") {
            let owners: Vec<&str> = COMMAND_DOMAINS
                .iter()
                .filter(|domain| domain.entries.iter().any(|entry| entry.name == *name))
                .map(|domain| domain.name)
                .collect();
            assert_eq!(owners.len(), 1, "'{name}' is declared in {owners:?}");
        }
    }

    #[test]
    fn a_domain_left_out_of_the_registry_fails_validation() {
        let wire_names = command_wire_names().expect("wire names");
        let without_ssh: Vec<&CommandDomain> = COMMAND_DOMAINS
            .iter()
            .copied()
            .filter(|domain| domain.name != "ssh")
            .collect();
        let err = validate_domains(&without_ssh, wire_names).expect_err("missing domain must fail");
        assert_eq!(err.code(), "APP-010");
        assert!(err.to_string().contains("_ssh_"), "{err}");
        assert!(
            err.to_string()
                .contains("not declared in any command domain"),
            "{err}"
        );
    }

    /// Every declared name must be the serde wire tag of the variant it is declared with,
    /// otherwise raw HTTP dispatch would route a name to a handler for another variant.
    #[test]
    fn every_declared_name_is_the_serde_wire_tag_of_its_variant() {
        for entry in COMMAND_DOMAINS.iter().flat_map(|domain| domain.entries) {
            match serde_json::from_value::<Command>(json!({ "cmd": entry.name })) {
                Ok(cmd) => assert_eq!(command_name(&cmd), Some(entry.name)),
                Err(err) => {
                    let message = err.to_string();
                    assert!(
                        !message.contains("unknown variant"),
                        "'{}' is not a Command wire name: {message}",
                        entry.name
                    );
                }
            }
        }
    }

    #[test]
    fn duplicate_command_name_across_domains_fails_validation_with_app_010() {
        let err =
            validate_domains(&[&DUP_A, &DUP_B], &["get_config"]).expect_err("duplicate must fail");
        assert_eq!(err.code(), "APP-010");
        assert!(
            err.to_string()
                .contains("duplicate command name 'get_config'"),
            "{err}"
        );
        assert!(err.to_string().contains("'dup_a' and 'dup_b'"), "{err}");
    }

    fn dispatch_over_http(payload: Value) -> AppResult<Value> {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio runtime");
        rt.block_on(async {
            let ctx = AppContext::open_in_memory().expect("in-memory app context");
            let sink = ctx.broadcast_sink();
            dispatch_raw_command(
                &ctx,
                payload,
                CommandSource::Http {
                    loopback_peer: true,
                },
                sink,
            )
            .await
        })
    }

    /// EXT-OPEN-01: the gateway page launcher runs a program on the machine of the process that
    /// owns the app, so only the desktop window reaches it; the Web shell opens a link instead.
    #[test]
    fn open_noexp_page_is_desktop_only() {
        let err =
            dispatch_over_http(json!({ "cmd": "open_noexp_page", "args": { "page": "purchase" } }))
                .expect_err("the HTTP shell must not reach the launcher");
        assert!(
            matches!(&err, AppError::NotFound(message) if message == "Unknown command: open_noexp_page"),
            "{err:?}"
        );
        let index = command_index().expect("command index initialized");
        let entry = index
            .get("open_noexp_page")
            .expect("open_noexp_page is declared");
        assert!(!entry.available_over_http);
    }

    /// EXT-OPEN-01: both shells read the gateway pages of this build from one place, and the
    /// device name is the host name suggestion (or null), never an invented name.
    #[test]
    fn noexp_account_status_lists_this_builds_gateway_pages_over_http() {
        let status = dispatch_over_http(json!({ "cmd": "noexp_account_status" }))
            .expect("account status over HTTP");
        assert_eq!(
            status["pages"]["purchase"],
            json!(format!("{}/purchase", kernel::GATEWAY_ORIGIN))
        );
        assert_eq!(
            status["suggestedDeviceName"],
            json!(drivers::suggested_device_name())
        );
        let extra =
            dispatch_over_http(json!({ "cmd": "noexp_account_status", "args": { "x": 1 } }));
        assert!(extra.is_err(), "unknown arguments are refused: {extra:?}");
    }

    #[test]
    fn unknown_command_name_returns_not_found() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio runtime");
        rt.block_on(async {
            let ctx = AppContext::open_in_memory().expect("in-memory app context");
            let sink = ctx.broadcast_sink();
            let err = dispatch_raw_command(
                &ctx,
                json!({ "cmd": "nonexistent_command_xyz" }),
                CommandSource::Http {
                    loopback_peer: true,
                },
                sink,
            )
            .await
            .expect_err("unknown command must return NotFound");
            assert!(
                matches!(err, AppError::NotFound(_)),
                "expected AppError::NotFound, got {err:?}"
            );
        });
    }
}
