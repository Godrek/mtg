import assert from "node:assert/strict";
import { chromium } from "playwright";

const browser = await chromium.launch({headless:true});
try {
  for(const viewport of [{width:951,height:669},{width:900,height:540},{width:390,height:664}]){
    const page=await browser.newPage({viewport,hasTouch:true});
    const errors=[];page.on("pageerror",e=>errors.push(String(e)));
    const ready=()=>page.waitForFunction(()=>document.querySelector("#status").dataset.state==="ready"&&!document.querySelector("#new-game").disabled);
    const visible=selector=>page.locator(selector).isVisible();
    const click=selector=>page.locator(selector).click();
    await page.goto(process.env.PLAY_URL??"http://127.0.0.1:8765/");await ready();
    assert.equal(await visible("#menu-dialog"),false);
    await click("#show-menu");
    assert.equal(await visible("#menu-dialog"),true);
    await page.locator("#deck").selectOption("thrun");
    await click("#new-game");await ready();
    assert.equal(await visible("#menu-dialog"),false);
    assert.equal(await visible("#actions-dialog"),false);
    assert.equal(await visible("#card-dialog"),false);
    assert.equal(await visible("#import-panel"),false);
    assert.equal(await visible("#save-game"),false);
    async function checkViewport(){
      const dimensions=await page.evaluate(()=>{
        const root=document.documentElement, rect=id=>document.querySelector(id).getBoundingClientRect();
        return {horizontal:root.scrollWidth<=innerWidth,vertical:root.scrollHeight<=innerHeight,
          top:rect("#scoreboard").top,handBottom:rect("#hand-zone").bottom,
          footerTop:rect(".toolbar").top,footerBottom:rect(".toolbar").bottom,
          handHeight:rect("#hand .card").height,handCardBottom:rect("#hand .card").bottom,
          handLaneBottom:rect("#hand").bottom, commandHeight:rect("#command .card").height};
      });
      assert.ok(dimensions.horizontal&&dimensions.vertical,JSON.stringify(dimensions));
      assert.ok(dimensions.top>=0&&dimensions.handBottom<=dimensions.footerTop+1&&dimensions.footerBottom<=viewport.height+1,JSON.stringify(dimensions));
      assert.ok(dimensions.handHeight>=44&&dimensions.commandHeight>=44&&dimensions.handCardBottom<=dimensions.handLaneBottom+1,JSON.stringify(dimensions));
    }
    await checkViewport();
    await click("#show-actions");assert.equal(await visible("#actions-dialog"),true);
    await click("#actions .action.keep");await ready();
    assert.equal(await visible("#actions-dialog"),false);
    for(let i=0;i<24&&!await page.locator("#actions .action.land").count();i++){
      await click("#pass");await ready();
    }
    const label=await page.locator("#actions .action.land").first().innerText();
    const id=label.match(/\[#(\d+)\]$/)?.[1];assert.ok(id);
    await click('#hand .card[data-object-id="'+id+'"]');
    assert.equal(await visible("#card-dialog"),true);
    assert.equal(await visible("#actions-dialog"),false);
    assert.equal(await page.locator("#card-actions .action.land").count(),1);
    await click("#card-actions .action.land");await ready();
    assert.equal(await visible("#card-dialog"),false);
    assert.equal(await page.locator("#battlefield .card").count(),1);
    await checkViewport();
    await click("#open-graveyard");assert.equal(await visible("#zone-dialog"),true);
    await click('[data-close="zone-dialog"]');
    await click("#show-menu");await click("#save-game");await ready();
    assert.match(await page.locator("#save-status").innerText(),/Saved in this browser/);
    await click('[data-close="menu-dialog"]');
    assert.equal(await visible("#menu-dialog"),false);
    assert.deepEqual(errors,[]);
    console.log("Unfolded/table modal checks passed",viewport);
    await page.close();
  }
}finally{await browser.close();}
