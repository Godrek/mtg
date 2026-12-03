// Only same-origin, build-time cached images. No runtime Scryfall API calls.
let manifest = Object.create(null);
const failed = new Set();
export async function loadArt() {
  try {
    const response=await fetch(new URL("./art/manifest.json",import.meta.url));
    if(!response.ok)return;
    const data=await response.json();
    if(!data||typeof data!=="object"||Array.isArray(data))return;
    for(const [name,file] of Object.entries(data)){
      if(typeof file==="string"&&/^[a-f0-9]{24}\.jpg$/.test(file))manifest[name]=file;
    }
  }catch(e){/* Text cards are always available. */}
}
export function cardArt(card,detail=false) {
  // Generated token definitions are not guaranteed to match printed cards.
  if(card.token)return null;
  const file=manifest[card.name.trim().toLowerCase()];
  if(!file||failed.has(file))return null;
  const img=document.createElement("img");
  img.className=detail?"detail-art":"card-art";
  img.alt=detail?card.name+" card scan":"";
  img.loading="lazy";img.decoding="async";
  img.width=146;img.height=204;
  img.addEventListener("error",()=>{failed.add(file);img.remove();},{once:true});
  img.src=new URL("./art/"+file,import.meta.url).href;
  return img;
}
