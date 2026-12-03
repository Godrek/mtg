#!/usr/bin/env bash
set -euo pipefail
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
dist="$root/web/dist"
mkdir -p "$dist"
wasm-pack build "$root/web/engine" --release --target web --out-dir "$dist/pkg"
cp "$root/web/probe/index.html" "$dist/probe.html"
cp "$root/web/probe/"*.js "$dist/"
cp "$root/web/play/"* "$dist/"

# Optional pre-fetched image cache. The core build is network-independent.
mkdir -p "$dist/art"
printf '{}\n' > "$dist/art/manifest.json"
if [[ -f "$root/web/.art-cache/manifest.json" ]]; then
  cp "$root/web/.art-cache/manifest.json" "$dist/art/manifest.json"
  shopt -s nullglob
  scans=("$root/web/.art-cache/"*.jpg)
  if (( ${#scans[@]} )); then cp "${scans[@]}" "$dist/art/"; fi
fi
