const p=figma.currentPage;
const guests=p.children.filter(n=>/^Guest (Dynamics|Mine) \//.test(n.name));
const overlays=p.children.filter(n=>n.name.startsWith("Login Overlay / "));
if(guests.length!==4||overlays.length!==8)throw Error("Guest/overlay screen count mismatch");
const bank=p.children.find(n=>n.name==="05 登录 · 组件与状态");
const rgb=h=>({r:parseInt(h.slice(0,2),16)/255,g:parseInt(h.slice(2,4),16)/255,b:parseInt(h.slice(4,6),16)/255});
const fill=h=>({type:"SOLID",color:rgb(h)});
const img=Object.fromEntries(Object.entries(assets).map(([k,v])=>[k,figma.createImage(Uint8Array.from(atob(v),ch=>ch.charCodeAt(0))).hash]));
const errors=[],links=[];
const apply=(node,hash)=>node.fills=[{type:"IMAGE",imageHash:hash,scaleMode:"FILL"}];
for(const n of guests.flatMap(g=>g.findAll(n=>n.name==="Photo / Guest artwork"))){apply(n,img.art);n.blendMode="MULTIPLY";}
for(const n of bank.findAll(n=>n.name==="Photo / Sample QR"))apply(n,img.qr);
const darkMode=(nav,selected,m)=>{
  const labels=["首页","动态","收藏","我的"], keys=["home","activity","star","user"];
  nav.findOne(n=>n.name==="Selection / Liquid droplet").x=6+((m?79.5:95)+4)*selected;
  labels.forEach((name,i)=>{
    const color=fill(i===selected?"A82050":"44444E");
    nav.findOne(n=>n.name==="Navigation / "+name).fills=[color];
    for(const n of nav.findOne(n=>n.name==="Icon / "+keys[i]).findAll(x=>x.type==="VECTOR")){
      if(Array.isArray(n.strokes)&&n.strokes.length)n.strokes=[color];
      if(Array.isArray(n.fills)&&n.fills.length)n.fills=[color];
    }
  });
};
const variableCollection=(await figma.variables.getLocalVariableCollectionsAsync()).find(n=>n.name==="KiliKili / Color");
const variables=Object.fromEntries((await figma.variables.getLocalVariablesAsync("COLOR")).filter(v=>v.variableCollectionId===variableCollection?.id).map(v=>[v.name,v]));
const colorKeys={"F7F7F9":"surface/canvas","19191D":"text/primary","60606C":"text/secondary","E2E2E8":"border/subtle","EEEEF2":"surface/pressed","A82050":"accent/primary","FFFFFF":"surface/panel"};
const toHex=({r,g,b})=>[r,g,b].map(v=>Math.round(v*255).toString(16).padStart(2,"0")).join("").toUpperCase();
const insideInstance=n=>{for(let a=n.parent;a&&a.type!=="PAGE";a=a.parent)if(a.type==="INSTANCE")return true;return false;};
for(const root of [...guests,bank]){
  for(const n of [root,...root.findAll()]){
    if(insideInstance(n)||!Array.isArray(n.fills)||n.fills.length!==1||n.fills[0].type!=="SOLID")continue;
    const paint=n.fills[0], key=colorKeys[toHex(paint.color)];
    if(key&&variables[key]&&(paint.opacity??1)===1)n.fills=[figma.variables.setBoundVariableForPaint(paint,"color",variables[key])];
  }
}
const tabs=["QR","SMS","Password","Cookie"];
const hit=[];
const transparent=()=>[{...fill("FFFFFF"),opacity:0}];
function target(parent,name,x,y,width,height,action){
  const node=$fig.rectangle({name:"Prototype / "+name,x,y,width,height,fills:transparent()});
  $fig.get(parent.id).append(node);hit.push({node,action});
}
const navigate=(dest,method="NAVIGATE")=>({type:"NODE",destinationId:dest.id,navigation:method,transition:null,preserveScrollPosition:false});
for(const g of guests){
  const m=g.width===390, platform=m?"Phone":"Desktop", profile=g.name.startsWith("Guest Mine");
  const nav=g.findOne(n=>n.name==="Liquid Glass / 固定底栏");
  const existingNav=p.children.find(n=>n.name==="04 动态与我的 · 组件").children.find(n=>n.name==="Navigation / Liquid Glass / "+platform+" / "+(profile?"Mine":"Dynamics"));
  if(existingNav) nav.swapComponent(existingNav);else darkMode(nav,profile?3:1,m);
  const start=overlays.find(n=>n.name==="Login Overlay / "+platform+" / "+(m?"SMS":"QR"));
  const home=p.children.find(n=>n.name.startsWith("Home / "+platform));
  const other=guests.find(n=>n.name.startsWith("Guest "+(profile?"Dynamics":"Mine")+" / "+platform));
  const x=m?24:518,y=m?760:820,w=m?79.5:95,h=m?48:44;
  target(g,"首页",x+6,y+6,w,h,navigate(home));
  target(g,profile?"动态":"我的",x+6+(w+4)*(profile?1:3),y+6,w,h,navigate(other));
  const main=g.findOne(n=>n.name==="Open login");
  links.push({node:main,action:navigate(start,"OVERLAY")});
  if(!profile)links.push({node:g.findOne(n=>n.name==="Back to Home"),action:navigate(home)});
}
for(const o of overlays){
  const m=o.width===390, platform=m?"Phone":"Desktop",current=o.name.split(" / ").at(-1);
  const px=m?0:480,py=m?426:220,w=m?390:480,inset=m?20:26,item=(w-inset*2-8)/4,segY=m?75:84;
  const close={type:"CLOSE"};
  target(o,"关闭",px+w-51,py+8,44,44,close);
  target(o,"关闭遮罩（上方）",0,0,o.width,py,close);
  if(!m){
    target(o,"关闭遮罩（左侧）",0,py,px,460,close);
    target(o,"关闭遮罩（右侧）",px+w,py,px,460,close);
    target(o,"关闭遮罩（下方）",0,py+460,o.width,o.height-py-460,close);
  }
  tabs.forEach((method,i)=>{
    if(method===current)return;
    const dest=overlays.find(n=>n.name==="Login Overlay / "+platform+" / "+method);
    target(o,"切换至 "+method,px+inset+4+item*i,py+segY,item,44,navigate(dest,"SWAP"));
  });
}
await $fig.done();
for(const {node,action} of [...links,...hit]){
  const target=node.node??node;
  try{await target.setReactionsAsync([{trigger:{type:"ON_CLICK"},actions:[action]}]);}
  catch(e){errors.push({name:target.name,navigation:action.navigation??action.type,error:String(e)});}
}
return {guest:guests.length,overlays:overlays.length,illustrations:guests.flatMap(g=>g.findAll(n=>n.name==="Photo / Guest artwork"&&n.fills[0].type==="IMAGE")).length,loginPanelComponents:bank.children.filter(n=>n.type==="COMPONENT").length,reactions:links.length+hit.length-errors.length,errors};
