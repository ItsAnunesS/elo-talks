#!/usr/bin/env python3
"""Prepare the pinned Windows x64 CEF SDK and sandbox bootstrap."""
import hashlib
import json
import pathlib
import shutil
import tarfile
import tempfile
import urllib.request

ROOT = pathlib.Path(__file__).resolve().parents[1]
NAME = "cef_binary_158.0.7+g8900448+chromium-158.0.8127.108_windows64_minimal.tar.bz2"
SIZE = 181219954
SHA256 = "023833365c59078555fc083642083dfdd047213bc91f2fbf54074089bfc3e9af"
METADATA = {
    "last_modified": "2026-12-03T06:04:54.922000Z",
    "name": NAME,
    "sha1": "2b5634cb982bdac9463a161e009240fcb2601726",
    "size": SIZE,
    "type": "minimal",
}


def valid(path):
    if not path.is_file() or path.stat().st_size != SIZE:
        return False
    with path.open("rb") as source:
        return hashlib.file_digest(source, "sha256").hexdigest() == SHA256


def prepare():
    cache = ROOT / "target/windows-downloads"
    cache.mkdir(parents=True, exist_ok=True)
    destination = ROOT / "target/cef-windows-runtime"
    marker = destination / "archive.json"
    if destination.exists():
        if not marker.is_file() or json.loads(marker.read_text()) != METADATA:
            raise RuntimeError(
                "Unrecognized Windows CEF cache; preserve it and retry with a clean target directory"
            )
        for name in [
            "libcef.dll",
            "libcef.lib",
            "bootstrap.exe",
            "chrome_elf.dll",
            "include/cef_sandbox_win.h",
        ]:
            if not (destination / name).is_file():
                raise RuntimeError("Incomplete Windows CEF cache")
        return destination
    archive = cache / NAME
    if not valid(archive):
        with tempfile.NamedTemporaryFile(dir=cache, delete=False) as output:
            pending = pathlib.Path(output.name)
            try:
                url = "https://cef-builds.spotifycdn.com/" + NAME.replace("+", "%2B")
                with urllib.request.urlopen(url, timeout=120) as source:
                    shutil.copyfileobj(source, output, 1024 * 1024)
                output.flush()
                output.close()
                if not valid(pending):
                    raise RuntimeError(
                        "Windows CEF failed its pinned size/SHA-256 check"
                    )
                pending.replace(archive)
            finally:
                pending.unlink(missing_ok=True)
    with tempfile.TemporaryDirectory(dir=cache) as temporary:
        with tarfile.open(archive) as source:
            source.extractall(temporary, filter="data")
        extracted = pathlib.Path(temporary) / NAME.removesuffix(".tar.bz2")
        for name in ["Release", "Resources"]:
            for entry in (extracted / name).iterdir():
                shutil.move(entry, extracted / entry.name)
            (extracted / name).rmdir()
        (extracted / "archive.json").write_text(json.dumps(METADATA) + "\n")
        extracted.replace(destination)
    return destination


if __name__ == "__main__":
    print(prepare())
