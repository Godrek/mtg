# MTG Commander Goldfish — browser port

M1 is the preset-deck goldfish player. The Rust rules engine remains authoritative:
the shared session module drives both the existing TUI and the WebAssembly
wrapper. Browser JavaScript renders cards, zones and engine-provided actions.
The worker owns game state; commands include a revision to reject stale actions.

## Build

Install Rust, Node.js, Python 3 and wasm-pack, then from the repository root:

```sh
rustup target add wasm32-unknown-unknown
cargo test --locked
cargo build --locked --features tui --bin tui --bin tui_snapshot
cargo test --manifest-path web/engine/Cargo.toml
bash web/build.sh
python3 -m http.server 8765 --bind 127.0.0.1 --directory web/dist
```

Open http://127.0.0.1:8765/ for the player; /probe.html is the retained M0
diagnostic. To run browser tests from another shell:

```sh
cd web
npm install --no-save --no-package-lock playwright
npx playwright install chromium
node test-browser.mjs
node test-play.mjs
```

## Playing

Select a preset and New game. Keep or mulligan. Tap a card for its rules text
and relevant legal choices; use All to access global actions, targets, combat
sets, and ordering choices. Use Pass priority, End turn (when legal), and Undo.
The opponent uses the same passive strategy as the terminal player.
All targets and combinations are selected from the engine's legal actions.
The existing 20-turn/10,000-action session limits remain. Undo restores the
prior game state and action count, not the global random generator's future
sequence. Card visuals are rendered from bundled card definitions; no external
image requests, deck importing, save storage, or solvers in M1.

## Deployment gate

Use the successful `mtg-web-m1` CI artifact (the contents of `web/dist/`) to
update the existing private Site, keeping its audience owner-only and URL
unchanged. Do not substitute the M0 diagnostic for the playable entry point.
Verify actual play in ChatGPT on iPhone, then separately retest external Safari
(the previous HTTP 500 is not established as an application failure).
The local browser test is not a private hosting or physical iPhone test.
