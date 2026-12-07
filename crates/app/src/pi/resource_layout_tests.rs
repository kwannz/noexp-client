//! FINAL-LINUX-RESOURCES-01: resolve installed resources using real temporary layouts.
//! Uses the production candidate search with explicit roots; no source checkout fallback.
//! Both the binary and extension must resolve in every supported installation layout.

use super::super::system_skills::pstack_pack_in;
use super::{
    compile_time_repo_root, extension_in, packaged_pi_in, pstack_resource_roots, resource_roots,
    resource_roots_with_installed,
};
use std::{
    fs,
    path::{Path, PathBuf},
};

fn populate(root: &Path) {
    fs::create_dir_all(root.join("pi/package")).unwrap();
    fs::create_dir_all(root.join("sidecar/pi-extension")).unwrap();
    fs::create_dir_all(root.join("pstack")).unwrap();
    fs::write(root.join("pi/package/pi"), b"resource locator input").unwrap();
    fs::write(root.join("sidecar/pi-extension/noexp.ts"), b"export {};").unwrap();
    fs::write(root.join("pstack/manifest.json"), b"{}").unwrap();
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
        assert_eq!(
            pstack_pack_in(&roots),
            Some(root.join("pstack")),
            "{layout} packaged pstack"
        );
    }
}

#[test]
fn dev_layout_resolves_third_party_pstack_and_packaged_takes_precedence() {
    let tmp = tempfile::tempdir().unwrap();
    let base = tmp.path();
    let source = base.join("repo");
    let portable = base.join("bin");
    fs::create_dir_all(source.join("third_party/pstack")).unwrap();
    fs::write(source.join("third_party/pstack/manifest.json"), b"{}").unwrap();
    let roots = resource_roots(
        Some(&portable.join("noexp")),
        None,
        &base.join("absent-installed"),
        &source,
        None,
    );
    assert_eq!(
        pstack_pack_in(&roots),
        Some(source.join("third_party/pstack")),
        "dev checkout must resolve third_party/pstack"
    );

    populate(&portable);
    assert_eq!(
        pstack_pack_in(&roots),
        Some(portable.join("pstack")),
        "packaged pstack must take precedence over dev checkout"
    );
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
    assert!(pstack_pack_in(&roots).is_none());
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
    assert_eq!(pstack_pack_in(&roots), Some(portable.join("pstack")));
}

#[test]
fn pstack_resource_roots_include_gray_install_and_omit_untrusted_cwd() {
    let roots = pstack_resource_roots();
    assert!(roots.contains(&PathBuf::from("/usr/lib/noexp")));
    assert!(roots.contains(&PathBuf::from("/usr/lib/noexp-gray")));
    assert!(roots.contains(&compile_time_repo_root()));

    let tmp = tempfile::tempdir().unwrap();
    let untrusted_cwd = tmp.path().join("untrusted-cwd");
    populate(&untrusted_cwd);
    let gray_installed = tmp.path().join("usr/lib/noexp-gray");
    let no_cwd_roots = resource_roots_with_installed(
        Some(&tmp.path().join("bin/noexp")),
        None,
        &[&tmp.path().join("usr/lib/noexp"), &gray_installed],
        &tmp.path().join("absent-source"),
        None,
    );
    assert!(
        !no_cwd_roots.contains(&untrusted_cwd),
        "pstack root resolution must never include cwd"
    );
    assert_eq!(pstack_pack_in(&no_cwd_roots), None);

    populate(&gray_installed);
    assert_eq!(
        pstack_pack_in(&no_cwd_roots),
        Some(gray_installed.join("pstack"))
    );
}
