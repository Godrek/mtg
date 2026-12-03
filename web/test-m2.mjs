import assert from "node:assert/strict";
import { chromium, devices } from "playwright";

const browser=await chromium.launch({headless:true});
try {
  const page=await browser.newPage({...devices["iPhone 13"],browserName:"chromium"});
  const errors=[];
  page.on("pageerror",e=>errors.push(String(e)));
  page.on("dialog",d=>d.accept());
  const url=process.env.PLAY_URL ?? "http://127.0.0.1:8765/";
  const ready=()=>page.waitForFunction(()=>document.querySelector("#status").dataset.state==="ready"&&!document.querySelector("#new-game").disabled);
  const game=page.locator("#game");
  const deck="Commander\n1 Thrun, the Last Troll\nMainboard\n99 Forest";
  const menu=()=>page.locator("#show-menu").click();
  async function clickAction(locator){
    const revision=Number(await game.getAttribute("data-revision"));
    if(await locator.evaluate(el=>!!el.closest("#actions-dialog")) && !await page.locator("#actions-dialog").isVisible())await page.locator("#show-actions").click();
    await locator.click();
    await page.waitForFunction(r=>Number(document.querySelector("#game").dataset.revision)===r+1&&document.querySelector("#status").dataset.state==="ready",revision);
  }
  async function position(){
    return page.evaluate(()=>({
      turn:document.querySelector("#turn").textContent,
      phase:document.querySelector("#game").dataset.phase,
      life:document.querySelector("#life").textContent,
      library:document.querySelector("#library").textContent,
      mana:document.querySelector("#mana").textContent,
      landPlays:document.querySelector("#land-plays").textContent,
      hand:[...document.querySelectorAll("#hand .card")].map(c=>c.dataset.objectId),
      board:[...document.querySelectorAll("#battlefield .card")].map(c=>c.dataset.objectId),
      command:[...document.querySelectorAll("#command .card")].map(c=>c.dataset.objectId),
      log:document.querySelector("#log").textContent,
    }));
  }
  await page.goto(url);await ready();await menu();
  await page.locator("#import-panel summary").click();
  await page.locator("#deck-text").fill("Commander\n1 Fake commander\nMainboard\n99 Fake land");
  await page.locator("#inspect-deck").click();await ready();
  const invalid=await page.locator("#coverage").innerText();
  assert.match(invalid,/Fake commander/);assert.match(invalid,/Fake land/);
  assert.match(invalid,/100 missing/);
  assert.equal(await page.locator("#start-custom").isEnabled(),false);
  // Load actual deck text through the file control, then verify coverage.
  await page.locator("#deck-file").setInputFiles({name:"Forest deck.txt",mimeType:"text/plain",buffer:Buffer.from(deck)});
  await page.waitForFunction(t=>document.querySelector("#deck-text").value===t,deck);
  await page.locator("#inspect-deck").click();await ready();
  assert.match(await page.locator("#coverage").innerText(),/0 missing/);
  assert.equal(await page.locator("#start-custom").isEnabled(),true);
  // Editing after coverage invalidates it.
  await page.locator("#deck-name").fill("Custom Thrun");
  assert.equal(await page.locator("#start-custom").isEnabled(),false);
  await page.locator("#inspect-deck").click();await ready();
  await page.locator("#start-custom").click();await ready();
  assert.equal(await game.getAttribute("data-phase"),"Mulligan");
  assert.equal(await page.locator("#hand .card").count(),7);
  assert.equal(await page.locator("#command .card").count(),1);
  await clickAction(page.locator("#actions .action.keep").first());
  for(let i=0;i<24 && !await page.locator("#actions .action.land").count();i++){
    await clickAction(page.locator("#pass"));
  }
  await clickAction(page.locator("#actions .action.land").first());
  assert.equal(await page.locator("#battlefield .card").count(),1);
  const before=await position();
  await menu();await page.locator("#save-game").click();await ready();
  assert.match(await page.locator("#save-status").innerText(),/Saved in this browser/);
  assert.equal(await page.evaluate(()=>typeof localStorage.getItem("mtg-goldfish-save-v1")),"string");
  await page.reload();await ready();await menu();
  assert.equal(await page.locator("#deck-text").inputValue(),deck);
  await page.locator("#load-game").click();await ready();
  assert.deepEqual(await position(),before);
  assert.equal(await page.locator("#undo").isEnabled(),false);
  // Continue from the restored position, then reject a malformed save without
  // replacing the live game or disabling its valid actions.
  if(await page.locator("#pass").isEnabled())await clickAction(page.locator("#pass"));
  else await clickAction(page.locator("#end-turn"));
  const continued=await position();
  await page.evaluate(()=>localStorage.setItem("mtg-goldfish-save-v1","not JSON"));
  await menu();await page.locator("#load-game").click();
  await page.waitForFunction(()=>document.querySelector("#status").dataset.state==="fail");
  assert.match(await page.locator("#save-status").innerText(),/Invalid save/);
  assert.deepEqual(await position(),continued);
  await page.locator("#delete-save").click();
  assert.equal(await page.evaluate(()=>localStorage.getItem("mtg-goldfish-save-v1")),null);
  assert.equal(await page.locator("#load-game").isEnabled(),false);
  assert.deepEqual(errors,[]);
  assert.equal(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth),true);
  console.log("M2 passed: coverage, file import, real custom deck gameplay, local save and reload, continued play, invalid-save recovery and deletion.");
} finally { await browser.close(); }
