import { loadArt, cardArt } from "./art.js";
const $ = id => document.getElementById(id);
let worker = null, state = null, selected = null, pending = false;
let serial = 0, timer, ready = false;
const SAVE_KEY="mtg-goldfish-save-v1", DRAFT_KEY="mtg-goldfish-deck-v1";
let coverage=null, checkedDraft=null, storageAvailable=true;
let artEnabled=true;
function readLocal(key) {
  try { return localStorage.getItem(key); }
  catch(e) { storageAvailable=false; return null; }
}
function writeLocal(key,value) {
  try { localStorage.setItem(key,value); storageAvailable=true; return true; }
  catch(e) { $("save-status").textContent="Could not write local storage: "+String(e); return false; }
}
function removeLocal(key) {
  try { localStorage.removeItem(key); return true; }
  catch(e) { $("save-status").textContent="Could not delete save: "+String(e); return false; }
}
function draft() {return {name:$("deck-name").value.trim(),contents:$("deck-text").value};}
function draftKey() {return JSON.stringify(draft());}
function invalidateCoverage() {
  coverage=null;checkedDraft=null;
  $("coverage").replaceChildren(text("p","Deck changed. Check coverage before playing.","muted"));
  disableControls();
}
function renderCoverage(report) {
  coverage=report;checkedDraft=draftKey();
  const root=$("coverage");
  root.replaceChildren(text("p",report.mainboard+" mainboard + "+report.commanders+" commander · "+report.modeled+" modeled · "+report.partial+" partial · "+report.missing+" missing","coverage-summary"));
  root.append(text("p",report.playable?"Deck can be played. Coverage is a heuristic, not a full rules guarantee.":"Deck cannot be played yet.",report.playable?"coverage-ok":"coverage-error"));
  for(const [entries,cls] of [[report.errors,"coverage-error"],[report.warnings,"coverage-warning"]]){
    if(!entries.length)continue;
    const ul=text("ul","","coverage-list "+cls);
    for(const e of entries.slice(0,100))ul.append(text("li",e));
    if(entries.length>100)ul.append(text("li",(entries.length-100)+" more messages"));
    root.append(ul);
  }
  const details=document.createElement("details");
  details.append(text("summary","Card-by-card coverage ("+report.entries.length+" rows)"));
  const wrap=text("div","","coverage-table-wrap"), table=text("table","","coverage-table"), head=document.createElement("thead"), hr=document.createElement("tr");
  for(const h of ["Card","Qty","Section","Coverage"])hr.append(text("th",h));
  head.append(hr);table.append(head);
  const body=document.createElement("tbody");
  for(const row of report.entries.slice(0,300)){
    const tr=document.createElement("tr");
    for(const v of [row.name,row.quantity,row.section,row.coverage])tr.append(text("td",v));
    body.append(tr);
  }
  table.append(body);wrap.append(table);details.append(wrap);
  if(report.entries.length>300)details.append(text("p","Showing first 300 rows.","muted"));
  root.append(details);
}
function canReplace() {return !state || !ready || state.finished || !state.log.length || confirm("Discard the current game and continue?");}
function saveNotice(message){$("save-status").textContent=message;}

