#!/usr/bin/env bash
set -euo pipefail
cache="${XDG_CACHE_HOME:-$HOME/.cache}/tauri"
# Tauri patches its linuxdeploy copy in place. Cache pristine downloads in a
# separate directory and verify every restored file before staging a fresh copy.
pristine="${XDG_CACHE_HOME:-$HOME/.cache}/elo-talks/bundler"
mkdir -p "$cache" "$pristine"
fetch() {
  local name="$1" checksum="$2" url="$3"
  if ! printf '%s  %s\n' "$checksum" "$pristine/$name" | sha256sum --check --status 2>/dev/null; then
    local download
    download=$(mktemp "$pristine/.download.XXXXXX")
    if ! curl --fail --location --proto '=https' --tlsv1.2 "$url" -o "$download"; then
      rm -f "$download"
      return 1
    fi
    if ! printf '%s  %s\n' "$checksum" "$download" | sha256sum --check --strict; then
      rm -f "$download"
      return 1
    fi
    mv "$download" "$pristine/$name"
  fi
  cp "$pristine/$name" "$cache/$name"
  chmod +x "$cache/$name"
}

fetch AppRun-x86_64 f30140a43a0a59e46db21bdefdf749b9e9f2c6946e92afabbacf98b8ae73fb4f https://github.com/tauri-apps/binary-releases/releases/download/apprun-old/AppRun-x86_64
fetch linuxdeploy-07333c6-x86_64.AppImage 36a2d7e274d12e1050d0e9ecfe11d339ed54720b2bec464c286d53f8b07f5c62 https://github.com/tauri-apps/binary-releases/releases/download/linuxdeploy-07333c6/linuxdeploy-x86_64.AppImage
# Upstream continuous source 536b068787179ea901964bd7dabc7bf61e4941c3.
# The release asset SHA-256 was verified against GitHub metadata on 2026-12-06.
fetch linuxdeploy-plugin-appimage.AppImage 31e9f25d8f6169cd27cf443facf36232f95a47dd890b007adcda375cacc1b098 https://github.com/linuxdeploy/linuxdeploy-plugin-appimage/releases/download/continuous/linuxdeploy-plugin-appimage-x86_64.AppImage
