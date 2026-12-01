# macOS desktop client

Install the Xcode Command Line Tools, Rust, Node.js and pnpm. From the repository root on macOS:

```sh
pnpm install --frozen-lockfile
pnpm tauri:dev --client macos
```

Run `pnpm tauri:build --client macos` for the host architecture. Open `clients/macos/target/release/bundle/macos/noexp.app` or use the disk image under `clients/macos/target/release/bundle/dmg/`. An explicit `CARGO_TARGET_DIR` changes the target directory.

The default local build signs the app ad hoc. Verify the app with `codesign --verify --deep --strict`. For one disk image containing Intel and Apple Silicon executables, install both Rust macOS targets and run `pnpm tauri:build --client macos --target universal-apple-darwin`. A public Developer ID release requires a distribution identity and notarization credentials.

Set `CI=true` and pass `--ci` for an unattended disk image build. This keeps the bundler from trying to arrange the disk image window in Finder.