const zoneKeys = { opponent:"opponent_battlefield", battlefield:"battlefield", hand:"hand", command:"command", graveyard:"graveyard", exile:"exile" };
const dialogIds=["menu-dialog","actions-dialog","card-dialog","zone-dialog"];
function closeDialogs(){
  for(const id of dialogIds){if($(id).open)$(id).close();}
}
function openDialog(id){
  for(const other of dialogIds){if(other!==id&&$(other).open)$(other).close();}
  if(!$(id).open)$(id).showModal();
}
function openZone(zone){
  const names={stack:"Stack",graveyard:"Graveyard",exile:"Exile",log:"Action log"};
  if(!names[zone]||!state)return;
  $("zone-dialog-title").textContent=names[zone];
  for(const el of document.querySelectorAll("[data-zone-content]"))el.hidden=el.dataset.zoneContent!==zone;
  openDialog("zone-dialog");
}
const readable = s => s.replace(/([a-z])([A-Z])/g,"$1 $2");
const text = (tag,value,cls) => {
  const el = document.createElement(tag);
  el.textContent = value;
  if (cls) el.className=cls;
  return el;
};
function status(message,kind="ready"){ $("status").textContent=message; $("status").dataset.state=kind; }
function disableControls() {
  $("new-game").disabled = pending;
  $("deck").disabled = pending;
  $("inspect-deck").disabled=pending||!ready||!$("deck-text").value.trim();
  $("start-custom").disabled=pending||!ready||!coverage?.playable||checkedDraft!==draftKey();
  $("deck-name").disabled=pending;$("deck-text").disabled=pending;$("deck-file").disabled=pending;
  const hasSave=readLocal(SAVE_KEY)!==null;
  $("save-game").disabled=pending||!ready||!state||!storageAvailable;
  $("load-game").disabled=pending||!ready||!hasSave;
  $("delete-save").disabled=pending||!hasSave;
  $("export-game").disabled=pending||!ready||!state;
  $("import-game").disabled=pending||!ready;
  $("undo").disabled = pending || !state?.can_undo;
  $("pass").disabled = pending || !state?.actions.some(a=>a.kind==="pass");
  $("end-turn").disabled = pending || !state?.actions.some(a=>a.kind==="end_turn");
  $("show-actions").disabled=pending||!ready||!state;
  for(const el of document.querySelectorAll("#actions button,#card-actions button")) el.disabled=pending;
}
function fail(message) {
  clearTimeout(timer); pending=false; ready=false;
  worker?.terminate(); worker=null;
  status(message+" — start a new game to reconnect.","fail");
  if(state){ state.actions=[];state.can_undo=false;render(); }
  disableControls();
}
function connect() {
  worker?.terminate();
  const w = new Worker(new URL("./play-worker.js",import.meta.url),{type:"module"});
  worker=w;
  w.onmessage = ({data})=>{
    if(w!==worker || data.id!==serial) return;
    clearTimeout(timer); pending=false;
    if(!data.ok){
      if(data.fatal){fail(data.error);return;}
      status(data.error,"fail");
      if(["load","save","export"].includes(data.type))saveNotice(data.error);
      if(data.type==="inspect"||data.type==="custom")$("coverage").replaceChildren(text("p",data.error,"coverage-error"));
      disableControls();return;
    }
    ready=true;
    if(data.type==="inspect"){renderCoverage(data.report);status("Coverage checked.");disableControls();return;}
    if(data.type==="export"){
      const blob=new Blob([data.save],{type:"application/json"});
      const url=URL.createObjectURL(blob), link=document.createElement("a");
      link.href=url;link.download="mtg-goldfish-save.json";document.body.append(link);link.click();link.remove();
      setTimeout(()=>URL.revokeObjectURL(url),60000);
      saveNotice("Save file exported. Open it on another device.");status("Ready");disableControls();return;
    }
    if(data.type==="save"){
      if(writeLocal(SAVE_KEY,data.save))saveNotice("Saved in this browser. Loading restores this position.");
      status("Ready");disableControls();return;
    }
    if(data.type==="custom"){
      writeLocal(DRAFT_KEY,JSON.stringify(draft()));
      $("import-panel").open=false;
    }
    if(data.type==="load")saveNotice("Saved game restored. Undo history starts here.");
    if(data.view){
      if(["new","custom","load"].includes(data.type))closeDialogs();
      state=data.view;
      if(!allCards().some(c=>c.id===selected)){selected=null;}
      render();
      status(state.finished?state.outcome:"Ready");
    } else {status("Choose a preset, import a deck or resume a saved game.");}
    disableControls();
  };
  w.onerror = event=>{if(w===worker) fail(event.message || "Worker failed");};
  w.onmessageerror=()=>{if(w===worker) fail("Worker message could not be read");};
}
function send(type, data={}) {
  if(pending)return;
  if(!worker){try{connect();}catch(e){fail(String(e));return;}}
  pending=true;
  status(type==="init"?"Loading rules engine…":"Resolving…","pending");
  disableControls();
  const id=++serial;
  timer=setTimeout(()=>fail("Engine request timed out"),30000);
  try{worker.postMessage({id,type,...data});}catch(e){fail(String(e));}
}
function allCards(){return state?Object.values(zoneKeys).flatMap(key=>state[key]):[];}
function selectCard(id) {
  if(!state||!allCards().some(c=>c.id===id))return;
  selected=id;
  renderCardDetail();
  openDialog("card-dialog");
}
function cardButton(c,zone){
  const b=document.createElement("button");
  b.type="button";
  b.className="card"+(c.kind.includes("Land")?" land":c.kind.includes("Artifact")?" artifact":"")+(c.tapped?" tapped":"")+(state.actions.some(a=>a.objects.includes(c.id))?" legal":"");
  b.dataset.objectId=String(c.id);
  b.dataset.zone=zone;
  b.setAttribute("aria-haspopup","dialog");
  b.setAttribute("aria-label",c.name+" #"+c.id+(c.tapped?", tapped":""));
  b.append(text("span",c.name,"card-name"),text("span",c.kind+(c.token?" · Token":""),"card-kind"));
  const image=artEnabled?cardArt(c):null;
  if(image)b.append(image);
  if(c.oracle)b.append(text("span",c.oracle,"card-oracle"));
  const markers=[c.tapped?"Tapped":"",c.sick?"Sick":"",c.damage?c.damage+" damage":"",c.counters?(c.counters>0?"+":"")+c.counters+" counters":"",c.loyalty!==null?c.loyalty+" loyalty":"",c.attached_to!==null?"Attached #"+c.attached_to:""].filter(Boolean);
  if(markers.length)b.append(text("span",markers.join(" · "),"card-markers"));
  const footer=text("span","","card-footer");
  footer.append(text("span",c.cost||"—"),text("strong",c.stats||"#"+c.id));
  b.append(footer);
  b.onclick=()=>selectCard(c.id);
  return b;
}
function renderZone(id,key){
  const cs=state[key], el=$(id);
  $(id+"-count").textContent=String(cs.length);
  const left=el.scrollLeft;
  el.replaceChildren(...(cs.length?cs.map(c=>cardButton(c,id)):[text("p","Empty","empty")]));
  el.scrollLeft=left;
  $(id+"-zone")?.classList.toggle("empty-zone",!cs.length);
}
function renderList(id,items,empty){
  $(id).replaceChildren(...(items.length?items.map(s=>text("li",s)):[text("li",empty,"muted")]));
}
function apply(a){
  if(!a||pending||!ready)return;
  if(a.kind==="concede"&&!confirm("Concede this game?"))return;
  closeDialogs();
  selected=null;
  send("apply",{revision:state.revision,action:a.id});
}
function renderActionList(root, actions, empty) {
  root.replaceChildren(...(actions.length?actions.map(a=>{
    const b=text("button",a.label,"action "+a.kind);
    b.type="button";b.dataset.kind=a.kind;b.dataset.actionId=String(a.id);b.disabled=pending;
    b.onclick=()=>apply(a);return b;
  }):[text("p",empty,"muted")]));
}
function renderActions(){
  $("action-count").textContent="("+state.actions.length+")";
  $("toolbar-action-count").textContent=state.actions.length;
  renderActionList($("actions"),state.actions,state.finished?state.outcome:"No player actions available.");
}
function render(){
  if(!state)return;
  $("welcome").hidden=true;
  $("game").hidden=false;
  $("game").dataset.revision=String(state.revision);
  $("game").dataset.phase=state.phase;
  $("life").textContent=state.life;
  $("opp-life").textContent=state.opponent_life;
  $("turn").textContent="Turn "+state.turn;
  $("phase").textContent=readable(state.phase);
  $("priority").textContent=state.finished?state.outcome:state.priority_player===0?"Your priority":"Opponent priority";
  $("mana").textContent=state.mana||"—";
  $("land-plays").textContent=state.land_plays+" land plays";
  $("library").textContent=state.library;
  $("tax").textContent="Tax "+state.commander_tax;
  for(const [id,key] of Object.entries(zoneKeys))renderZone(id,key);
  $("stack-count").textContent=state.stack.length;
  renderList("stack",state.stack.slice().reverse(),"Empty");
  renderList("log",state.log,"No actions yet");
  renderActions();renderCardDetail();disableControls();
}
function renderCardDetail(){
  if(!state)return;
  const c=allCards().find(c=>c.id===selected);
  $("card-detail").replaceChildren(...(c?[
    text("p",c.name,"detail-name"),
    text("p",c.kind+" · "+(c.cost||"No mana cost")+" · #"+c.id,"detail-meta"),
    text("p",c.oracle||"No rules text","detail-oracle"),
    text("p",[c.stats,c.tapped?"Tapped":"",c.sick?"Summoning sick":"",c.damage?c.damage+" damage":"",c.counters?c.counters+" net counters":"",c.loyalty!==null?c.loyalty+" loyalty":"",c.attached_to!==null?"Attached to #"+c.attached_to:""].filter(Boolean).join(" · "),"detail-meta")
  ]:[text("p","Tap a card to inspect it and filter its legal actions.","muted")]));
  if(c&&artEnabled){const image=cardArt(c,true);if(image)$("card-detail").prepend(image);}
  const actions=c?state.actions.filter(a=>a.objects.includes(c.id)):[];
  let empty=state.finished?state.outcome:"No legal actions for this card.";
  if(c && !state.finished && !actions.length && state.command.some(card=>card.id===c.id)){
    if(state.phase==="Mulligan"){
      empty="Keep or mulligan your opening hand first using Actions.";
    }else if(!["PreCombatMain","PostCombatMain"].includes(state.phase)||state.active_player!==0||state.priority_player!==0||state.stack.length){
      empty="Normally cast your commander during your main phase, with an empty stack and your priority. Pass priority to continue; leave your mana sources untapped.";
    }else{
      empty="No affordable commander cast available. Check required colors and commander tax.";
    }
  }
  renderActionList($("card-actions"),actions,empty);
}
$("new-game").onclick=()=>{
  if(state && ready && !state.finished && state.log.length && !confirm("Discard the current game and start over?"))return;
  selected=null;
  send("new",{deck:$("deck").value});
};
$("undo").onclick=()=>{if(state?.can_undo)send("undo",{revision:state.revision});};
$("pass").onclick=()=>apply(state?.actions.find(a=>a.kind==="pass"));
$("end-turn").onclick=()=>apply(state?.actions.find(a=>a.kind==="end_turn"));
$("show-menu").onclick=$("welcome-menu").onclick=()=>openDialog("menu-dialog");
$("show-actions").onclick=()=>{if(state)openDialog("actions-dialog");};
for(const b of document.querySelectorAll("[data-zone-dialog]"))b.onclick=()=>openZone(b.dataset.zoneDialog);
for(const b of document.querySelectorAll("[data-close]"))b.onclick=()=>$(b.dataset.close).close();
for(const id of dialogIds){
  const dialog=$(id);
  dialog.addEventListener("click",event=>{if(event.target===dialog)dialog.close();});
}
$("deck-name").oninput=invalidateCoverage;
$("deck-text").oninput=invalidateCoverage;
$("deck-file").onchange=async()=>{
  const f=$("deck-file").files?.[0];
  if(!f)return;
  if(f.size>128*1024){$("coverage").replaceChildren(text("p","File exceeds 128 KiB.","coverage-error"));return;}
  try{
    const contents=await f.text();
    if(pending)return;
    $("deck-text").value=contents;$("deck-name").value=f.name.replace(/\.txt$/i,"").slice(0,200);
    invalidateCoverage();
  }catch(e){$("coverage").replaceChildren(text("p",String(e),"coverage-error"));}
  finally{$("deck-file").value="";}
};
$("inspect-deck").onclick=()=>send("inspect",draft());
$("start-custom").onclick=()=>{
  if(!coverage?.playable||checkedDraft!==draftKey()||!canReplace())return;
  selected=null;send("custom",draft());
};
$("save-game").onclick=()=>{
  if(readLocal(SAVE_KEY)!==null&&!confirm("Replace the existing saved game?"))return;
  send("save");
};
$("load-game").onclick=()=>{
  const save=readLocal(SAVE_KEY);
  if(save===null||!canReplace())return;
  selected=null;send("load",{save});
};
$("delete-save").onclick=()=>{
  if(confirm("Delete the saved game from this browser?")&&removeLocal(SAVE_KEY))saveNotice("Saved game deleted.");
  disableControls();
};
try {
  const savedDraft=JSON.parse(readLocal(DRAFT_KEY)||"null");
  if(savedDraft && typeof savedDraft.name==="string" && typeof savedDraft.contents==="string"){
    $("deck-name").value=savedDraft.name;$("deck-text").value=savedDraft.contents;
  }
} catch(e) { /* Invalid draft is ignored; game saves remain separate. */ }
if(!storageAvailable)saveNotice("Local storage is unavailable in this browser.");
else if(readLocal(SAVE_KEY)!==null)saveNotice("Saved game available. Resume whenever you are ready.");
$("export-game").onclick=()=>send("export");
$("import-game").onclick=()=>$("save-file").click();
$("save-file").onchange=async()=>{
  const file=$("save-file").files?.[0];$("save-file").value="";
  if(!file)return;
  if(file.size>2*1024*1024){saveNotice("Save exceeds 2 MiB.");return;}
  try{
    const save=await file.text();
    if(pending||!ready||!canReplace())return;
    selected=null;send("load",{save});
  }catch(e){saveNotice("Could not read save: "+String(e));}
};
artEnabled=readLocal("mtg-goldfish-art")!=="off";
$("art-toggle").checked=artEnabled;
$("art-toggle").onchange=()=>{
  artEnabled=$("art-toggle").checked;
  try{localStorage.setItem("mtg-goldfish-art",artEnabled?"on":"off");}catch(e){}
  if(state)render();
};
loadArt().then(()=>{if(state&&artEnabled)render();});
send("init");
