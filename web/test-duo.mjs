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
    // Simulate a retained iOS top inset while browser chrome expands/collapses.
    // Chromium does not provide actual Safari safe-area environment values.
    await page.evaluate(()=>document.documentElement.style.setProperty("--app-safe-top","40px"));
    const topMetrics=()=>page.evaluate(()=>({
      padding:parseFloat(getComputedStyle(document.body).paddingTop),
      headerTop:document.querySelector(".topbar").getBoundingClientRect().top,
      handHeight:document.querySelector("#hand .card").getBoundingClientRect().height,
      footerBottom:document.querySelector(".toolbar").getBoundingClientRect().bottom,
      height:innerHeight,
      noScroll:document.documentElement.scrollHeight<=innerHeight
    }));
    const wide=viewport.width>=700&&viewport.width>viewport.height;
    const initial=await topMetrics();
    assert.equal(initial.padding,wide?0:40);
    assert.ok(Math.abs(initial.headerTop-(wide?0:40))<=1,JSON.stringify(initial));
    if(wide){
      await page.setViewportSize({width:viewport.width,height:viewport.height-100});
      const collapsed=await topMetrics();
      assert.equal(collapsed.padding,0);
      assert.ok(collapsed.headerTop<=1&&collapsed.footerBottom<=collapsed.height+1&&collapsed.noScroll,JSON.stringify(collapsed));
      await page.setViewportSize(viewport);
      const expanded=await topMetrics();
      assert.equal(expanded.padding,0);
      assert.ok(expanded.headerTop<=1&&expanded.footerBottom<=expanded.height+1&&expanded.noScroll,JSON.stringify(expanded));
      assert.ok(expanded.handHeight>collapsed.handHeight+10,"Recovered height must increase usable card space");
    }
    await page.evaluate(()=>document.documentElement.style.removeProperty("--app-safe-top"));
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
