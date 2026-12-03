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
      let view = null, report = null, save = null;
      if (data.type === "init") {
        if (!initialized) throw new Error("Engine unavailable");
      } else if (data.type === "inspect") {
        report = JSON.parse(WebSession.inspectDeck(data.name, data.contents));
      } else if (data.type === "custom" || data.type === "load") {
        const next = data.type === "custom" ? WebSession.fromDeck(data.name,data.contents) : WebSession.fromSave(data.save);
        try { view=JSON.parse(next.view()); } catch (error) { next.free(); throw error; }
        session?.free();
        session=next;
      } else if (data.type === "new") {
        const next = new WebSession(data.deck);
        session?.free();
        session = next;
        view = JSON.parse(session.view());
      } else {
        if (!session) throw new Error("Start a game first");
        if (data.type === "apply") view = JSON.parse(session.apply(data.revision, data.action));
        else if (data.type === "undo") view = JSON.parse(session.undo(data.revision));
        else if (data.type === "save" || data.type === "export") save = session.exportSave();
        else throw new Error("Unknown operation");
      }
      self.postMessage({ id: data.id, type: data.type, ok: true, view, report, save });
    } catch (error) {
      self.postMessage({ id: data.id, type:data.type, ok: false, fatal: !initialized || error instanceof WebAssembly.RuntimeError, error: String(error) });
    }
  });
};
