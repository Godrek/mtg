import init, { smoke_test } from "./pkg/mtg_web_probe.js";

try {
  const response = await fetch(new URL("./pkg/mtg_web_probe_bg.wasm", import.meta.url));
  if (!response.ok) throw new Error(`WASM fetch failed: HTTP ${response.status}`);
  const mime = response.headers.get("content-type")?.split(";")[0].trim().toLowerCase();
  if (mime !== "application/wasm") throw new Error(`Unexpected WASM MIME type: ${mime}`);
  await init({ module_or_path: response });
  const result = JSON.parse(smoke_test());
  if (result.opening_hand !== 7 || result.commander_count !== 1 ||
      !result.kept_hand || !result.land_moved_to_battlefield ||
      result.remaining_land_plays !== 0) {
    throw new Error("Engine smoke-test invariants failed");
  }
  self.postMessage({ ok: true, result });
} catch (error) {
  self.postMessage({ ok: false, error: String(error) });
}
