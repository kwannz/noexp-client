# noexp

Local-first AI agent workspace powered by an 8-crate Rust core and a React + TypeScript frontend (Tauri v2 desktop app & local HTTP shell).

MAIN-MERGE-01、PI-V180-PARITY-01 与 MULTI-PROVIDER-DEEPSEEK-01 持续演进主分支成果：升级并固定 Safe pi v1.8.0（含 `codemode`、`tool_search`、`pi.appendUsage()`、便携 `.agents/skills` 与内置 `pstack` 技能包），新增内置 DeepSeek 与 OpenAI 兼容多模型供应商并行路由（`.noexp_secret` 按 origin 分槽 0600 凭据、单代理按回合隔离、Chat Completions 适配与设置页供应商卡片），保留 0600 文件凭据、WS 零进展转 HTTP SSE 的 NET-015 通知、PE10 优化与计算陷阱测试、35 条非空形式化见证及 S001–S100。完整记录见 [修复台账](docs/fix-ledger.md)、[属性与契约映射](docs/fix-ledger-property-map.md) 和 [变更记录](docs/CHANGELOG.md)。版本仍为 0.1.0。

本轮各门禁、真机验收限制、最终 HEAD 与产物以 `bench/results/main-merge/MAIN-MERGE-01-report.md` 的实际结果为准。

## Quick Start

Requires Node.js 22+, pnpm 10+, and the Rust stable toolchain (`pnpm install`).

| Command | Purpose |
|---|---|
| `pnpm dev` | Start Vite frontend dev server (`http://localhost:1420`) |
| `pnpm tauri:dev` | Launch Tauri v2 desktop shell in development mode |
| `pnpm build` | Typecheck (`tsc --noEmit`) and build production frontend (`dist/`) |
| `pnpm check` | Run all 23 BASE_EXEC gates plus the pinned pi sidecar gate (24 total) |
| `pnpm test` | Run `typecheck`, Node contract tests, and Rust workspace tests |
| `pnpm metrics` | Print live workspace LOC, file-size limits, and shared-module reuse |

## Verification and packaging

Run `cargo fmt --all -- --check`, `node scripts/gen-bindings.mjs --check`, `pnpm typecheck`, `node scripts/check.mjs --strict`, `RUSTFLAGS="-D warnings" cargo check --workspace --tests --features net/test-gateway --locked`, `pnpm verify:formal`, `pnpm test`, and `pnpm bench:100`. Formal verification reports native Kani/TLC availability separately from bounded Rust tests and JS protocol mirrors.

Start the HTTP shell with `cargo run -p server --locked -- --help` for binding and CLI options. Desktop, Web and CLI credentials share `.noexp_secret` beside their database; Unix permissions are 0600. Runtime never reads or writes the OS keychain.

Build five targets with `node scripts/package-client.mjs --target <target>`: `macos-arm64`, `macos-x64`, `windows-x64`, `linux-x64`, `linux-arm64`. Outputs go to ignored `dist-release/<target>/`; verify each using `node scripts/package-client.mjs --verify dist-release/<target>`. Packages include CLI/server, frontend, pinned pi, a manifest and SHA256SUMS.txt. Cross builds establish CLI/server staging, not native GUI acceptance. Windows pi stays unavailable until an OS filesystem sandbox exists.

## Environment Variables

Declared in `crates/kernel/src/env.rs` and synced via `node scripts/check-env-registry.mjs --write`.

