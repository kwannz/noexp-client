# 发布签名桌面更新

应用版本来自 crates/desktop/tauri.conf.json。开发构建可直接使用各平台原有命令；允许在构建时只设置公开的 NOEXP_UPDATE_PUBLIC_KEY，再到隔离的签名机处理产物。公钥应使用 Tauri 生成的 .pub 文件的完整内容。可选的 NOEXP_UPDATE_ENDPOINT 与公钥一样在编译桌面客户端时读入，值为 latest.json 的完整 HTTPS 地址，作为更新设置中的默认清单地址；用户在应用设置中保存的地址优先。该地址必须使用 HTTPS，且不能包含凭据或片段，否则更新设置会报错；未设置时没有默认地址，由用户自行填写。clients/stage-release.mjs 和 clients/update-manifest.mjs 需要公钥时，未设置 NOEXP_UPDATE_PUBLIC_KEY 会直接报错退出。应用设置保存用户填写的 HTTPS 清单地址。更新源的服务器只需托管静态文件。

## 构建和签名

1. 在受控签名机使用 pnpm tauri signer generate -w 密钥文件 生成并妥善保管 Tauri 密钥对。已有发行密钥应继续使用。把公钥文件内容设置为 NOEXP_UPDATE_PUBLIC_KEY，构建所有客户端时使用同一公钥。
2. 需要 Tauri 在构建时生成并签署更新包时，将私钥文件内容或绝对路径设置为 TAURI_SIGNING_PRIVATE_KEY，根据密钥保护方式设置 TAURI_SIGNING_PRIVATE_KEY_PASSWORD。运行 pnpm tauri:build --client linux、pnpm tauri:build --client windows 或 pnpm tauri:build --client macos --target universal-apple-darwin。macOS 通用构建先安装 Rust 的 aarch64-apple-darwin 和 x86_64-apple-darwin 目标。已签最新版 Tauri v2 产物的文件名后会附加 .sig。
3. 对分离构建的 AppImage、DEB、NSIS 或 MSI，将原始包放在签名机，在进程环境传入私钥和密码，将 ARTIFACT 设为安装包绝对路径，运行以下命令。macOS 使用 Tauri 为通用 .app 生成的 .app.tar.gz。公证和操作系统的代码签名仍由各平台的发行流程负责。

~~~sh
version=$(node -p "require('./crates/desktop/tauri.conf.json').version")
pnpm tauri signer sign --app-version "$version" "$ARTIFACT"
~~~

4. 将产物及同名 .sig 成对放入同一发行目录。Linux 的 arm64/ 和 x86_64/ 各放一份 .deb 和一份 .AppImage。windows/ 同时放入 x64 的 NSIS -setup.exe 和 WiX .msi。macos/ 放通用 .app.tar.gz。已有的 windows/x86_64/ 和 macos/universal/ 等架构子目录也可直接使用。完整发行共有七个安装包、七份相应的签名，macOS 通用包覆盖两个目标。各系统目录可以单独上传，始终保留文件名和相对路径。

## 验证并生成清单

在清单生成机安装 Node.js 22.12+、tar 和 7-Zip（7z 或 7zz）。安装 msitools 并将 msiinfo 加入 PATH，以便验证必需的 Windows MSI。Linux 可使用发行版软件包，macOS 可使用 Homebrew 的 msitools。Windows 可安装 MSYS2 的 mingw-w64-x86_64-msitools 并将其 bin 目录加入 PATH。[MSYS2 官方软件包](https://packages.msys2.org/packages/mingw-w64-x86_64-msitools)

使用环境中的实际发行目录和 HTTPS 发布基址运行下列命令，RELEASE_BASE_URL 为包所在的目录地址。签名验证只需公钥。

~~~sh
export NOEXP_UPDATE_PUBLIC_KEY="$(cat "$PUBLIC_KEY_FILE")"
node clients/update-manifest.mjs --dir "$RELEASE_DIR" --base-url "$RELEASE_BASE_URL" --version "$version"
node clients/test-release.mjs "$RELEASE_DIR"
~~~

清单工具先验证每个文件和受签名保护的文件名、版本，再检查安装器和 CPU 架构。它检查 Debian 控制文件与实际 ELF、AppImage 运行时的 ELF、NSIS 内 desktop.exe 的 PE 头、MSI 安装数据库以及通用 macOS 程序的 Mach-O 架构表。缺包、缺签名、签名错误、版本混合、架构错放或同一目标重复时会终止。已有 latest.json 仅在整套验证通过后原子替换。验收脚本在临时目录执行完整发行、版本冲突、重复、架构错放、移除 MSI 签名、移除 Windows MSI 和移除 Linux DEB 的场景。

Tauri 查找的 Linux 目标带 -deb 或 -appimage，Windows 目标带 -nsis 或 -msi。macOS 同一份通用包同时服务 darwin-x86_64 和 darwin-aarch64。用户把完整的 HTTPS latest.json 地址填入更新设置。先上传各自目录下的包，最后再上传 latest.json。

## GitHub Actions

Release Installers 支持用户创建的 v* 标签和手动触发。工作流只创建当前运行的 Actions artifacts。为签名构建设置仓库变量 NOEXP_UPDATE_PUBLIC_KEY 和 secret TAURI_SIGNING_PRIVATE_KEY，按需设置 secret TAURI_SIGNING_PRIVATE_KEY_PASSWORD。CI 要求公私钥成对配置，两者都未设置时生成常规开发安装包。签名构建会汇总四份构建结果，检查七个发行包和八个目标，缺少 MSI 或签名即失败。有正式 HTTPS 地址时设置仓库变量 NOEXP_UPDATE_BASE_URL，工作流额外生成 verified-update-manifest artifact。正式地址确定前可以先生成、验证和保存各平台的签名文件。

发布到 GitHub Releases（REL-GH-01）：用户推送 v* 标签且设置了 NOEXP_UPDATE_PUBLIC_KEY 时，publish-github-release 作业用 `--flat` 生成 latest.json。GitHub 的发行附件不分目录，所以每个包的地址只用文件名，指向本标签的 `releases/download/<标签>/`，同名附件会直接报错。作业先建草稿发行并上传全部安装包，再上传 latest.json，最后才公开并标为最新版，用户在中途看不到缺包的更新源。为让应用默认使用这个更新源，把仓库变量 NOEXP_UPDATE_ENDPOINT 设为 `https://github.com/<所有者>/<仓库>/releases/latest/download/latest.json`；构建时读入，作为更新设置里的默认地址。手动触发的运行不发布，只保留 Actions artifacts。

官方格式和 CLI 参数见 [Tauri Updater](https://v2.tauri.app/plugin/updater/) 和 [Tauri CLI signer](https://v2.tauri.app/reference/cli/#signer-sign)。
