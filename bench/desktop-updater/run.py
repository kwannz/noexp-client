#!/usr/bin/env python3
"""Verify a real Linux AppImage update in a disposable desktop and profile."""

import argparse
from functools import partial
import hashlib
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import platform
import shutil
import signal
import ssl
import subprocess
import sys
import tempfile
import threading
import time
from urllib.parse import quote


def digest(path):
    value = hashlib.sha256()
    with path.open("rb") as file:
        for chunk in iter(lambda: file.read(1024 * 1024), b""):
            value.update(chunk)
    return value.hexdigest()


def tls_context(directory):
    def openssl(*args):
        subprocess.run(["openssl", *args], cwd=directory, check=True, stdout=subprocess.DEVNULL,
                       stderr=subprocess.PIPE)

    openssl("req", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "1", "-subj",
            "/CN=noexp disposable updater test", "-addext", "basicConstraints=critical,CA:TRUE",
            "-keyout", "issuer.key", "-out", "issuer.pem")
    openssl("req", "-new", "-newkey", "rsa:2048", "-nodes", "-subj", "/CN=localhost",
            "-keyout", "server.key", "-out", "server.csr")
    (directory / "extensions.cnf").write_text(
        "basicConstraints=critical,CA:FALSE\nextendedKeyUsage=serverAuth\n"
        "subjectAltName=DNS:localhost,IP:127.0.0.1\n")
    openssl("x509", "-req", "-in", "server.csr", "-CA", "issuer.pem", "-CAkey", "issuer.key",
            "-CAcreateserial", "-days", "1", "-out", "server.pem", "-extfile", "extensions.cnf")
    context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    context.load_cert_chain(directory / "server.pem", directory / "server.key")
    return context


class Feed(BaseHTTPRequestHandler):
    def __init__(self, *args, root, release, signature, versions, key, **kwargs):
        self.root, self.release, self.signature = root, release, signature
        self.versions, self.key = versions, key
        super().__init__(*args, **kwargs)

    def do_GET(self):
        mode = (self.root / "mode").read_text().strip()
        relative = "/" + quote(self.release.name, safe="")
        if self.path == "/other.json":
            (self.root / "other-requested").touch()
            self.send_response(204)
            self.end_headers()
        elif self.path == "/latest.json":
            if mode == "slow":
                (self.root / "slow-started").touch()
                deadline = time.monotonic() + 20
                while not (self.root / "slow-release").exists():
                    if time.monotonic() >= deadline:
                        self.send_error(504, "Acceptance driver did not release the check")
                        return
                    time.sleep(0.05)
            location = "/damaged.AppImage" if mode == "bad" else relative
            payload = json.dumps({
                "version": self.versions[0] if mode == "same" else self.versions[1],
                "notes": "Installed AppImage verification",
                "platforms": {self.key: {"url": f"https://localhost:{self.server.server_port}{location}",
                                          "signature": self.signature}},
            }).encode()
            self.send_bytes(payload, "application/json")
        elif self.path == "/damaged.AppImage":
            self.send_bytes(b"damaged download", "application/octet-stream")
        elif self.path == relative:
            with self.release.open("rb") as file:
                self.send_response(200)
                self.send_header("Content-Type", "application/octet-stream")
                self.send_header("Content-Length", str(os.fstat(file.fileno()).st_size))
                self.end_headers()
                shutil.copyfileobj(file, self.wfile)
        else:
            self.send_error(404)

    def send_bytes(self, body, content_type):
        self.send_response(200)
        self.send_header("Content-Type", content_type)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, fmt, *args):
        print(fmt % args, flush=True)


def run(args, root):
    release = args.release.resolve(strict=True)
    signature = Path(str(release) + ".sig").read_text().strip()
    if args.from_version == args.version or not signature:
        raise ValueError("Supply a signed release and a distinct installed version")
    evidence = args.evidence.resolve()
    evidence.mkdir(exist_ok=True, parents=True)
    executable = root / "noexp.AppImage"
    shutil.copy2(args.starter.resolve(strict=True), executable)
    executable.chmod(0o700)
    (root / "mode").write_text("same")
    (root / "expected.sha256").write_text(digest(release))
    (root / "runtime").mkdir(mode=0o700)
    arch = {"arm64": "aarch64", "aarch64": "aarch64", "x86_64": "x86_64"}[platform.machine()]
    handler = partial(Feed, root=root, release=release, signature=signature,
                      versions=(args.from_version, args.version), key=f"linux-{arch}-appimage")
    with ThreadingHTTPServer(("127.0.0.1", 0), handler) as server:
        server.socket = tls_context(root).wrap_socket(server.socket, server_side=True)
        thread = threading.Thread(target=server.serve_forever, daemon=True)
        thread.start()
        env = dict(os.environ, NOEXP_TEST_MODE="1", NOEXP_SECRET_BACKEND="file",
                   NOEXP_DATA_DIR=str(root / "data"), NOEXP_TEST_DATA_DIR=str(root / "data"),
                   NOEXP_UPDATER_QA_DIR=str(root), NOEXP_UPDATER_QA_FROM_VERSION=args.from_version,
                   NOEXP_UPDATER_QA_VERSION=args.version,
                   NOEXP_UPDATER_QA_URL=f"https://localhost:{server.server_port}/latest.json",
                   SSL_CERT_FILE=str(root / "issuer.pem"), APPIMAGE_EXTRACT_AND_RUN="1",
                   XDG_CONFIG_HOME=str(root / "config"), XDG_CACHE_HOME=str(root / "cache"),
                   XDG_DATA_HOME=str(root / "share"), XDG_RUNTIME_DIR=str(root / "runtime"),
                   NO_PROXY="localhost,127.0.0.1,::1", no_proxy="localhost,127.0.0.1,::1",
                   GTK_MODULES="atk-bridge", NO_AT_BRIDGE="0", GTK_A11Y="always", GDK_BACKEND="x11",
                   LIBGL_ALWAYS_SOFTWARE="1", WEBKIT_DISABLE_DMABUF_RENDERER="1", LC_ALL="C.UTF-8")
        command = ["xvfb-run", "-a", "-s", "-screen 0 1440x900x24", "dbus-run-session", "--",
                   sys.executable, str(Path(__file__).with_name("installed.py"))]
        process = subprocess.Popen(command, env=env, start_new_session=True)
        try:
            status = process.wait(timeout=300)
            if status:
                raise subprocess.CalledProcessError(status, command)
        finally:
            if process.poll() is None:
                os.killpg(process.pid, signal.SIGTERM)
                process.wait(timeout=15)
            server.shutdown()
            thread.join()
            for path in root.glob("*.png"):
                shutil.copy2(path, evidence / path.name)
            for name in ("last-view.txt", "slow-result.txt"):
                if (root / name).is_file():
                    shutil.copy2(root / name, evidence / name)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--starter", type=Path, required=True, help="older AppImage with the verification public key")
    parser.add_argument("--from-version", required=True, help="actual version of the starter")
    parser.add_argument("--release", type=Path, required=True, help="new AppImage with its adjacent .sig")
    parser.add_argument("--version", required=True, help="version bound to the release signature")
    parser.add_argument("--evidence", type=Path, required=True, help="output directory for window captures")
    args = parser.parse_args()
    if sys.platform != "linux" or os.geteuid() == 0:
        parser.error("Run as a non-root user on Linux")
    with tempfile.TemporaryDirectory(prefix="noexp-installed-updater-") as temp:
        run(args, Path(temp))
