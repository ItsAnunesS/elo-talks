#!/usr/bin/env bash
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
revision=756cd453d7afe69fd2a00a7592fd2d9869a6f756
export GOTOOLCHAIN=go1.27.4
source_dir=$(mktemp -d)
trap 'rm -rf "$source_dir"' EXIT
git -C "$source_dir" init -q
git -C "$source_dir" fetch --depth=1 https://github.com/rfjakob/gocryptfs.git "$revision"
git -C "$source_dir" checkout --detach FETCH_HEAD
mkdir -p "$root/src-tauri/helpers"
# Keep the pinned helper on the reviewed Go security dependency versions.
(cd "$source_dir" && go get github.com/hanwen/go-fuse/v2@v2.12.1 github.com/spf13/pflag@v1.1.0 golang.org/x/crypto@v0.60.0 golang.org/x/sys@v0.50.0 golang.org/x/term@v0.48.0 golang.org/x/text@v0.44.0)
(cd "$source_dir" && CGO_ENABLED=0 go test -tags without_openssl ./internal/cryptocore ./internal/contentenc ./internal/nametransform)
(cd "$source_dir" && CGO_ENABLED=0 go build -trimpath -tags without_openssl -ldflags '-s -w' -o "$root/src-tauri/helpers/gocryptfs-x86_64-unknown-linux-gnu" .)
cp "$root/src-tauri/helpers/gocryptfs-x86_64-unknown-linux-gnu" "$root/src-tauri/helpers/gocryptfs"
cp "$source_dir/LICENSE" "$root/src-tauri/helpers/gocryptfs-LICENSE"
(cd "$source_dir" && go list -m -json all) > "$root/src-tauri/helpers/gocryptfs-modules.json"

(cd "$source_dir" && CGO_ENABLED=0 go run golang.org/x/vuln/cmd/govulncheck@v1.10.0 -tags without_openssl .)
