const c={canvas:"#F7F7F9",white:"#FFFFFF",text:"#19191D",muted:"#60606C",line:"#E2E2E8",accent:"#A82050",pressed:"#EEEEF2",tint:"#F6E8ED"};
const rgb=h=>({r:parseInt(h.slice(1,3),16)/255,g:parseInt(h.slice(3,5),16)/255,b:parseInt(h.slice(5,7),16)/255});
const solid=(h,opacity=1)=>({type:"SOLID",color:rgb(h),opacity});
const box=(name,x,y,width,height,fill=null,r=0,border=false,opacity=1)=>$fig.rectangle({name,x,y,width,height,cornerRadius:r,fills:fill?[solid(fill,opacity)]:[],...(border?{strokes:[solid(c.line)],strokeWeight:1,strokeAlign:"INSIDE"}:{})});
const frm=(name,x,y,width,height,kids=[],extra={})=>$fig.frame({name,x,y,width,height,fills:[],...extra},kids);
const txt=(name,s,x,y,w,size,line,opts={})=>{
  const {color=c.text,weight="Medium",align="LEFT",latin=false,lines=1}=opts;
  return $fig.text({name,characters:s,x,y,width:w,height:line*lines,fontName:{family:latin?"Inter":"Noto Sans SC",style:weight},fontSize:size,lineHeight:{unit:"PIXELS",value:line},textAutoResize:"NONE",textAlignHorizontal:align,textAlignVertical:"CENTER",fills:[solid(color)]});
};
const photo=(key,x,y,w,h,r=8)=>box("Photo / "+key,x,y,w,h,"#DFE0E5",r);
const rule=(x,y,w)=>box("Divider",x,y,w,1,c.line);
const iconPaths={
  search:'<circle cx="11" cy="11" r="7"/><path d="m20 20-4-4"/>',
  history:'<path d="M3 12a9 9 0 1 0 3-6.7L3 8m0-5v5h5m4-1v5l3 2"/>',
  bell:'<path d="M18 8a6 6 0 0 0-12 0c0 7-3 7-3 9h18c0-2-3-2-3-9m-8 12a2 2 0 0 0 4 0"/>',
  more:'<circle cx="12" cy="5" r="1"/><circle cx="12" cy="12" r="1"/><circle cx="12" cy="19" r="1"/>',
  chevron:'<path d="m9 18 6-6-6-6"/>',
  play:'<path d="m9 5 11 7-11 7z" fill="currentColor"/>',
  share:'<path d="m21 11-7-7v5C7 9 4 13 3 20c3-4 6-6 11-6v5z"/>',
  chat:'<path d="M20 14a3 3 0 0 1-3 3h-4l-4 3v-3H7a3 3 0 0 1-3-3V8a3 3 0 0 1 3-3h10a3 3 0 0 1 3 3z"/>',
  like:'<path d="M7 10 12 3c2 0 3 2 2 5l-.5 2H20a2 2 0 0 1 2 2l-2 7a2 2 0 0 1-2 2H7zM7 10H3v11h4"/>',
  bookmark:'<path d="M6 5a2 2 0 0 1 2-2h8a2 2 0 0 1 2 2v16l-6-4-6 4z"/>',
  download:'<path d="M12 3v12m-5-5 5 5 5-5M4 16v3a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2v-3"/>',
  star:'<path d="m12 3 2.8 5.7 6.2.9-4.5 4.4 1.1 6.2-5.6-3-5.6 3 1.1-6.2L3 9.6l6.2-.9z"/>',
  switch:'<path d="M4 8h15m-4-4 4 4-4 4m5 4H5m4-4-4 4 4 4"/>',
  gear:'<circle cx="12" cy="12" r="3"/><path d="M9 3h6l.5 3 2 .9L20 6l3 5-2 2 .1 2 2 2-3 5-2.5-1-2 .9-.5 2H9l-.5-2-2-.9-2.5 1-3-5 2-2 .1-2-2-2 3-5 2.5.9 2-.9z" transform="translate(2 1) scale(.84)"/>',
  palette:'<path d="M12 3a9 9 0 1 0 0 18h1a2 2 0 0 0 1.4-3.4A1 1 0 0 1 15 16h2a4 4 0 0 0 4-4 9 9 0 0 0-9-9z"/><path d="M7.5 11h.01M10 7h.01m4 0h.01m3 3h.01"/>'
};
const ico=(key,x,y,size,color=c.text)=>$fig.svg('<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" color="'+color+'" fill="none" stroke="'+color+'" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round">'+iconPaths[key]+'</svg>',{name:"Icon / "+key,x,y,width:size,height:size});
const tile=(x,y,w,h,r=12)=>box("Panel",x,y,w,h,c.white,r,true);
iconPaths.user='<circle cx="12" cy="8" r="4"/><path d="M4 21v-2a5 5 0 0 1 5-5h6a5 5 0 0 1 5 5v2z"/>';
const sectionBank=frm("05 登录 · 组件与状态",2040,2560,2060,1200,[],{fills:[solid(c.white)],cornerRadius:20});
sectionBank.append(txt("Title","共用登录面板 · 扫码 / 短信 / 密码 / Cookie",32,22,850,24,32,{weight:"Bold"}));
function closeMark(x,y,size=20){
  return $fig.svg('<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#19191D" stroke-width="1.8" stroke-linecap="round"><path d="m6 6 12 12M18 6 6 18"/></svg>',{name:"Icon / Close",x,y,width:size,height:size});
}
function button(name,label,x,y,w,h,primary=true){
  return frm(name,x,y,w,h,[box("Fill",0,0,w,h,primary?c.accent:"#F1E8EC",h/2),txt("Label",label,0,(h-22)/2,w,14,22,{color:primary?c.white:c.accent,align:"CENTER",weight:"Bold"})]);
}
function glass(m){
  return $fig.instance(m?"2:44":"2:61",{name:"Liquid Glass / 固定底栏",x:m?24:518,y:m?760:820,constraints:{horizontal:"CENTER",vertical:"MAX"}});
}
function shell(m,section){
  const nodes=[txt("Brand","KiliKili",m?16:32,m?38:18,120,m?20:22,m?24:28,{latin:true,weight:"Bold"}),
    txt("Page title",section,m?16:32,m?84:77,180,m?22:24,m?30:32,{weight:"Bold"})];
  if(m)nodes.push(box("Search surface",336,32,40,40,c.pressed,12),ico("search",346,42,20));
  else nodes.push(box("Search surface",510,14,420,36,c.pressed,18),ico("search",525,23,18,c.muted),txt("Search label","搜索视频、番剧、UP 主或话题",552,22,330,13,20,{color:c.muted,weight:"Regular"}));
  return nodes;
}
function emptyPage(m){
  const w=m?390:1440,h=m?844:900,kids=shell(m,"动态"),x=w/2;
  if(!m)kids.push(box("Empty state panel",32,132,1376,650,null,16,true));
  kids.push(photo("Guest artwork",x-(m?114:162),m?183:183,m?228:324,m?193:274,0),
    txt("Empty state title","登录后查看动态",x-175,m?409:481,350,m?25:28,m?36:40,{align:"CENTER",weight:"Bold"}),
    txt("Subtitle","关注的 UP 主更新会出现在这里",x-175,m?454:529,350,15,22,{align:"CENTER",color:c.muted,weight:"Regular"}),
    button("Open login","登录",x-(m?104:116),m?512:591,m?208:232,48),
    txt("Back to Home","返回首页",x-75,m?577:652,150,14,22,{align:"CENTER",color:c.muted}),glass(m));
  return frm("Guest Dynamics / "+(m?"Phone":"Desktop")+" · 动态未登录",m?0:470,4200,w,h,kids,{fills:[solid(c.canvas)],clipsContent:true});
}
function settingGuest(x,y,w){
  return frm("应用设置",x,y,w,145,[txt("Section label","应用设置",0,0,w,18,24,{weight:"Bold"}),box("Settings panel",0,37,w,108,c.white,14,true),
  ico("palette",17,54,21),txt("Theme","主题与外观",53,53,w-104,14,22),ico("chevron",w-37,56,16,c.muted),rule(53,90,w-70),
  ico("gear",17,106,21),txt("Settings","设置",53,105,w-104,14,22),ico("chevron",w-37,108,16,c.muted)]);
}
function minePage(m){
  const w=m?390:1440,h=m?844:900,k=shell(m,"我的"), cw=m?358:654,ch=m?248:230,x=m?16:32,y=m?136:144;
  const ax=m?(cw-86)/2:54,ay=m?24:58,sz=m?86:108;
  const tx=m?0:198,tw=m?cw:400,align=m?"CENTER":"LEFT";
  k.push(frm("访客登录卡",x,y,cw,ch,[
    box("Tint",0,0,cw,ch,c.tint,18),box("Avatar glass",ax,ay,sz,sz,c.white,sz/2/1,true,.64),
    ico("user",ax+(sz-42)/2,ay+(sz-42)/2,42,"#646470"),
    txt("Guest heading","未登录",tx,m?120:52,tw,22,30,{align,weight:"Bold"}),
    txt("Guest body","登录后查看收藏和观看记录",tx,m?157:88,tw,14,22,{align,color:c.muted,weight:"Regular"}),
    button("Open login","登录",m?(cw-170)/2:tx,m?190:128,170,44)
  ]),settingGuest(m?16:718,m?414:149,m?358:690),glass(m));
  return frm("Guest Mine / "+(m?"Phone":"Desktop")+" · 我的未登录",m?0:470,5250,w,h,k,{fills:[solid(c.canvas)],clipsContent:true});
}
const boards=[emptyPage(true),emptyPage(false),minePage(true),minePage(false)];
const modes=["扫码","短信","密码","Cookie"];
const modeKeys=["QR","SMS","Password","Cookie"];
const positions=[];
function input(name,prompt,x,y,w,h=46){
  const r=h>50?16:h/2;
  return frm("Input / "+name,x,y,w,h,[box("Surface",0,0,w,h,c.pressed,r),txt("Placeholder",prompt,16,h>50?11:(h-22)/2,w-28,14,22,{color:c.muted,weight:"Regular"})]);
}
function panel(m,index){
  const w=m?390:480,h=m?418:460,inset=m?20:26, boxY=m?75:84, segW=w-inset*2, itemW=(segW-8)/4,intW=w-inset*2;
  const k=[box("Panel surface",0,0,w,h,c.white,24)];
  if(m)k.push(box("Grab handle",w/2-23,13,46,5,"#C9C9CF",2.5));
  k.push(closeMark(w-40,m?20:21),txt("Dialog heading","登录 KiliKili",44,m?27:26,w-88,24,34,{weight:"Bold",align:"CENTER"}),
    box("Capsule / Track",inset,boxY,segW,44,c.pressed,22),
    box("Capsule / Selected",inset+4+itemW*index,boxY+4,itemW,36,c.accent,18));
  modes.forEach((name,i)=>k.push(txt("Capsule / "+name,name,inset+4+itemW*i,boxY+11,itemW,14,22,{align:"CENTER",color:i===index?c.white:c.text,weight:i===index?"Bold":"Medium"})));
  const top=m?143:157;
  if(index===0){
    k.push(box("QR tile",w/2-78,top,156,156,c.white,14,true),
      photo("Sample QR",w/2-65,top+13,130,130,0),
      txt("QR instructions","使用哔哩哔哩 App 扫码登录",inset,top+169,intW,14,22,{align:"CENTER",weight:"Bold"}),
      txt("QR sample label","演示二维码",inset,top+194,intW,11,17,{align:"CENTER",color:c.muted,weight:"Regular"}),
      button("Refresh QR","刷新二维码",w/2-72,top+220,144,38,false));
  }
  if(index===1){
    k.push(input("Country code","+86  ▾",inset,top,75),input("Phone","手机号",inset+83,top,intW-83),
      input("Code","验证码",inset,top+57,intW-116),button("Get SMS","获取验证码",w-inset-108,top+57,108,46,false),
      button("Submit","登录",inset,top+131,intW,48));
  }
  if(index===2){
    k.push(input("Account","邮箱 / 手机号",inset,top,intW),input("Password","密码",inset,top+57,intW),
      txt("Recovery","忘记密码？",w-inset-112,top+115,112,13,20,{align:"RIGHT",color:c.accent}),
      button("Submit","登录",inset,top+155,intW,48));
  }
  if(index===3){
    k.push(input("Cookie","粘贴 Cookie",inset,top,intW,93),
      txt("Cookie hint","使用 Cookie 登录后，部分 App 端功能不可用。",inset,top+105,intW,12,19,{color:c.muted,weight:"Regular"}),
      button("Submit","登录",inset,top+151,intW,48));
  }
  const component=$fig.component({name:"Login / "+(m?"Phone":"Desktop")+" / "+modeKeys[index],x:32+index*(m?421:502),y:m?88:597,width:w,height:h,fills:[]},k);
  sectionBank.append(component);
  return component;
}
const overlays=[];
for(const m of [true,false]){
  const w=m?390:1440,h=m?844:900,pw=m?390:480,ph=m?418:460,px=(w-pw)/2,py=m?426:220;
  for(let i=0;i<4;i++){
    const comp=panel(m,i);
    const children=[box("Modal scrim",0,0,w,h,"#14141C",0,false,.37),$fig.instance(comp,{name:"Reusable login panel",x:px,y:py})];
    const left=2040 + i*(m?460:1490), row=m?4200:5246;
    const overlay=frm("Login Overlay / "+(m?"Phone":"Desktop")+" / "+modeKeys[i],left,row,w,h,children,{clipsContent:true});
    overlays.push({m,i,overlay});
  }
}
await $fig.done();
return {guest:boards.map(n=>({id:n.node.id,name:n.node.name,w:n.node.width,h:n.node.height})),overlays:overlays.map(x=>({id:x.overlay.node.id,m:x.m,i:x.i})),components:sectionBank.node.id};
