import assert from "node:assert/strict";
import { chromium, devices } from "playwright";

const browser = await chromium.launch({headless:true});
try {
  const page=await browser.newPage({...devices["iPhone 13"], browserName:"chromium"});
  const errors=[];
  page.on("pageerror",e=>errors.push(String(e)));
  page.on("dialog",d=>d.accept());
  await page.goto(process.env.PLAY_URL ?? "http://127.0.0.1:8765/");
  await page.waitForFunction(()=>document.querySelector("#status").dataset.state==="ready");
  const game=page.locator("#game");
  const waitReady=()=>page.waitForFunction(()=>document.querySelector("#status").dataset.state==="ready"&&!document.querySelector("#new-game").disabled);
  async function start(deck){
    await page.locator("#deck").selectOption(deck);
    await page.locator("#new-game").click();
    await waitReady();
    assert.equal(await game.getAttribute("data-phase"),"Mulligan");
    assert.equal(await page.locator("#hand .card").count(),7);
    assert.equal(await page.locator("#command .card").count(),1);
  }
  async function clickAction(loc){
    const before=Number(await game.getAttribute("data-revision"));
    await loc.click();
    await page.waitForFunction(n=>Number(document.querySelector("#game").dataset.revision)===n+1&&document.querySelector("#status").dataset.state==="ready",before);
  }
  for(const deck of ["ashcoat","brimaz","flubs","thrun","kinnan"])await start(deck);
  // Mulligan and undo return the exact previous opening hand.
  const opening=await page.locator("#hand .card").evaluateAll(cs=>cs.map(c=>c.dataset.objectId));
  await clickAction(page.locator(".action.mulligan").first());
  await clickAction(page.locator("#undo"));
  assert.deepEqual(await page.locator("#hand .card").evaluateAll(cs=>cs.map(c=>c.dataset.objectId)),opening);
  // Find a real playable land in a normal game, rather than inject fixture state.
  let land=null;
  for(let attempt=0;attempt<6&&!land;attempt++){
    if(attempt)await start("kinnan");
    await clickAction(page.locator(".action.keep").first());
    for(let step=0;step<24;step++){
      const a=page.locator(".action.land").first();
      if(await a.count()){land=a;break;}
      const pass=page.locator("#pass");
      if(!await pass.isEnabled())break;
      await clickAction(pass);
    }
  }
  assert.ok(land,"No playable land found in six opening games");
  const before=await page.locator("#hand .card").count();
  await clickAction(land);
  assert.equal(await page.locator("#hand .card").count(),before-1);
  assert.equal(await page.locator("#battlefield .card").count(),1);
  const permanent=page.locator("#battlefield .card").first();
  await permanent.click();
  assert.equal(await permanent.getAttribute("aria-pressed"),"true");
  assert.ok((await page.locator("#card-detail").innerText()).length>0);
  // The All filter must expose global actions even with a card selected.
  await page.locator("#all-actions").click();
  assert.equal(await page.locator("#all-actions").getAttribute("aria-pressed"),"true");
  await clickAction(page.locator("#undo"));
  assert.equal(await page.locator("#hand .card").count(),before);
  assert.equal(await page.locator("#battlefield .card").count(),0);
  // Reapply the real land action and continue the game via engine priority.
  await page.locator("#all-actions").click();
  await clickAction(page.locator(".action.land").first());
  const end=page.locator("#end-turn");
  if(await end.isEnabled())await clickAction(end);
  else if(await page.locator("#pass").isEnabled())await clickAction(page.locator("#pass"));
  assert.ok((await page.locator("#log li").count())>=2);
  assert.deepEqual(errors,[]);
  assert.equal(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth),true,"mobile layout overflows horizontally");
  console.log("Playable browser test passed: 5 presets, mulligan, undo, keep, priority, land, inspection, action filter and continued play.");
} finally { await browser.close(); }
