import init, { WebSession } from "./pkg/mtg_web_probe.js";

let session = null;
let initialized = false;
async function initialize() {
  const response = await fetch(new URL("./pkg/mtg_web_probe_bg.wasm", import.meta.url));
  if (!response.ok) throw new Error("WASM fetch failed: HTTP " + response.status);
  const mime = response.headers.get("content-type")?.split(";")[0].trim().toLowerCase();
  if (mime !== "application/wasm") throw new Error("Unexpected WASM MIME type: " + mime);
  await init({ module_or_path: response });
  initialized = true;
}
const ready = initialize();
let queue = Promise.resolve();
self.onmessage = ({ data }) => {
  queue = queue.then(async () => {
    try {
      await ready;
      let view = null;
      if (data.type === "init") {
        if (!initialized) throw new Error("Engine unavailable");
      } else if (data.type === "new") {
        const next = new WebSession(data.deck);
        session?.free();
        session = next;
        view = JSON.parse(session.view());
      } else {
        if (!session) throw new Error("Start a game first");
        if (data.type === "apply") view = JSON.parse(session.apply(data.revision, data.action));
        else if (data.type === "undo") view = JSON.parse(session.undo(data.revision));
        else throw new Error("Unknown operation");
      }
      self.postMessage({ id: data.id, ok: true, view });
    } catch (error) {
      self.postMessage({ id: data.id, ok: false, error: String(error) });
    }
  });
};
