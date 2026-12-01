#!/usr/bin/env python3
"""Exercise signed Linux AppImages through AT-SPI. The target must support damaged-source recovery.

NOEXP_UPDATER_QA_SLOW=1 adds a separate prerelease profile. The loopback feed must
implement /other.json and the slow-started, slow-release and other-requested markers.
A failed slow case is recorded and reported after the mandatory installed tests run.
"""
import hashlib
import os
from pathlib import Path
import signal
import subprocess
import time
from urllib.parse import urljoin, urlsplit

import pyatspi as ax
from gi.repository import GLib

area = Path(os.environ["NOEXP_UPDATER_QA_DIR"]).resolve(strict=True)
url = os.environ["NOEXP_UPDATER_QA_URL"]
starting = os.environ["NOEXP_UPDATER_QA_FROM_VERSION"]
target = os.environ["NOEXP_UPDATER_QA_VERSION"]
installed = area / "noexp.AppImage"

settings_button = ("Toggle settings", "切换设置", "切換設定")
section_names = ("Desktop updates", "桌面客户端更新", "桌面用戶端更新")
section_roles = ("landmark", "region", "section", "group", "panel")
unsaved_names = ("Unsaved", "未保存", "未儲存")
later_names = ("Later", "稍后", "稍後")
field_names = ("Update source (HTTPS)", "更新源（HTTPS）", "更新來源（HTTPS）")
install_names = ("Install and restart", "安装并重启", "安裝並重新啟動")
review_names = ("Review update", "查看更新", "檢視更新")
button_roles = ("push button", "toggle button")
check_names = ("Check for updates", "检查更新", "檢查更新")
current_names = ("up to date", "已是最新版本")
repair_names = ("The saved update source could not be read", "无法读取已保存的更新源", "無法讀取已儲存的更新來源")
preference_file = Path("data/desktop-update-source.url")


def digest(path):
    hasher = hashlib.sha256()
    with path.open("rb") as handle:
        for block in iter(lambda: handle.read(1024 * 1024), b""):
            hasher.update(block)
    return hasher.hexdigest()


def text(node):
    if node.name:
        return node.name
    try:
        return node.queryText().getText(0, 500) or ""
    except (NotImplementedError, RuntimeError, GLib.Error):
        return ""


def nodes(root=None):
    stack = [root if root is not None else ax.Registry.getDesktop(0)]
    while stack:
        node = stack.pop()
        if node is None:
            continue
        try:
            yield node, node.getRoleName(), text(node)
            stack.extend(reversed(list(node)))
        except (RuntimeError, ValueError, GLib.Error):
            # A node may disappear while WebKit publishes a new tree.
            continue


def find(labels, roles=None, root=None, partial=False):
    for node, role, label in nodes(root):
        if roles and role not in roles:
            continue
        if partial and any(value.lower() in label.lower() for value in labels):
            return node
        if not partial and label in labels:
            return node
    return None


def screenshot(filename):
    subprocess.run(["import", "-window", "root", str(area / filename)], check=True)


def wait_for(predicate, description, timeout=35):
    deadline = time.monotonic() + timeout
    last_error = None
    while time.monotonic() < deadline:
        try:
            result = predicate()
            if result:
                return result
        except (FileNotFoundError, RuntimeError, GLib.Error) as error:
            last_error = error
        time.sleep(0.2)
    (area / "last-view.txt").write_text(
        "\n".join(f"{role}: {label}" for _, role, label in nodes()), encoding="utf-8"
    )
    screenshot("linux-update-failure.png")
    raise RuntimeError(f"Timed out waiting for {description}") from last_error


def control(labels, roles=button_roles, root=None):
    return wait_for(lambda: find(labels, roles, root), str(labels))


def click(node):
    try:
        node.queryComponent().scrollTo(ax.SCROLL_ANYWHERE)
    except (NotImplementedError, RuntimeError, GLib.Error):
        pass
    if not node.queryAction().doAction(0):
        raise RuntimeError(f"Accessibility action refused by {text(node)}")


def see(labels, root=None, timeout=35):
    return wait_for(lambda: find(labels, root=root, partial=True), str(labels), timeout)


def open_settings():
    click(control(settings_button))
    return control(section_names, section_roles)


def source_field(section):
    return control(field_names, ("entry", "text", "text area"), section)


def enter_text(field, value):
    field.queryComponent().grabFocus()
    subprocess.run(["xdotool", "key", "ctrl+a"], check=True)
    subprocess.run(["xdotool", "type", "--clearmodifiers", value], check=True)
    wait_for(lambda: field.queryText().getText(0, -1) == value, "edited text")


