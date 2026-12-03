const status = document.querySelector("#status");
const result = document.querySelector("#result");
const rerun = document.querySelector("#rerun");
let worker;

function run() {
  worker?.terminate();
  status.dataset.state = "pending";
  status.textContent = "Starting browser worker…";
  result.textContent = "";
  rerun.disabled = true;

  function finish(state, message, detail) {
    clearTimeout(timer);
    worker?.terminate();
    worker = undefined;
    status.dataset.state = state;
    status.textContent = message;
    result.textContent = typeof detail === "string" ? detail : JSON.stringify(detail, null, 2);
    rerun.disabled = false;
  }

  const timer = setTimeout(() => finish("fail", "FAIL: worker timed out", ""), 30000);
  try {
    worker = new Worker(new URL("./worker.js", import.meta.url), { type: "module" });
    worker.onmessage = ({ data }) => {
      if (data.ok) finish("pass", "PASS: existing Rust engine executed in WebAssembly", data.result);
      else finish("fail", "FAIL: engine probe", data.error);
    };
    worker.onerror = (event) => finish("fail", "FAIL: worker error", event.message);
    worker.onmessageerror = () => finish("fail", "FAIL: worker message error", "");
  } catch (error) {
    finish("fail", "FAIL: worker startup", String(error));
  }
}

rerun.addEventListener("click", run);
run();
