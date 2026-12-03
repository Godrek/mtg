import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { chromium, devices } from "playwright";
const browser=await chromium.launch({headless:true});
try{
  const context=await browser.newContext({...devices["iPhone 13"],browserName:"chromium",acceptDownloads:true});
  const page=await context.newPage();
  const errors=[];page.on("pageerror",e=>errors.push(String(e)));
  page.on("dialog",d=>d.accept());
  const url=process.env.PLAY_URL??"http://127.0.0.1:8765/";
  // Exercise art rendering independently of external Scryfall availability.
  const file="aaaaaaaaaaaaaaaaaaaaaaaa.jpg";
  await page.route("**/art/manifest.json",route=>route.fulfill({json:{"thrun, the last troll":file,"forest":file}}));
  const pixel=Buffer.from("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+/lJcAAAAASUVORK5CYII=","base64");
  await page.route("**/art/"+file,route=>route.fulfill({contentType:"image/png",body:pixel}));
  const ready=()=>page.waitForFunction(()=>document.querySelector("#status").dataset.state==="ready"&&!document.querySelector("#new-game").disabled);
  const menu=()=>page.locator("#show-menu").click();
  const closeMenu=()=>page.locator('[data-close="menu-dialog"]').click();
  await page.goto(url);await ready();await menu();
  await page.locator("#deck").selectOption("thrun");
  await page.locator("#new-game").click();await ready();
  await page.locator("#command .card-art").waitFor();
  assert.ok(await page.locator("#command .card-art").count());
  await menu();await page.locator("#art-toggle").uncheck();
  assert.equal(await page.locator(".card-art").count(),0);
  await page.locator("#art-toggle").check();await closeMenu();
  await page.locator("#command .card-art").waitFor();
  assert.equal(await page.locator("#hand.cards").evaluate(el=>el.scrollWidth>el.clientWidth),true);
  assert.equal(await page.locator(".toolbar").evaluate(el=>el.getBoundingClientRect().bottom<=innerHeight+1),true);
  assert.equal(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth),true);
  const position=()=>page.evaluate(()=>({
    hand:[...document.querySelectorAll("#hand .card")].map(c=>c.dataset.objectId),
    command:[...document.querySelectorAll("#command .card")].map(c=>c.dataset.objectId),
    phase:document.querySelector("#game").dataset.phase,
    library:document.querySelector("#library").textContent
  }));
  const before=await position();
  const download=page.waitForEvent("download");
  await menu();await page.locator("#export-game").click();
  const artifact=await download;
  const raw=await readFile(await artifact.path());
  assert.equal(JSON.parse(raw.toString()).version,1);
  // Clear all local state to model transfer onto a different device.
  await page.evaluate(()=>localStorage.clear());await page.reload();await ready();await menu();
  await page.locator("#save-file").setInputFiles({name:"game.json",mimeType:"application/json",buffer:raw});
  await ready();
  await page.locator("#game").waitFor({state:"visible"});
  assert.deepEqual(await position(),before);
  assert.equal(await page.locator("#undo").isEnabled(),false);
  // Unavailable image must leave its card visible with rules text.
  await page.unroute("**/art/"+file);
  await page.route("**/art/"+file,route=>route.abort());
  await page.reload();await ready();await menu();
  await page.locator("#save-file").setInputFiles({name:"game.json",mimeType:"application/json",buffer:raw});
  await page.locator("#game").waitFor({state:"visible"});
  await page.waitForFunction(()=>!document.querySelector("#command .card-art"));
  assert.ok(await page.locator("#command .card-name").innerText());
  assert.deepEqual(errors,[]);
  console.log("M3 passed: art rendering and fallback, mobile controls, horizontal hand, portable save transfer.");
}finally{await browser.close();}