def save_settings(*, wait_for_close=True):
    click(control(("Save Changes", "保存更改", "儲存變更")))
    if wait_for_close:
        wait_for(lambda: not find(section_names, section_roles), "settings closed after the footer save")


def edit_source(section, endpoint=url):
    assert not find(("Save", "保存", "儲存"), button_roles, section), "Unexpected second source Save button"
    enter_text(source_field(section), endpoint)
    see(unsaved_names, section)


def configure_source(section, endpoint=url):
    edit_source(section, endpoint)
    save_settings()
    return open_settings()


def settings_rules():
    dialog = control(("Settings", "设置", "設定"), ("dialog",))
    for node, _, _ in nodes(dialog):
        state = node.getState()
        if state.contains(ax.STATE_EDITABLE) and (state.contains(ax.STATE_MULTI_LINE) or "tag:textarea" in node.getAttributes()):
            return node
    raise RuntimeError("Custom instructions field not found in the open settings dialog")


def review_with_repeated_input(section):
    review = control(review_names, root=section)
    review.queryComponent().grabFocus()
    rect = review.queryComponent().getExtents(ax.DESKTOP_COORDS)
    subprocess.run(["xdotool", "mousemove", str(rect.x + rect.width // 2),
                    str(rect.y + rect.height // 2), "click", "--repeat", "2", "--delay", "75", "1"], check=True)
    see(("Save your drafts", "保存草稿", "儲存草稿"), section)
    confirm = control(install_names, root=section)
    assert confirm != review, "Review changed into an installation control"
    assert not confirm.getState().contains(ax.STATE_FOCUSED), "Review focused the installation action"
    click(control(later_names, root=section))
    click(control(review_names, root=section))
    later = control(later_names, root=section)
    wait_for(lambda: later.getState().contains(ax.STATE_FOCUSED), "review initially focused Later")
    subprocess.run(["xdotool", "key", "Return"], check=True)
    wait_for(lambda: not find(install_names, button_roles, section), "Enter chose Later")
    click(control(review_names, root=section))
    see(("Save your drafts", "保存草稿", "儲存草稿"), section)


def set_feed(mode):
    (area / "mode").write_text(mode, encoding="utf-8")


def launch(profile=area):
    profile.mkdir(mode=0o700, exist_ok=True)
    env = os.environ.copy()
    data = str(profile / "data")
    env.update(NOEXP_TEST_MODE="1", NOEXP_SECRET_BACKEND="file", NOEXP_TEST_DATA_DIR=data,
               NOEXP_DATA_DIR=data, APPIMAGE_EXTRACT_AND_RUN="1")
    for key, name in (("XDG_CONFIG_HOME", "config"), ("XDG_CACHE_HOME", "cache"),
                      ("XDG_DATA_HOME", "share"), ("TMPDIR", "tmp")):
        path = profile / name
        path.mkdir(mode=0o700, exist_ok=True)
        env[key] = str(path)
    with (profile / "desktop.log").open("a") as log:
        return subprocess.Popen([str(installed)], cwd=profile, env=env, stdout=log,
                                stderr=log, start_new_session=True)


def process_identity(pid):
    path = Path("/proc") / str(pid)
    try:
        fields = (path / "stat").read_text().rsplit(") ", 1)[1].split()
        if fields[0] != "Z" and path.stat().st_uid == os.geteuid():
            return (pid, fields[19])  # PID and kernel start time
    except (FileNotFoundError, ProcessLookupError):
        pass
    return None


def native_identity():
    button = find(settings_button, button_roles)
    app = button.getApplication() if button else None
    return process_identity(app.get_process_id()) if app else None


def stop(wrapper, native):
    if wrapper is not None and wrapper.poll() is None:
        try:
            os.killpg(wrapper.pid, signal.SIGTERM)
            wrapper.wait(timeout=6)
        except subprocess.TimeoutExpired:
            os.killpg(wrapper.pid, signal.SIGKILL)
            wrapper.wait(timeout=6)
        except ProcessLookupError:
            pass
    if native and process_identity(native[0]) == native:
        try:
            os.kill(native[0], signal.SIGTERM)
        except ProcessLookupError:
            pass


def stop_and_wait(wrapper, native):
    stop(wrapper, native)
    if native:
        wait_for(lambda: process_identity(native[0]) != native, "closed native process")


def capture_current(section, filename):
    field = source_field(section)
    field.queryComponent().grabFocus()
    rect = field.queryComponent().getExtents(ax.DESKTOP_COORDS)
    subprocess.run(["xdotool", "mousemove", str(rect.x + 8), str(rect.y + 3),
                    "click", "--repeat", "3", "5"], check=True)
    screenshot(filename)


def recover_source(expected):
    source = area / preference_file
    assert source.read_text().strip() == url, "Expected the saved source before corrupting it"
    marker = source.with_name("updater-qa-neighbor")
    sentinel = os.urandom(24)
    with marker.open("xb") as output:
        output.write(sentinel)
    source.write_bytes(b"\xffinvalid-utf8")
    wrapper = native = None
    try:
        wrapper = launch()
        native = wait_for(native_identity, "installed desktop with damaged setting")
        section = open_settings()
        see(repair_names, section)
        assert source_field(section).queryText().getText(0, -1) == ""
        assert not control(check_names, root=section).getState().contains(ax.STATE_ENABLED)
        clear = control(("Clear", "清除"), root=section)
        assert clear.getState().contains(ax.STATE_ENABLED), "Clear must work with an empty input"
        capture_current(section, "linux-update-damaged-source.png")
        click(clear)
        see(unsaved_names, section)
        assert source.read_bytes() == b"\xffinvalid-utf8", "Clear must wait for the footer save"
        save_settings()
        section = open_settings()
        wait_for(lambda: not source.exists() and not find(repair_names, root=section, partial=True),
                 "damaged source removed and repair message dismissed")
        assert marker.read_bytes() == sentinel
        section = configure_source(section)
        wait_for(lambda: source.read_text().strip() == url, "drawer Save Changes persisted replacement HTTPS source")
        assert source_field(section).queryText().getText(0, -1) == url, "Drawer lost saved source"
        see(current_names, section)
        # Exercise the manual check after the save-triggered check has settled.
        click(control(check_names, root=section))
        see(current_names, section)
        assert marker.read_bytes() == sentinel and digest(installed) == expected
        capture_current(section, "linux-update-recovered.png")
        print("Damaged preference blocked checking; explicit clear, re-save and same-version "
              "check succeeded, neighboring sentinel and installed file unchanged", flush=True)
    finally:
        stop_and_wait(wrapper, native)


def slow_source_check(before):
    profile = area / "slow-profile"
    second = urljoin(url, "/other.json")
    started, release, requested = (area / name for name in ("slow-started", "slow-release", "other-requested"))
    for marker in (started, release, requested):
        marker.unlink(missing_ok=True)
    wrapper = native = None
    available = (f"Version {target} is available", f"可更新至 {target}")
    busy = ("Saving…", "保存中…", "儲存中…")
    try:
        set_feed("same")
        wrapper = launch(profile)
        native = wait_for(native_identity, "prerelease for slow source check")
        section = open_settings()
        section = configure_source(section)
        see(current_names, section)
        set_feed("slow")
        click(control(check_names, root=section))
        wait_for(started.exists, "A request reached the loopback server", 12)
        held_at = time.monotonic()
        rules_before = settings_rules().queryText().getText(0, -1)
        enter_text(settings_rules(), "First settings session draft")
        edit_source(section, second)
        save_settings(wait_for_close=False)
        source = profile / preference_file

        def assert_no_save_error():
            for node, role, label in nodes(section):
                if role in ("alert", "notification"):
                    detail = label or " ".join(value for _, _, value in nodes(node) if value)
                    if detail:
                        raise AssertionError(f"Saving B during the A check failed: {detail}")

        submitted_at = time.monotonic()

        def source_write_started():
            assert_no_save_error()
            if source.read_text().strip() == second:
                return True
            # Keep A held across the native write attempt, including a fast busy rejection.
            return time.monotonic() - submitted_at >= 1.0 and find(busy)

        wait_for(source_write_started, "B save pending or acknowledged while A is held", 6)
        # Switch away via the toolbar while the footer save is queued. Reopen a
        # different settings session and give it a draft before the old receipt.
        click(control(settings_button))
        wait_for(lambda: not find(section_names, section_roles), "previous settings closed during save")
        section = open_settings()
        new_draft = "Second settings session draft"
        enter_text(settings_rules(), new_draft)
        assert time.monotonic() - held_at < 18, "A timed out before we reopened settings"
        release.touch()

        def checked_second():
            assert find(section_names, section_roles), "Old save closed the newer settings drawer"
            assert_no_save_error()
            if find(available, root=section, partial=True):
                raise AssertionError("The stale A offer appeared after switching to B")
            return (requested.exists() and source.read_text().strip() == second
                    and find(current_names, root=section, partial=True))
        wait_for(checked_second, "real B check and persistent source after A completed", 25)
        assert settings_rules().queryText().getText(0, -1) == new_draft, "Old save disturbed the new draft"
        assert digest(installed) == before
        stop_and_wait(wrapper, native)
        requested.unlink()
        wrapper = launch(profile)
        native = wait_for(native_identity, "prerelease restarted with B")
        section = open_settings()
        wait_for(requested.exists, "startup requested B")
        see(current_names, section)
        assert settings_rules().queryText().getText(0, -1) == rules_before, "Old save committed stale settings"
        assert source_field(section).queryText().getText(0, -1) == second, "Restart lost the saved B source"
        assert source.read_text().strip() == second and digest(installed) == before, "B or the installed image changed"
        print("Delayed A completed; B remained selected, was checked again after restart, "
              "and the old offer was discarded", flush=True)
    finally:
        release.touch()
        stop_and_wait(wrapper, native)
        set_feed("same")


def acceptance():
    endpoint = urlsplit(url)
    if endpoint.scheme != "https" or endpoint.hostname not in ("localhost", "127.0.0.1", "::1"):
        raise ValueError("Installed update tests require a loopback HTTPS feed")
    if os.geteuid() == 0 or installed.is_symlink() or installed.stat().st_uid != os.geteuid():
        raise RuntimeError("Run as the non-root owner of the temporary AppImage copy")
    if not os.access(installed, os.X_OK | os.W_OK):
        raise RuntimeError("The temporary AppImage must be executable and writable")
    before = digest(installed)
    expected = (area / "expected.sha256").read_text().split()[0]
    assert before != expected and starting != target, "Supply distinct starting and target releases"
    available = (f"Version {target} is available", f"可更新至 {target}")
    slow_failure = None
    if os.environ.get("NOEXP_UPDATER_QA_SLOW") == "1":
        try:
            slow_source_check(before)
        except Exception as error:
            slow_failure = str(error)
            print(f"RED: optional slow-source case: {slow_failure}", flush=True)
        (area / "slow-result.txt").write_text(
            f"RED: {slow_failure}\n" if slow_failure is not None else "PASS\n", encoding="utf-8")
    wrapper = native = None
    try:
        set_feed("same")
        wrapper = launch()
        native = wait_for(native_identity, "native prerelease")
        section = open_settings()
        section = configure_source(section)
        see(current_names, section)
        print(f"{starting} reports current on the same-version feed; SHA-256 {before}", flush=True)

        set_feed("bad")
        click(control(check_names, root=section))
        see(available, section)
        review_with_repeated_input(section)
        screenshot("linux-update-review.png")
        click(control(("Later", "稍后", "稍後"), root=section))
        wait_for(lambda: not find(install_names, button_roles, section), "closed installation confirmation")
        assert digest(installed) == before
        print("Deferred the offer without changing the installed file", flush=True)

        previous = native
        stop_and_wait(wrapper, native)
        wrapper = launch()
        native = wait_for(native_identity, "reopened native prerelease")
        assert native != previous
        see(available)  # No manual check: startup must read the saved source.
        click(control(review_names))
        click(control(install_names))
        close = control(("Close", "关闭", "關閉"))
        error = see(("signature verification failed", "invalid signature", "签名", "簽章", "minisign"))
        assert not find(install_names, button_roles) and digest(installed) == before
        print(f"Automatic check found the update; corrupt download rejected: {text(error)}", flush=True)
        screenshot("linux-update-rejected.png")
        click(close)

        set_feed("good")
        section = open_settings()
        click(control(check_names, root=section))
        see(available, section)
        click(control(review_names, root=section))
        click(control(install_names, root=section))
        wait_for(lambda: digest(installed) == expected, "installed digest matching the signed release", 150)

        previous = native
        def replacement():
            candidate = native_identity()
            return candidate if candidate and candidate != previous else None
        native = wait_for(replacement, "restarted signed desktop", 100)
        section = open_settings()
        field = source_field(section)
        assert field.queryText().getText(0, -1) == url, "Restart lost the custom update source"
        see(current_names, section, 45)
        capture_current(section, "linux-update-installed.png")
        print(f"Installed {target}; native PID {previous[0]} → {native[0]}; SHA-256 {expected}", flush=True)
        print("Relaunched application retained its source and reports current", flush=True)
    finally:
        stop_and_wait(wrapper, native)
    recover_source(expected)
    if slow_failure is not None:
        raise AssertionError(f"Install and damaged-source cases passed; slow-source case failed: {slow_failure}")


if __name__ == "__main__":
    acceptance()
