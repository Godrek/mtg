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
  const menu=()=>page.locator("#show-menu").click();
  const actions=()=>page.locator("#show-actions").click();
  async function start(deck){
    await menu();
    await page.locator("#deck").selectOption(deck);
    await page.locator("#new-game").click();
    await waitReady();
    assert.equal(await game.getAttribute("data-phase"),"Mulligan");
    assert.equal(await page.locator("#hand .card").count(),7);
    assert.equal(await page.locator("#command .card").count(),1);
  }
  async function clickAction(loc){
    const before=Number(await game.getAttribute("data-revision"));
    if(await loc.evaluate(el=>!!el.closest("#actions-dialog")) && !await page.locator("#actions-dialog").isVisible())await actions();
    await loc.click();
    await page.waitForFunction(n=>Number(document.querySelector("#game").dataset.revision)===n+1&&document.querySelector("#status").dataset.state==="ready",before);
  }
  for(const deck of ["ashcoat","brimaz","flubs","thrun","kinnan"])await start(deck);
  // Mulligan and undo return the exact previous opening hand.
  const opening=await page.locator("#hand .card").evaluateAll(cs=>cs.map(c=>c.dataset.objectId));
  await clickAction(page.locator("#actions .action.mulligan").first());
  await clickAction(page.locator("#undo"));
  assert.deepEqual(await page.locator("#hand .card").evaluateAll(cs=>cs.map(c=>c.dataset.objectId)),opening);
  // Find a real playable land in a normal game, rather than inject fixture state.
  let land=null;
  for(let attempt=0;attempt<6&&!land;attempt++){
    if(attempt)await start("kinnan");
    await clickAction(page.locator("#actions .action.keep").first());
    for(let step=0;step<24;step++){
      const a=page.locator("#actions .action.land").first();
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
  assert.equal(await page.locator("#card-dialog").isVisible(),true);
  assert.ok((await page.locator("#card-detail").innerText()).length>0);
  assert.equal(await page.locator("#actions-dialog").isVisible(),false);
  await page.locator('[data-close="card-dialog"]').click();
  await clickAction(page.locator("#undo"));
  assert.equal(await page.locator("#hand .card").count(),before);
  assert.equal(await page.locator("#battlefield .card").count(),0);
  // Reapply via the card-specific modal, not the global action list.
  const landLabel=await page.locator("#actions .action.land").first().innerText();
  const match=landLabel.match(/\[#(\d+)\]$/);
  assert.ok(match,"Land action must identify the card");
  await page.locator('#hand .card[data-object-id="'+match[1]+'"]').click();
  assert.equal(await page.locator("#card-dialog").isVisible(),true);
  assert.equal(await page.locator("#card-actions .action.land").count(),1);
  await clickAction(page.locator("#card-actions .action.land").first());
  assert.equal(await page.locator("#card-dialog").isVisible(),false);
  const end=page.locator("#end-turn");
  if(await end.isEnabled())await clickAction(end);
  else if(await page.locator("#pass").isEnabled())await clickAction(page.locator("#pass"));
  await page.locator("#open-log").click();
  assert.ok((await page.locator("#log li").count())>=2);
  await page.locator('[data-close="zone-dialog"]').click();
  assert.deepEqual(errors,[]);
  assert.equal(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth),true,"mobile layout overflows horizontally");
  console.log("Playable browser test passed: 5 presets, mulligan, undo, keep, priority, land, inspection, card-specific modal and continued play.");
} finally { await browser.close(); }
