# MTG Commander Goldfish — browser port

M2 adds custom text deck imports, coverage reports and a persistent browser-local
save slot to the M1 preset-deck goldfish player. The same shared Rust session and
rules engine drive native and web gameplay. JavaScript renders views and sends
revision-checked actions to the Web Worker.

## Build and tests

From the repository root with Rust, Node, Python 3 and wasm-pack installed:

```sh
rustup target add wasm32-unknown-unknown
cargo test --locked
cargo build --locked --features tui --bin tui --bin tui_snapshot
cargo test --manifest-path web/engine/Cargo.toml
bash web/build.sh
python3 -m http.server 8765 --bind 127.0.0.1 --directory web/dist
```

Open http://127.0.0.1:8765/; the retained M0 diagnostic is /probe.html.
In a separate shell:

```sh
cd web
npm install --no-save --no-package-lock playwright
npx playwright install chromium
node test-browser.mjs
node test-play.mjs
node test-m2.mjs
```

## Custom decks

Paste or upload a quantity/name deck list with Commander, Mainboard and optional
Tutor Targets headings (the repository's ~~Commanders~~ etc. also work). For example:

```text
Commander
1 Thrun, the Last Troll
Mainboard
99 Forest
```

Check coverage before playing. The engine's existing Commander validator checks
card count, legendary commander, Partner where applicable, singleton and modeled
color identity. The report distinguishes missing bundled definitions, cards
classified as partial by the existing coverage heuristic, and modeled cards.
This heuristic is not a comprehensive rules or tournament-legality guarantee.
Missing definitions are blocked, not auto-generated; there are no Scryfall or
Moxfield HTTP requests in M2. Native-exported custom card-definition sidecars are
not yet supported. The last successfully started custom list is remembered on
this browser when storage is available. Presets are unchanged.

## Saves

Save game stores the current position in one browser-local slot; Resume saved
restores it without advancing or replaying actions. The Rust snapshot includes
library order, game objects, stack, actions taken, action log, and generated
token definitions. JSON stays opaque in JS to preserve 64-bit card IDs. The
versioned loader rejects malformed or incompatible snapshots. It is intended
only for locally generated data, not arbitrary untrusted save-file imports.

Undo history starts anew after loading; the engine's future random stream is
not serialized. Saves are limited to 2 MiB, and the browser may deny storage or
clear it. No account sync, backend, external card art or solver UI in M2.

## Deployment gate

Publish the successful `mtg-web-m2` artifact (contents of `web/dist/`) to the
existing private Site, preserving its URL and owner-only audience. Verify custom
deck import and save/resume on the actual iPhone inside ChatGPT; standalone
Safari's earlier HTTP 500 remains a separate hosting issue. The local Chromium
test does not establish hosted storage availability or physical iPhone behavior.
