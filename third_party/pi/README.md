# pi 侧车运行时清单（ADR-018）

客户端将上游 `pi` 编码代理作为受操作系统沙箱约束的长生命周期子进程运行（基于 `stdin`/`stdout` JSONL 的 `--mode rpc`）。可执行二进制文件**绝不提交进 Git**；本目录仅固定上游发行版版本、压缩包与二进制 SHA-256 摘要及开源许可证。

## 固定版本

- 上游仓库：<https://github.com/earendil-works/pi>
- 版本：`1.8.0`（标签 `v1.8.0`）
- 许可证：MIT，`Copyright (c) 2026 Earendil Inc.`（见同目录 `LICENSE`）

`manifest.json` 为全部 6 个目标平台记录发行版归档文件名、归档 SHA-256、字节大小、解压格式、包目录与可执行文件名，并在已提取校验的平台（含 `darwin-arm64`）同步固定 `binarySha256`。`crates/drivers/src/pi/` 在每次派生前对可执行文件做流式 SHA-256 校验，失败即拒绝启动（fail-closed）。

## 下载、离线安装与校验

```sh
node scripts/pi-sidecar.mjs --platform darwin-arm64
node scripts/pi-sidecar.mjs --platform darwin-arm64 --archive /path/to/pi-darwin-arm64.tar.gz
node scripts/pi-sidecar.mjs --platform darwin-arm64 --check
node scripts/pi-sidecar.mjs --platform darwin-arm64 --check --require
```

脚本将归档缓存至 `third_party/pi/.cache/`，校验归档与二进制 SHA-256 后原子安装到 `third_party/pi/dist/<platform>/package/`。任何下载中断或哈希不匹配都会清除临时目录并报错退出，不留下半成品二进制。

开发与测试可通过环境变量 `NOEXP_PI_BIN` 指定本地 `pi` 可执行文件路径；正式打包始终使用经 `--check --require` 校验的固定版本产物。

## 升级流程

1. 审阅新标签的发行说明、RPC 与扩展协议文档（`docs/rpc*.md`、`docs/extensions.md`、`docs/security.md`）。
2. 根据上游 `SHA256SUMS` 与实提二进制更新 `manifest.json` 中的 `version`、`tag`、`source` 及各平台 `sha256`、`binarySha256`、`size`。
3. 执行 `node scripts/pi-sidecar.mjs --platform <target> --check --require`、`pnpm check --strict`、`KernelContractFixture` 与红队安全回归测试。
4. 若上游版权声明或许可证文本变更，同步更新 `LICENSE`。

严禁启用 `pi` 自更新（进程固定以 `--offline` 启动），侧车版本仅随客户端更新受控演进。
