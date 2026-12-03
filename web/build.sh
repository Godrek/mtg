#!/usr/bin/env bash
set -euo pipefail
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
dist="$root/web/dist"
mkdir -p "$dist"
wasm-pack build "$root/web/engine" --release --target web --out-dir "$dist/pkg"
cp "$root/web/probe/"*.html "$root/web/probe/"*.js "$dist/"