<!-- env-registry:start -->
| Variable | Value | Default | Meaning |
|---|---|---|---|
| `NOEXP_TEST_MODE` | `1`/`true` or `0`/`false` | off | Marks a test run: memory secret storage is allowed, tool binaries are not auto-discovered and the loopback test gateway is allowed. |
| `NOEXP_SECRET_BACKEND` | `file` or `memory` | file | Secret storage: an owner-only 0600 file beside the database; memory is available only in test mode. |
| `NOEXP_DATA_DIR` | path | the system app data directory | Absolute directory for an isolated desktop run: database, lock, logs, file credentials and a private WebView. |
| `NOEXP_DIST_DIR` | path | ./dist, then dist next to the server executable | Frontend build the HTTP server serves; empty means unset. |
| `NOEXP_ALLOWED_HOSTS` | comma-separated list | none | Extra Host headers the HTTP server accepts; it never changes the bind address. |
| `NOEXP_WORKSPACE_DOCUMENTS_DIR` | path | the user's Documents folder (Documents in the data directory in test mode) | Folder under which new managed workspaces are created. |
| `NOEXP_LOG` | text | RUST_LOG, then info | Log filter directives (tracing EnvFilter syntax) for the log file and console. |
| `NOEXP_LOG_CONSOLE` | `1`/`true` or `0`/`false` | off | Also print logs to the console in a release build (debug builds always do). |
| `NOEXP_LOG_RETENTION_DAYS` | whole number, 0 to 36,500 | 14 | Days a daily log file is kept. |
| `NOEXP_LOG_MAX_BYTES` | whole number, at least 1 | 209,715,200 | Total size of the log directory, in bytes, above which the oldest log files are deleted. |
| `NOEXP_HOOK_ACTIVE` | `1`/`true` or `0`/`false` | off | Set to 1 by noexp on the lifecycle hook commands it runs; while on, no further hooks fire. |
| `NOEXP_SANDBOX_EXEC_BIN` | path | /usr/bin/sandbox-exec | macOS sandbox-exec binary that confines terminal commands. |
| `NOEXP_PI_BIN` | path | noexp-pi beside the executable, then third_party/pi/dist/<platform>/package/pi | Pinned pi coding-agent binary run in confined RPC mode (ADR-018); SHA-256 verified before spawn. |
| `NOEXP_CUA_DRIVER_BIN` | path | cua-driver in ~/.local/bin, ~/.cargo/bin, PATH, /opt/homebrew/bin or /usr/local/bin | cua-driver executable run in persistent MCP stdio mode for desktop Computer Use (CUA-01). |
| `NOEXP_SPEECH_BIN` | path | /usr/bin/say on macOS; espeak-ng, then espeak, on Linux | Speech engine that renders narration (CREAO-09); it must take the same arguments as the platform's default engine. |
| `NOEXP_WHISPER_BIN` | path | whisper-cli in /opt/homebrew/bin, /usr/local/bin or /usr/bin | whisper.cpp command-line program that transcribes audio offline (CREAO-15). |
| `NOEXP_WHISPER_MODEL` | path | none; offline transcription is unavailable until it is set | whisper.cpp GGML model file used for offline transcription (CREAO-15). |
| `NOEXP_FFMPEG_BIN` | path | ffmpeg in /opt/homebrew/bin, /usr/local/bin or /usr/bin | FFmpeg program that encodes the video studio's MP4 export when the window cannot record video (CREAO-14). |
| `NOEXP_TEST_GATEWAY_ADDR` | text | the real model gateway | Numeric loopback socket address of a local test gateway; needs NOEXP_TEST_MODE=1 and a build with the test-gateway feature. |
| `NOEXP_TEST_GATEWAY_FIRST_BYTE_MS` | whole number, at least 0 | 60,000 | First-byte timeout, in milliseconds, for the loopback test gateway. |
| `NOEXP_TEST_SIGN_IN_WAIT_MS` | whole number, 1 to 300,000 | 300,000 | OAuth callback timeout in milliseconds; only used in test mode with test-gateway enabled. |
| `NOEXP_UPDATE_PUBLIC_KEY` | text, read when the app is compiled | none | Build time: updater signature public key; without it the desktop build has no updater. |
| `NOEXP_UPDATE_ENDPOINT` | text, read when the app is compiled | none | Build time: default update feed URL offered in Settings. |
<!-- env-registry:end -->
