const $ = id => document.getElementById(id);
let worker = null, state = null, selected = null, filter = false, pending = false;
let serial = 0, timer, ready = false;
const zoneKeys = { opponent:"opponent_battlefield", battlefield:"battlefield", hand:"hand", command:"command", graveyard:"graveyard", exile:"exile" };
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
  $("undo").disabled = pending || !state?.can_undo;
  $("pass").disabled = pending || !state?.actions.some(a=>a.kind==="pass");
  $("end-turn").disabled = pending || !state?.actions.some(a=>a.kind==="end_turn");
  for(const el of $("actions").querySelectorAll("button")) el.disabled=pending;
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
    if(!data.ok){fail(data.error);return;}
    ready=true;
    if(data.view){
      state=data.view;
      if(!allCards().some(c=>c.id===selected)){selected=null;filter=false;}
      render();
      status(state.finished?state.outcome:"Ready");
    } else {status("Choose a preset and start a game.");}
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
  selected=selected===id?null:id;
  filter=selected!==null;
  render();
  if(selected!==null && matchMedia("(max-width: 800px)").matches) {
    $("card-detail").parentElement.scrollIntoView({block:"start",behavior:"smooth"});
  }
}
function cardButton(c,zone){
  const b=document.createElement("button");
  b.type="button";
  b.className="card"+(c.kind.includes("Land")?" land":c.kind.includes("Artifact")?" artifact":"")+(c.tapped?" tapped":"")+(state.actions.some(a=>a.objects.includes(c.id))?" legal":"");
  b.dataset.objectId=String(c.id);
  b.dataset.zone=zone;
  b.setAttribute("aria-pressed",String(selected===c.id));
  b.setAttribute("aria-label",c.name+" #"+c.id+(c.tapped?", tapped":""));
  b.append(text("span",c.name,"card-name"),text("span",c.kind+(c.token?" · Token":""),"card-kind"));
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
  el.replaceChildren(...(cs.length?cs.map(c=>cardButton(c,id)):[text("p","Empty","empty")]));
}
function renderList(id,items,empty){
  $(id).replaceChildren(...(items.length?items.map(s=>text("li",s)):[text("li",empty,"muted")]));
}
function apply(a){
  if(!a||pending||!ready)return;
  if(a.kind==="concede"&&!confirm("Concede this game?"))return;
  send("apply",{revision:state.revision,action:a.id});
}
function renderActions(){
  const cs=state.actions.filter(a=>!filter||selected===null||a.objects.includes(selected));
  $("action-count").textContent=cs.length+" / "+state.actions.length;
  $("all-actions").setAttribute("aria-pressed",String(!filter));
  $("selected-actions").setAttribute("aria-pressed",String(filter));
  $("selected-actions").disabled=selected===null;
  $("actions").replaceChildren(...(cs.length?cs.map(a=>{
    const b=text("button",a.label,"action "+a.kind);
    b.type="button";b.dataset.kind=a.kind;b.dataset.actionId=String(a.id);b.disabled=pending;
    b.onclick=()=>apply(a);return b;
  }):[text("p",state.finished?state.outcome:filter?"No actions for this card. Choose All for other options.":"No player actions available.","muted")]));
}
function render(){
  if(!state)return;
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
  const c=allCards().find(c=>c.id===selected);
  $("clear-selection").hidden=!c;
  $("card-detail").replaceChildren(...(c?[
    text("p",c.name,"detail-name"),
    text("p",c.kind+" · "+(c.cost||"No mana cost")+" · #"+c.id,"detail-meta"),
    text("p",c.oracle||"No rules text","detail-oracle"),
    text("p",[c.stats,c.tapped?"Tapped":"",c.sick?"Summoning sick":"",c.damage?c.damage+" damage":"",c.counters?c.counters+" net counters":"",c.loyalty!==null?c.loyalty+" loyalty":"",c.attached_to!==null?"Attached to #"+c.attached_to:""].filter(Boolean).join(" · "),"detail-meta")
  ]:[text("p","Tap a card to inspect it and filter its legal actions.","muted")]));
  renderActions();disableControls();
}
$("new-game").onclick=()=>{
  if(state && ready && !state.finished && state.log.length && !confirm("Discard the current game and start over?"))return;
  selected=null;filter=false;
  send("new",{deck:$("deck").value});
};
$("undo").onclick=()=>{if(state?.can_undo)send("undo",{revision:state.revision});};
$("pass").onclick=()=>apply(state?.actions.find(a=>a.kind==="pass"));
$("end-turn").onclick=()=>apply(state?.actions.find(a=>a.kind==="end_turn"));
$("all-actions").onclick=()=>{filter=false;renderActions();};
$("selected-actions").onclick=()=>{filter=true;renderActions();};
$("clear-selection").onclick=()=>{selected=null;filter=false;render();};
$("show-actions").onclick=()=>{$("actions-title").scrollIntoView({block:"start",behavior:"smooth"});};
send("init");
