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
const newBank=frm("04 动态与我的 · 组件",2040,1510,1050,400,[],{fills:[solid(c.white)],cornerRadius:20});
newBank.append(txt("Title","动态与我的 · 共享组件",24,20,410,24,32,{weight:"Bold"}));
const names=["夜行档案","山野纪行","云海旅人","城市慢行","胶片日记"];
const creator=$fig.component({name:"Dynamics / Creator chip",x:24,y:72,width:64,height:76,fills:[]},[
  photo("Creator",9,0,46,46,23),
  box("Unread",46,0,12,12,c.accent,6),
  txt("Name",names[0],0,50,64,11,16,{align:"CENTER"}).textProp("Name")
]);
const listCreator=$fig.component({name:"Dynamics / Creator row",x:110,y:72,width:332,height:68,fills:[]},[
  photo("Creator",0,11,44,44,22),
  box("Unread",34,9,11,11,c.accent,5.5),
  txt("Name",names[0],58,11,205,14,20,{weight:"Bold"}).textProp("Name"),
  txt("Status","更新了 1 条动态",58,34,210,12,16,{color:c.muted,weight:"Regular"}).textProp("Status"),
  ico("chevron",311,25,17),rule(58,67,274)
]);
const resTitle=["雨夜末班车：沿着海岸线回家","阿尔卑斯的日出","雨夜咖啡馆：听一场城市的慢雨","沿海公路自驾：从镰仓到伊豆","日本屋久岛：走进千年杉森林"];
const resDur=["12:48","18:40","16:02","20:33","21:17"];
const progress=[.62,.38,.27];
const resKeys=["train","alps","cafe","road","woods"];
const resumeCard=(m)=>{
  const w=m?358:322,h=m?100:250,pw=m?148:w,ph=m?83:181,xx=m?162:0,ty=m?2:189,tw=m?196:w;
  return $fig.component({name:"Mine / Resume / "+(m?"Phone":"Desktop"),x:m?24:410,y:158,width:w,height:h,fills:[]},[
    photo("Resume",0,0,pw,ph),
    box("Duration bg",pw-44,ph-23,38,17,"#000000",4,false,.72),
    txt("Duration","12:48",pw-44,ph-22,38,11,14,{align:"CENTER",color:c.white,latin:true,weight:"Semi Bold"}).textProp("Duration"),
    txt("Title",resTitle[0],xx,ty,tw,m?14:15,20,{lines:m?2:1,weight:"Bold"}).textProp("Title"),
    txt("Progress copy","已观看 62%",xx,m?48:215,tw,12,16,{color:c.muted,weight:"Regular"}).textProp("Progress"),
    box("Progress / Track",xx,m?70:239,tw,4,"#DADAE0",2),
    box("Progress / Fill",xx,m?70:239,tw*.62,4,c.accent,2)
  ]);
};
const resumeM=resumeCard(true),resumeD=resumeCard(false);
newBank.append(creator,listCreator,resumeM,resumeD);
function shell(m,page){
  const dy=page==="Dynamics";
  const kids=[txt("Brand","KiliKili",m?16:32,m?38:18,120,m?20:22,m?24:28,{latin:true,weight:"Bold"})];
  if(m){
    [290,336].forEach((x,i)=>{kids.push(box("Toolbar button",x,32,40,40,c.pressed,12),ico(i===0?"search":"history",x+10,42,20));});
  }else{
    kids.push(box("Search field",510,14,420,36,c.pressed,18),ico("search",525,23,18,c.muted),txt("Search hint","搜索视频、番剧、UP 主或话题",552,22,330,13,20,{color:c.muted,weight:"Regular"}),photo("profile",1372,14,36,36,18));
    if(!dy)kids.push(ico("history",1255,22,20),txt("History","观看历史",1283,22,64,13,20));
  }
  kids.push(txt("Page title",dy?"动态":"我的",m?16:32,m?84:77,160,m?22:24,m?30:32,{weight:"Bold"}));
  if(dy){
    const bx=m?310:1264, by=m?84:16;
    kids.push(ico("bell",m?271:1226,by+7,19),box("Publish",bx,by,64,32,c.accent,12),txt("Publish label","发布",bx,by+6,64,14,20,{color:c.white,align:"CENTER",weight:"Bold"}));
  }
  return kids;
}
function glass(m){
  return $fig.instance(m?"2:44":"2:61",{name:"Liquid Glass / 固定底栏",x:m?24:518,y:m?760:820,constraints:{horizontal:"CENTER",vertical:"MAX"}});
}
const postHeader=(w,key,name,time)=>[
  photo(key,0,0,42,42,21),txt("UP name",name,54,1,w-90,15,20,{weight:"Bold"}),
  txt("Timestamp",time,54,24,w-90,12,16,{color:c.muted,weight:"Regular"}),ico("more",w-18,10,18,c.muted)
];
function feedPost(m,w,kind){
  const pad=m?0:20, inner=w-pad*2, h=kind===0?(m?316:430):(m?235:270);
  const parts=m?[]:[tile(0,0,w,h,16)];
  const k=kind===0?"up0":"up1", name=names[kind], time=kind===0?"2 小时前":"5 小时前";
  const inside=postHeader(inner,k,name,time);
  const copy=kind===0?"把雨夜留给末班车。":"清晨的山谷被薄雾笼罩，走在栈道上，仿佛进入了另一个世界。";
  if(kind===0){
    const ph=m?174:262, coverY=78, middle=coverY+ph/2;
    inside.push(txt("Post text",copy,0,49,inner,14,22,{weight:"Regular"}),photo("trainWide",0,coverY,inner,ph,10));
    inside.push(box("Play bg",inner/2-18,middle-18,36,36,"#08080A",18,false,.6),ico("play",inner/2-9,middle-10,19,c.white),
      box("Duration bg",inner-46,coverY+ph-24,40,18,"#000000",4,false,.72),
      txt("Duration","12:48",inner-46,coverY+ph-22,40,14-3,14,{latin:true,color:c.white,align:"CENTER",weight:"Semi Bold"}),
      txt("Video title",resTitle[0],0,coverY+ph+7,inner,15,22,{weight:"Bold"}));
    ["转发 16","评论 42","点赞 328"].forEach((v,i)=>{
      const x=inner*(i+.5)/3-38, yy=coverY+ph+39;
      inside.push(ico(["share","chat","like"][i],x,yy+1,17,c.muted),txt("Interaction",v,x+22,yy,58,12,20,{color:c.muted,weight:"Regular"}));
    });
  }else{
    const cw=(inner-8)/2, y=m?97:79;
    inside.push(txt("Post text",copy,0,49,inner,14,22,{weight:"Regular",lines:m?2:1}),photo("mount1",0,y,cw,m?102:128,8),photo("mount2",cw+8,y,cw,m?102:128,8));
  }
  parts.push(frm("Post contents",pad,m?0:16,inner,h,inside));
  if(m && kind===0)parts.push(rule(0,h-7,w));
  return frm(kind===0?"Post / 视频":"Post / 图文",0,0,w,h,parts);
}
function dynamics(m){
  const w=m?390:1440,h=m?844:900,l=m?16:32, kids=shell(m,"Dynamics");
  const tabs=m?122:117, y=m?263:175, feedW=m?358:892;
  kids.push(txt("全部 Tab","全部",l,tabs,42,14,20,{color:c.accent,weight:"Bold"}),txt("视频 Tab","视频",l+68,tabs,42,14,20),box("Tab underline",l,tabs+27,34,2,c.accent,1),rule(l,tabs+31,w-2*l));
  if(m){
    const strip=names.map((n,i)=>$fig.instance(creator,{name:"Creator chip / "+i,props:{Name:n}}));
    kids.push($fig.autoLayout({name:"关注 UP 主 / 横向布局",x:l,y:171,width:358,layoutMode:"HORIZONTAL",itemSpacing:9,fills:[]},strip),rule(l,248,358));
  }else{
    const x=948,pw=460;
    kids.push(tile(x,y,pw,356,16),txt("Panel title","关注的 UP 主",x+20,y+16,270,18,24,{weight:"Bold"}),rule(x+20,y+52,pw-40));
    names.slice(0,4).forEach((n,i)=>kids.push($fig.instance(listCreator,{name:"Creator row / "+i,x:x+20,y:y+61+i*68,props:{Name:n,Status:i===2?"更新了视频":"更新了 1 条动态"}})));
    kids.push(tile(x,y+372,pw,156,16));
    ["我的动态","我参与的","动态设置"].forEach((s,i)=>{
      const yy=y+381+i*46;
      kids.push(ico(["history","bookmark","gear"][i],x+20,yy+12,19),txt("Utility",s,x+54,yy+11,206,14,22),ico("chevron",x+420,yy+13,16,c.muted));
      if(i<2)kids.push(rule(x+54,yy+43,pw-76));
    });
  }
  kids.push($fig.autoLayout({name:"动态流 / Auto Layout",x:l,y,width:feedW,layoutMode:"VERTICAL",itemSpacing:m?11:16,fills:[]},[feedPost(m,feedW,0),feedPost(m,feedW,1)]),glass(m));
  return frm("Dynamics / "+(m?"Phone":"Desktop")+" · 动态",m?0:470,2100,w,h,kids,{fills:[solid(c.canvas)],clipsContent:true});
}
function account(m,x,y,w){
  const h=m?126:162, a=m?76:92, ax=m?14:18, ay=(h-a)/2, tx=m?104:125;
  const children=[box("Account / Tint",0,0,w,h,c.tint,16),photo("profile",ax,ay,a,a,a/2),
    txt("Account name","Kakacat",tx,m?24:38,100,20,28,{latin:true,weight:"Bold"}),box("Level badge",tx+91,m?29:43,42,18,"#F0CDDA",9),
    txt("Level","Lv.5",tx+91,m?31:45,42,11,14,{align:"CENTER",color:c.accent,latin:true,weight:"Semi Bold"})];
  ["关注","粉丝","动态"].forEach((v,i)=>{
    children.push(txt("Account count",["128","3,486","327"][i],tx+i*60,m?69:87,54,13,18,{latin:true,weight:"Bold"}),txt("Account count label",v,tx+i*60,m?90:107,54,11,16,{color:c.muted,weight:"Regular"}));
  });
  if(m)children.push(ico("switch",w-70,20,20),ico("gear",w-35,20,20));
  return frm("Account / Personal card",x,y,w,h,children);
}
function capsule(m,x,y,w){
  const h=m?78:62, steps=w/4;
  const keys=["history","bookmark","download","star"], labels=["历史记录","稍后再看","离线缓存","我的收藏"];
  const kids=[tile(0,0,w,h,14)];
  labels.forEach((s,i)=>{
    const q=i*steps,center=q+steps/2;
    kids.push(ico(keys[i],m?center-11:center-55,m?14:20,22),txt("快捷入口 / "+s,s,m?q:center-22,m?44:20,m?steps:90,m?11:14,22,{align:m?"CENTER":"LEFT"}));
    if(!m && i)kids.push(box("Vertical Divider",q,17,1,28,c.line));
  });
  return frm("Mine / Shortcut capsule",x,y,w,h,kids);
}
function settings(m,x,y,w){
  const labels=m?["主题与外观","设置"]:["切换账号","主题与外观","设置"], keys=m?["palette","gear"]:["switch","palette","gear"];
  const rowH=49, h=labels.length*rowH;
  const rows=[tile(0,0,w,h,14)];
  labels.forEach((s,i)=>{
    const yy=i*rowH;
    rows.push(ico(keys[i],16,yy+14,21),txt("Settings entry",s,50,yy+13,w-100,14,22),ico("chevron",w-34,yy+16,17,c.muted));
    if(i<labels.length-1)rows.push(rule(50,yy+rowH,w-68));
  });
  return frm("Mine / Settings",x,y,w,h,rows);
}
function sectionTitle(label,x,y,w){
  return [txt("Section title / "+label,label,x,y,w-68,18,24,{weight:"Bold"}),
    txt("See all","全部",x+w-59,y+2,34,12,20,{color:c.muted,align:"RIGHT"}),ico("chevron",x+w-19,y+5,14,c.muted)];
}
function mine(m){
  const w=m?390:1440,h=m?844:900, kids=shell(m,"Mine");
  const x=m?16:32, ax=x, ay=m?130:137, aw=m?358:352, bx=m?x:408, bw=m?358:1000;
  kids.push(account(m,ax,ay,aw),capsule(m,bx,m?268:ay,bw));
  if(!m)kids.push(box("Account-column separator",395,226,1,540,c.line));
  kids.push(...sectionTitle("继续观看",bx,m?370:229,bw));
  const resume=(i)=>$fig.instance(m?resumeM:resumeD,{name:"Resume / "+i,props:{Title:resTitle[i],Duration:resDur[i],Progress:"已观看 "+Math.round(progress[i]*100)+"%"}});
  const list=Array.from({length:m?2:3},(_,i)=>resume(i));
  kids.push($fig.autoLayout({name:"Continue watching / Auto Layout",x:bx,y:m?404:269,width:bw,layoutMode:m?"VERTICAL":"HORIZONTAL",itemSpacing:m?8:17,fills:[]},list));
  kids.push(settings(m,ax,m?632:319,aw));
  if(!m){
    kids.push(rule(bx,548,bw),...sectionTitle("稍后再看",bx,568,bw));
    [3,4].forEach((i,j)=>{
      const xx=bx+j*508,yy=612,pw=180,ph=102;
      kids.push(photo(resKeys[i],xx,yy,pw,ph,9),box("Duration bg",xx+pw-44,yy+ph-24,38,18,"#000000",4,false,.72),
        txt("Duration",resDur[i],xx+pw-44,yy+ph-22,38,11,14,{latin:true,color:c.white,align:"CENTER",weight:"Semi Bold"}),
        txt("Watch later video title",resTitle[i],xx+196,yy+2,288,15,22,{weight:"Bold",lines:2}),
        txt("Watch later metadata","已添加 "+(j?6:3)+" 天前",xx+196,yy+52,260,12,16,{color:c.muted,weight:"Regular"}));
    });
  }
  kids.push(glass(m));
  return frm("Mine / "+(m?"Phone":"Desktop")+" · 我的",m?0:470,3150,w,h,kids,{fills:[solid(c.canvas)],clipsContent:true});
}
const boards=[dynamics(true),dynamics(false),mine(true),mine(false)];
await $fig.done();
return {boards:boards.map(n=>({id:n.node.id,name:n.node.name,w:n.node.width,h:n.node.height})),components:newBank.node.id};
