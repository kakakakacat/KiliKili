const page=figma.currentPage, newBoards=page.children.filter(n=>/^(Dynamics|Mine) \/ /.test(n.name));
if (newBoards.length!==4) throw Error("Expected four new screens; found "+newBoards.length);
const bank=page.children.find(n=>n.name==="04 动态与我的 · 组件");
const source=page.children.find(n=>n.id==="2:178");
const watch=page.children.find(n=>n.id==="2:371");
const getImage=n=>n.fills?.[0]?.imageHash;
const oldKey={train:0,alps:1,cafe:5,road:4,woods:6};
const hashes={trainWide:getImage(watch.findOne(n=>n.name==="Main video photo"))};
for(const [key,index] of Object.entries(oldKey))hashes[key]=getImage(source.findOne(n=>n.name==="Card / "+index).findOne(n=>n.name==="Photo"));
for(const [key,data] of Object.entries(assets))hashes[key]=figma.createImage(Uint8Array.from(atob(data),c=>c.charCodeAt(0))).hash;
const fill=(h)=>({type:"SOLID",color:{r:parseInt(h.slice(0,2),16)/255,g:parseInt(h.slice(2,4),16)/255,b:parseInt(h.slice(4,6),16)/255}});
const writePhoto=(n,k)=>{if(!hashes[k])throw Error("Missing "+k);n.fills=[{type:"IMAGE",imageHash:hashes[k],scaleMode:"FILL"}];};
const resumeKeys=["train","alps","cafe"], progress=[.62,.38,.27];
const applied=[],errors=[];
for(const n of bank.findAll(n=>n.type==="RECTANGLE"&&/^Photo \/ /.test(n.name))){
  writePhoto(n,n.name.endsWith("Creator")?"up0":"train");
}
for(const board of newBoards){
  for(const n of board.findAll(n=>n.type==="RECTANGLE")){
    if(n.name==="Unread" && /Creator (chip|row) \/ \d/.test(n.parent.name)){n.visible=n.parent.name.endsWith("/ 0");continue;}
    if(n.name==="Progress / Fill"){
      const i=Number(n.parent.name.split(" / ").at(-1)), track=n.parent.findOne(n=>n.name==="Progress / Track");
      try{n.resizeWithoutConstraints(track.width*progress[i],4);}catch(e){errors.push("progress: "+String(e));}
      continue;
    }
    if(!n.name.startsWith("Photo / "))continue;
    let k=n.name.slice(8);
    if(k==="Creator")k="up"+n.parent.name.split(" / ").at(-1);
    if(k==="Resume")k=resumeKeys[Number(n.parent.name.split(" / ").at(-1))];
    if(!hashes[k]){errors.push(n.name+" missing "+k);continue;}
    writePhoto(n,k);applied.push(n.id);
  }
}
const styles=Object.fromEntries((await figma.getLocalTextStylesAsync()).map(s=>[s.name,s.id]));
const inInstance=n=>{for(let p=n.parent;p&&p.type!=="PAGE";p=p.parent)if(p.type==="INSTANCE")return true;return false;};
const styleFor=n=>{
  if(n.name==="Brand")return "Brand / "+(n.fontSize===20?"Phone":"Desktop");
  if(n.name.endsWith(" Tab"))return "Label / Tabs";
  if(n.name==="Timestamp"||n.name==="Status"||n.name==="Progress copy"||n.name==="Watch later metadata")return "Metadata";
  if(n.name==="Duration")return "Overlay / Numeric";
  if(n.name==="Post text")return "Body";
};
const col=(await figma.variables.getLocalVariableCollectionsAsync()).find(c=>c.name==="KiliKili / Color");
const vars=Object.fromEntries((await figma.variables.getLocalVariablesAsync("COLOR")).filter(v=>v.variableCollectionId===col?.id).map(v=>[v.name,v]));
const colorKeys={"F7F7F9":"surface/canvas","19191D":"text/primary","60606C":"text/secondary","E2E2E8":"border/subtle","EEEEF2":"surface/pressed","A82050":"accent/primary","FFFFFF":"surface/panel"};
const toHex=({r,g,b})=>[r,g,b].map(v=>Math.round(v*255).toString(16).padStart(2,"0")).join("").toUpperCase();
for(const root of [...newBoards,bank]){
  for(const n of [root,...root.findAll()]){
    if(inInstance(n))continue;
    const st=n.type==="TEXT"?styles[styleFor(n)]:null;
    if(st)await n.setTextStyleIdAsync(st);
    if(!Array.isArray(n.fills)||n.fills.length!==1||n.fills[0].type!=="SOLID")continue;
    const paint=n.fills[0], k=colorKeys[toHex(paint.color)];
    if(k&&vars[k]&&(paint.opacity??1)===1)n.fills=[figma.variables.setBoundVariableForPaint(paint,"color",vars[k])];
  }
}
function activate(nav,section,phone){
  const names=["首页","动态","收藏","我的"],icons=["home","activity","star","user"];
  const drop=nav.findOne(n=>n.name==="Selection / Liquid droplet");
  const itemW=phone?79.5:95;
  drop.x=6+(itemW+4)*section;
  names.forEach((label,i)=>{
    const color=fill(i===section?"A82050":"44444E");
    nav.findOne(n=>n.name==="Navigation / "+label).fills=[color];
    const icon=nav.findOne(n=>n.name==="Icon / "+icons[i]);
    for(const v of icon.findAll(n=>n.type==="VECTOR")){
      if(Array.isArray(v.strokes)&&v.strokes.length)v.strokes=[color];
      if(Array.isArray(v.fills)&&v.fills.length)v.fills=[color];
    }
  });
}
for(const board of newBoards){
  const phone=board.width===390, section=board.name.startsWith("Dynamics")?1:3;
  const navbar=board.findOne(n=>n.name==="Liquid Glass / 固定底栏");
  try{activate(navbar,section,phone);}
  catch(e){
    try{
      const src=await figma.getNodeByIdAsync(phone?"2:44":"2:61");
      const variant=src.clone();variant.name=src.name+" / "+(section===1?"Dynamics":"Mine");
      bank.appendChild(variant);variant.x=section===1?490:490;variant.y=(section===1?66:210)+(phone?0:65);
      activate(variant,section,phone);navbar.swapComponent(variant);
    }catch(err){errors.push("Navigation: "+String(e)+" / "+String(err));}
  }
}
const hit=[];
for(const phone of [true,false]){
  const device=phone?"Phone":"Desktop";
  const boards=[page.children.find(n=>n.name.startsWith("Home / "+device)),newBoards.find(n=>n.name.startsWith("Dynamics / "+device)),newBoards.find(n=>n.name.startsWith("Mine / "+device))];
  const position=phone?{x:24,y:760,w:79.5,h:48}:{x:518,y:820,w:95,h:44};
  for(let i=0;i<boards.length;i++){
    for(let j=0;j<boards.length;j++){
      if(i===j)continue;
      const t=[0,1,3][j],name="Prototype / "+["首页","动态","我的"][j];
      if(boards[i].children.some(n=>n.name===name))continue;
      const target=$fig.rectangle({name,x:position.x+6+(position.w+4)*t,y:position.y+6,width:position.w,height:position.h,fills:[{...fill("FFFFFF"),opacity:0}],constraints:{horizontal:"CENTER",vertical:"MAX"}});
      $fig.get(boards[i].id).append(target);hit.push({target,dest:boards[j]});
    }
  }
}
await $fig.done();
for(const {target,dest} of hit){
  await target.node.setReactionsAsync([{trigger:{type:"ON_CLICK"},actions:[{type:"NODE",destinationId:dest.id,navigation:"NAVIGATE",transition:null,preserveScrollPosition:false}]}]);
}
return {photoFills:applied.length,prototypeLinks:hit.length,errors,boards:newBoards.map(b=>({id:b.id,name:b.name,selectedX:b.findOne(n=>n.name==="Selection / Liquid droplet").x,missing:b.findAll(n=>n.type==="RECTANGLE"&&n.name.startsWith("Photo / ")&&n.fills?.[0]?.type!=="IMAGE").length}))};
