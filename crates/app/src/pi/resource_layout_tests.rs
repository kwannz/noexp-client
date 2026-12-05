//! FINAL-LINUX-RESOURCES-01: resolve installed resources using real temporary layouts.
//! Uses the production candidate search with explicit roots; no source checkout fallback.
//! Both the binary and extension must resolve in every supported installation layout.

use super::{extension_in, packaged_pi_in, resource_roots};
use std::{fs, path::Path};

fn populate(root: &Path) {
    fs::create_dir_all(root.join("pi/package")).unwrap();
    fs::create_dir_all(root.join("sidecar/pi-extension")).unwrap();
    fs::write(root.join("pi/package/pi"), b"resource locator input").unwrap();
    fs::write(root.join("sidecar/pi-extension/noexp.ts"), b"export {};").unwrap();
}

#[test]
fn installed_layouts_resolve_binary_and_extension_without_source_checkout() {
    for layout in ["system", "appimage", "sibling", "portable", "macos"] {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path();
        let exe = base.join("usr/bin/noexp");
        let app_dir = base.join("appimage");
        let installed = base.join("usr/lib/noexp");
        let root = match layout {
            "system" => installed.clone(),
            "appimage" => app_dir.join("usr/lib/noexp"),
            "sibling" => base.join("usr/bin/resources"),
            "portable" => base.join("usr/bin"),
            "macos" => base.join("usr/Resources"),
            _ => unreachable!(),
        };
        populate(&root);
        let roots = resource_roots(
            Some(&exe),
            Some(&app_dir),
            &installed,
            &base.join("absent-source"),
            None,
        );
        assert_eq!(
            packaged_pi_in(&roots, "linux-x64", "pi"),
            Some(root.join("pi/package/pi")),
            "{layout}"
        );
        assert_eq!(
            extension_in(&roots).unwrap(),
            root.join("sidecar/pi-extension/noexp.ts"),
            "{layout}"
        );
    }
}

#[test]
fn missing_resources_fail_and_portable_resources_take_precedence() {
    let tmp = tempfile::tempdir().unwrap();
    let base = tmp.path();
    let installed = base.join("lib/noexp");
    let portable = base.join("bin");
    let roots = resource_roots(
        Some(&portable.join("noexp")),
        None,
        &installed,
        &base.join("absent"),
        None,
    );
    assert!(packaged_pi_in(&roots, "linux-x64", "pi").is_none());
    assert_eq!(extension_in(&roots).unwrap_err().code(), "PI-020");
    populate(&installed);
    populate(&portable);
    assert_eq!(
        packaged_pi_in(&roots, "linux-x64", "pi"),
        Some(portable.join("pi/package/pi"))
    );
    assert_eq!(
        extension_in(&roots).unwrap(),
        portable.join("sidecar/pi-extension/noexp.ts")
    );
}
