# Linux desktop client

Install Rust, Node.js, pnpm and the WebKitGTK 4.1 development packages listed in the [project prerequisites](../../README.md). From the repository root on Linux:

```sh
pnpm install --frozen-lockfile
pnpm tauri:dev --client linux
```

Run `pnpm tauri:build --client linux` for the host architecture. The Debian package is written to `clients/linux/target/release/bundle/deb/` and the AppImage to `clients/linux/target/release/bundle/appimage/`. Set the executable bit before launching a downloaded AppImage. An explicit `CARGO_TARGET_DIR` changes the target directory.
