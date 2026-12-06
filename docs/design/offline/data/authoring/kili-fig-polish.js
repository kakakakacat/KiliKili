const page=figma.currentPage;
page.name="01 · KiliKili 双端设计";
const screens=page.children.filter(n=>/^(Home|Watch) \/ /.test(n.name));
const bank=page.children.find(n=>n.name==="02 组件与材质");
const sourceNodes=[...screens,bank].flatMap(root=>[root,...root.findAll()]);
const inInstance=node=>{for(let p=node.parent;p && p.type!=="PAGE";p=p.parent){if(p.type==="INSTANCE")return true;}return false;};
const styles=Object.fromEntries((await figma.getLocalTextStylesAsync()).map(s=>[s.name,s.id]));
const rgb=h=>({r:parseInt(h.slice(0,2),16)/255,g:parseInt(h.slice(2,4),16)/255,b:parseInt(h.slice(4,6),16)/255});
const colors={
  "surface/canvas":["F7F7F9","111114"],"surface/panel":["FFFFFF","1B1B20"],"surface/pressed":["EEEEF2","26262D"],
  "text/primary":["19191D","F4F4F6"],"text/secondary":["60606C","AAAAB6"],"border/subtle":["E2E2E8","34343C"],
  "accent/primary":["A82050","FF8BAC"],"accent/on-primary":["FFFFFF","32101D"],
  "player/matte":["08080A","08080A"],"player/on-image":["FFFFFF","FFFFFF"]
};
const names=["Light","Dark"];
const existing=await figma.variables.getLocalVariableCollectionsAsync();
const primary=existing.find(c=>c.name==="KiliKili / Color")||figma.variables.createVariableCollection("KiliKili / Color");
const lightId=primary.defaultModeId;
primary.renameMode(lightId,"Light");
let darkId=primary.modes.find(m=>m.name==="Dark")?.modeId;
let separate=null;
try { if(!darkId)darkId=primary.addMode("Dark"); }
catch(e){
  separate=existing.find(c=>c.name==="KiliKili / Color — Dark")||figma.variables.createVariableCollection("KiliKili / Color — Dark");
  darkId=separate.defaultModeId;separate.renameMode(darkId,"Dark");
}
const tokens=[{},{}];
const previous=await figma.variables.getLocalVariablesAsync("COLOR");
const get=(name,index)=>{
  const col=index===1&&separate?separate:primary;
  return previous.find(v=>v.variableCollectionId===col.id&&v.name===name)||tokens[0][name]&&col===primary&&tokens[0][name]||figma.variables.createVariable(name,col,"COLOR");
};
for(const [name,values] of Object.entries(colors)){
  tokens[0][name]=get(name,0);tokens[0][name].setValueForMode(lightId,rgb(values[0]));
  tokens[1][name]=get(name,1);tokens[1][name].setValueForMode(darkId,rgb(values[1]));
}
const inDark=node=>{for(let p=node;p&&p.type!=="PAGE";p=p.parent){if(p.name.startsWith("Watch / ")||p.name.startsWith("Media / Related /"))return true;}return false;};
screens.forEach(n=>{if(!separate)n.setExplicitVariableModeForCollection(primary,inDark(n)?darkId:lightId);});
if(!separate)for(const node of bank.children.filter(n=>n.name.startsWith("Media / Related /")))node.setExplicitVariableModeForCollection(primary,darkId);
function styleFor(n){
  const name=n.name;
  if (name==="KiliKili 字标")return "Brand / "+(n.fontSize===20?"Phone":"Desktop");
  if (name==="时长"||name==="进度时间")return "Overlay / Numeric";
  if (name==="标题")return "Title / Card / "+(n.fontSize===14?"Phone":"Desktop");
  if (name==="推荐标题")return "Title / Related";
  if (/^(视频信息|推荐数据|视频统计|粉丝数|互动 \/ )/.test(name))return "Metadata";
  if (name.startsWith("Navigation / "))return "Label / "+(n.fontSize===11?"Phone":"Desktop")+" Nav";
  if (name.startsWith("频道 / ")||name.endsWith(" Tab"))return "Label / Tabs";
  if (name==="视频标题")return "Heading / "+(n.fontSize===20?"Phone":"Desktop");
  if (name==="接下来播放")return "Heading / Section";
  if (name==="简介")return "Body";
}
const toHex=({r,g,b})=>[r,g,b].map(v=>Math.round(v*255).toString(16).padStart(2,"0")).join("").toUpperCase();
const styled=[],bound=[],issues=[];
for(const n of sourceNodes){
  if(inInstance(n))continue;
  try{
    if(n.type==="TEXT"){
      const style=styles[styleFor(n)];
      if(style){await n.setTextStyleIdAsync(style);styled.push(n.id);}
    }
    if(!Array.isArray(n.fills)||n.fills.length!==1||n.fills[0].type!=="SOLID")continue;
    const idx=inDark(n)?1:0, paint=n.fills[0], current=toHex(paint.color);
    const safeKeys=n.type==="TEXT"?["text/primary","text/secondary","accent/primary","accent/on-primary","player/on-image"]:
      ["surface/canvas","surface/panel","surface/pressed","border/subtle","accent/primary"];
    const key=safeKeys.find(key=>colors[key][idx]===current);
    if(key && (paint.opacity??1)===1){
      n.fills=[figma.variables.setBoundVariableForPaint(paint,"color",tokens[idx][key])];
      bound.push(n.id);
    }
  }catch(e){issues.push({name:n.name,message:String(e)});}
}
const links=[];
for(const platform of ["Phone","Desktop"]){
  const home=screens.find(n=>n.name.startsWith("Home / "+platform));
  const watch=screens.find(n=>n.name.startsWith("Watch / "+platform));
  for(const [node,dest] of [[home.findOne(n=>n.name==="Card / 0"),watch],[watch.findOne(n=>n.name==="Icon / back"),home]]){
    if(!node||typeof node.setReactionsAsync!=="function")continue;
    try {await node.setReactionsAsync([{trigger:{type:"ON_CLICK"},actions:[{type:"NODE",destinationId:dest.id,navigation:"NAVIGATE",transition:null,preserveScrollPosition:false}]}]);links.push(node.id);}catch(e){issues.push({name:node.name,message:String(e)});}
  }
}
return {textStyles:Object.keys(styles).length,styled:styled.length,boundColors:bound.length,colorModeStyle:separate?"separate-collections":"single-collection",links,issues:issues.slice(0,12)};
