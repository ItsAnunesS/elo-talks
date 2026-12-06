#!/usr/bin/env python3
"""Validate producer hashes before signing the complete multi-platform manifest."""
import hashlib
import pathlib


def combine(directory):
    directory = pathlib.Path(directory)
    manifest = directory / "SHA256SUMS"
    if not manifest.is_file():
        raise ValueError("Linux producer checksums are required")
    original = manifest.read_text()
    for line in original.splitlines():
        digest, name = line.split("  ", 1)
        path = directory / name
        if path.name != name or path.is_symlink() or not path.is_file():
            raise ValueError("Invalid producer artifact")
        with path.open("rb") as source:
            if hashlib.file_digest(source, "sha256").hexdigest() != digest:
                raise ValueError("Producer artifact checksum changed")
    windows = list(directory.glob("Elo.Talks_*_x64.msi"))
    setups = list(directory.glob("Elo.Talks_*_x64-setup.exe"))
    if len(windows) != 1 or len(setups) != 1:
        raise ValueError("Both Windows installers must be present before publication")
    lines = []
    for path in sorted(directory.iterdir()):
        if path.name in ("SHA256SUMS", "SHA256SUMS.sigstore.json"):
            continue
        if not path.is_file() or path.is_symlink():
            raise ValueError("Only regular release artifacts are allowed")
        with path.open("rb") as source:
            digest = hashlib.file_digest(source, "sha256").hexdigest()
        lines.append(f"{digest}  {path.name}\n")
    manifest.write_text("".join(lines))


if __name__ == "__main__":
    combine("dist")
