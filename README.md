# NOEXP

本地优先 AI 工作区客户端（Rust + React / TypeScript + Tauri v2），支持 **macOS**、**Windows**、**Linux**。官网与控制台：https://ai.noexp.net

## 下载客户端（v0.1.0）

完整发布页：https://github.com/kwannz/noexp/releases/latest

| 系统 | 适用架构 | 下载链接 |
| --- | --- | --- |
| **macOS** | Apple Silicon + Intel 通用 | [noexp-macos-universal-0.1.0.dmg](https://github.com/kwannz/noexp/releases/download/v0.1.0/noexp-macos-universal-0.1.0.dmg) |
| **Windows** | 64 位（推荐安装版） | [noexp-windows-x64-0.1.0-setup.exe](https://github.com/kwannz/noexp/releases/download/v0.1.0/noexp-windows-x64-0.1.0-setup.exe) |
| **Windows** | 64 位（MSI 安装包） | [noexp-windows-x64-0.1.0.msi](https://github.com/kwannz/noexp/releases/download/v0.1.0/noexp-windows-x64-0.1.0.msi) |
| **Linux (x64)** | Ubuntu / Debian | [noexp-linux-x64-0.1.0.deb](https://github.com/kwannz/noexp/releases/download/v0.1.0/noexp-linux-x64-0.1.0.deb) |
| **Linux (x64)** | 免安装单文件 | [noexp-linux-x64-0.1.0.AppImage](https://github.com/kwannz/noexp/releases/download/v0.1.0/noexp-linux-x64-0.1.0.AppImage) |
| **Linux (ARM64)** | Ubuntu / Debian | [noexp-linux-arm64-0.1.0.deb](https://github.com/kwannz/noexp/releases/download/v0.1.0/noexp-linux-arm64-0.1.0.deb) |
| **Linux (ARM64)** | 免安装单文件 | [noexp-linux-arm64-0.1.0.AppImage](https://github.com/kwannz/noexp/releases/download/v0.1.0/noexp-linux-arm64-0.1.0.AppImage) |

> **macOS 首次打开提示**：拖入 `/Applications` 后如遇系统拦截，在终端执行一次：`xattr -cr /Applications/noexp.app`

## 本地开发

依赖：Node.js 22+、pnpm 10+、Rust stable（首次执行 `pnpm install`）。

| 命令 | 说明 |
| --- | --- |
| `pnpm dev` | 启动前端开发服务（`http://localhost:1420`） |
| `pnpm tauri:dev` | 启动桌面客户端开发模式 |
| `pnpm build` | 前端类型检查并构建 `dist/` |
| `pnpm check` | 运行全部 24 项静态门禁检查 |
| `pnpm test` | 运行 TypeScript、Node 与 Rust 测试 |
| `cargo run -p server --locked -- --help` | 启动本地 HTTP / Web 服务 |

工程文档：[变更记录](docs/CHANGELOG.md) · [问题台账](docs/fix-ledger.md)

<details>
<summary>环境变量参考（Environment Variables，由 <code>crates/kernel/src/env.rs</code> 自动同步）</summary>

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

</details>
