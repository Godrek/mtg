# M0 — Browser compatibility probe

This is deliberately not a playable UI. It verifies that the existing Rust
library can be used unchanged from a browser, including random shuffling, legal
action enumeration, applying keep-hand actions in a real Kinnan Commander game,
and playing a Forest in a separate deterministic rules fixture.

## Build and test

Install Rust, Node.js, Python 3 and wasm-pack, then run from the repository root:

```sh
rustup target add wasm32-unknown-unknown
cargo test --locked
cargo test --manifest-path web/engine/Cargo.toml
bash web/build.sh
python3 -m http.server 8765 --bind 127.0.0.1 --directory web/dist
```

Open http://127.0.0.1:8765/ in a browser. The probe must show PASS.
For automated Chromium testing, in a separate shell:

```sh
cd web
npm install --no-save --no-package-lock playwright
npx playwright install chromium
node test-browser.mjs
```

The standalone wrapper leaves the root Cargo manifest and lockfile unchanged.
Its own temporary lockfile is generated during the probe; pin and commit the
resolved web lockfile before M1. Rayon and native-only modules are not called.
No game saves, card API requests or personal data are involved.

## Private ChatGPT Sites deployment gate

Publish only the built contents of `web/dist/` into a new **private** site,
not a public site or GitHub Pages. Verify owner-only access, load the probe
from its actual hosted URL in a signed-in browser, and verify that it passes
twice (including on iPhone). Confirm the WASM binary is served with
`application/wasm`, the module worker starts, and the hosting CSP permits WASM.

The CI artifact is a build of public repository code, not a deployed site.
A green CI run is not proof of hosting compatibility. Do not proceed to M1
until actual private deployment and the hosted smoke test are confirmed.
