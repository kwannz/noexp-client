# Windows desktop client

Install Rust with its MSVC toolchain, Visual Studio C++ Build Tools with a Windows SDK, WebView2, Node.js and pnpm. From the repository root in PowerShell:

```powershell
pnpm install --frozen-lockfile
pnpm tauri:dev --client windows
```

Run `pnpm tauri:build --client windows` for the host architecture. The WiX installer is written to `clients/windows/target/release/bundle/msi/` and the NSIS setup executable to `clients/windows/target/release/bundle/nsis/`. An explicit `CARGO_TARGET_DIR` changes the target directory.
