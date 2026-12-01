use super::*;

#[test]
fn accepts_release_bundle_types_and_rejects_insecure_channel_urls() {
    for bundle in [
        BundleType::Deb,
        BundleType::AppImage,
        BundleType::Msi,
        BundleType::Nsis,
        BundleType::App,
    ] {
        assert!(package_kind(Some(bundle)) == PackageKind::Native);
    }
    assert!(package_kind(None) == PackageKind::PackageManager);
    for url in [
        "http://example.com",
        "https://user@example.com",
        "https://user:pass@example.com",
        "https://example.com/a#channel",
        "file:///etc/passwd",
    ] {
        assert!(endpoint_url(url).is_err());
    }
    assert_eq!(
        endpoint_url(" https://example.com/latest ").unwrap().path(),
        "/latest"
    );
}

#[test]
fn desktop_source_survives_reopen_rejects_invalid_changes_and_clears_in_its_profile() {
    let first_dir = tempfile::tempdir().unwrap();
    let second_dir = tempfile::tempdir().unwrap();
    let initial = Updates::new(first_dir.path());
    assert_eq!(initial.read_source().unwrap(), None);
    initial
        .set_source(Some(" https://example.com/stable "))
        .unwrap();
    drop(initial);

    let reopened = Updates::new(first_dir.path());
    let independent = Updates::new(second_dir.path());
    assert_eq!(independent.read_source().unwrap(), None);
    for invalid in [
        "not a URL",
        "http://example.com/unstable",
        "https://user:pass@example.com",
        "https://example.com/#test",
    ] {
        assert!(reopened.set_source(Some(invalid)).is_err());
        assert_eq!(
            reopened.read_source().unwrap().as_deref(),
            Some("https://example.com/stable")
        );
    }
    reopened
        .set_source(Some("https://example.com/preview"))
        .unwrap();
    assert_eq!(
        Updates::new(first_dir.path())
            .read_source()
            .unwrap()
            .as_deref(),
        Some("https://example.com/preview")
    );
    reopened.set_source(None).unwrap();
    reopened.set_source(None).unwrap();
    assert_eq!(Updates::new(first_dir.path()).read_source().unwrap(), None);
}

#[test]
fn malformed_endpoint_reports_the_url_parser_reason() {
    for malformed in ["https://[not-an-ip]/", "https://example.com:not-a-port"] {
        let reason = Url::parse(malformed).unwrap_err().to_string();
        assert!(endpoint_url(malformed).unwrap_err().contains(&reason));
    }
}

#[test]
fn only_an_unexpired_offer_for_the_same_channel_and_version_is_installable() {
    let stable = endpoint_url("https://example.com/stable").unwrap();
    let beta = endpoint_url("https://example.com/beta").unwrap();
    let checked = (&stable, "1.2.3");
    assert!(matches_offer(
        checked,
        (&stable, "1.2.3"),
        VALID_FOR - Duration::from_millis(1)
    ));
    assert!(!matches_offer(checked, (&stable, "1.2.3"), VALID_FOR));
    assert!(!matches_offer(checked, (&beta, "1.2.3"), Duration::ZERO));
    assert!(!matches_offer(checked, (&stable, "1.2.4"), Duration::ZERO));
}

#[test]
fn setting_source_while_an_update_holds_the_lock_keeps_the_stored_channel() {
    let dir = tempfile::tempdir().unwrap();
    let settings = Updates::new(dir.path());
    settings
        .set_source(Some("https://example.com/stable"))
        .unwrap();
    let _active = settings.offer.try_lock().unwrap();
    assert!(settings.set_source(None).is_err());
    assert_eq!(
        settings.read_source().unwrap().as_deref(),
        Some("https://example.com/stable")
    );
}

#[test]
fn damaged_source_keeps_build_info_and_supports_repair_or_clear_without_changing_other_files() {
    let dir = tempfile::tempdir().unwrap();
    let neighboring = dir.path().join("profile-setting");
    std::fs::write(&neighboring, b"unrelated user setting").unwrap();
    let settings = Updates::new(dir.path());
    let info = || {
        settings.info(
            PackageKind::Native,
            Some("https://example.com/default".into()),
        )
    };
    let original = info();

    for (damaged, replacement) in [
        (
            b"https://[bad-host]/".as_slice(),
            Some("https://example.com/repaired"),
        ),
        (b"\xff\xfe".as_slice(), None),
    ] {
        std::fs::write(&settings.source_file, damaged).unwrap();
        let broken = info();
        assert_eq!(broken.enabled, original.enabled);
        assert!(broken.package_kind == original.package_kind);
        assert_eq!(broken.default_endpoint, original.default_endpoint);
        assert!(broken.custom_endpoint.is_none());
        assert!(broken
            .source_error
            .as_deref()
            .is_some_and(|error| !error.is_empty()));
        let reported_error = broken.source_error.clone().unwrap();
        assert_eq!(broken.ensure_ready().unwrap_err(), reported_error);
        assert_eq!(std::fs::read(&settings.source_file).unwrap(), damaged);
        settings.set_source(replacement).unwrap();
        let repaired = info();
        assert_eq!(repaired.custom_endpoint.as_deref(), replacement);
        assert!(repaired.source_error.is_none());
        assert_eq!(
            std::fs::read(&neighboring).unwrap(),
            b"unrelated user setting"
        );
    }
}
