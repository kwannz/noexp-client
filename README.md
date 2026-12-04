# noexp

Local-first AI agent workspace powered by an 8-crate Rust core and a React + TypeScript frontend (Tauri v2 desktop app & local HTTP shell).

## Quick Start

Requires Node.js 22+, pnpm 10+, and the Rust stable toolchain (`pnpm install`).

| Command | Purpose |
|---|---|
| `pnpm dev` | Start Vite frontend dev server (`http://localhost:1420`) |
| `pnpm tauri:dev` | Launch Tauri v2 desktop shell in development mode |
| `pnpm build` | Typecheck (`tsc --noEmit`) and build production frontend (`dist/`) |
| `pnpm check` | Run all 23 enforced architecture, isolation, security & hygiene gates |
| `pnpm test` | Run `typecheck`, Node contract tests, and Rust workspace tests |
| `pnpm metrics` | Print live workspace LOC, file-size limits, and shared-module reuse |

## Environment Variables

Declared in `crates/kernel/src/env.rs` and synced via `node scripts/check-env-registry.mjs --write`.

<!-- env-registry:start -->
| Variable | Value | Default | Meaning |
|---|---|---|---|
| `NOEXP_TEST_MODE` | `1`/`true` or `0`/`false` | off | Marks a test run: the OS keychain is blocked, tool binaries are not auto-discovered and the loopback test gateway is allowed. |
| `NOEXP_SECRET_BACKEND` | `os` or `file` | os (the desktop app and server); file for everything else | Where the API key is stored: the OS keychain or an owner-only file beside the database. |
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
