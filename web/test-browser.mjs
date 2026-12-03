import assert from "node:assert/strict";
import { chromium } from "playwright";

const browser = await chromium.launch({ headless: true });
try {
  const page = await browser.newPage();
  const errors = [];
  page.on("pageerror", error => errors.push(String(error)));
  await page.goto(process.env.PROBE_URL ?? "http://127.0.0.1:8765/probe.html");
  async function check() {
    await page.waitForFunction(() => document.querySelector("#status").dataset.state !== "pending", { timeout: 40000 });
    const status = await page.locator("#status").getAttribute("data-state");
    const output = await page.locator("#result").textContent();
    assert.equal(status, "pass", output);
    const result = JSON.parse(output);
    assert.equal(result.opening_hand, 7);
    assert.equal(result.commander_count, 1);
    assert.equal(result.kept_hand, true);
    assert.equal(result.land_moved_to_battlefield, true);
    assert.equal(result.remaining_land_plays, 0);
  }
  await check();
  await page.getByRole("button", { name: "Run again" }).click();
  await check();
  assert.deepEqual(errors, []);
  console.log("Browser WASM smoke test passed twice.");
} finally {
  await browser.close();
}
