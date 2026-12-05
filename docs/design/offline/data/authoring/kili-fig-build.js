const C = {
  light: { canvas:"#F7F7F9", panel:"#FFFFFF", text:"#19191D", muted:"#60606C", line:"#E2E2E8", accent:"#A82050", pale:"#EEEEF2" },
  dark: { canvas:"#111114", panel:"#1B1B20", text:"#F4F4F6", muted:"#AAAAB6", line:"#34343C", accent:"#FF8BAC", pale:"#26262D" }
};
const rgb = hex => ({r:parseInt(hex.slice(1,3),16)/255,g:parseInt(hex.slice(3,5),16)/255,b:parseInt(hex.slice(5,7),16)/255});
const fill = (hex, opacity=1) => ({type:"SOLID",color:rgb(hex),opacity});
const empty = [];
const shape = (name,x,y,width,height,hex,r=0,op=1,extra={}) => $fig.rectangle({name,x,y,width,height,fills:hex?[fill(hex,op)]:empty,cornerRadius:r,...extra});
const frame = (name,x,y,width,height,children=[],extra={}) => $fig.frame({name,x,y,width,height,fills:empty,...extra},children);
const inter = style=>({family:"Inter",style});
const noto = style=>({family:"Noto Sans SC",style:style==="Semi Bold"?"Medium":style});
const styleConf = {
  "Brand / Phone":[20,24,"Bold",true], "Brand / Desktop":[22,28,"Bold",true],
  "Heading / Phone":[20,28,"Bold"], "Heading / Desktop":[24,32,"Bold"],
  "Heading / Section":[16,22,"Medium"], "Title / Card / Phone":[14,20,"Medium"],
  "Title / Card / Desktop":[15,22,"Medium"], "Title / Related":[14,20,"Medium"],
  "Body":[14,22,"Regular"], "Label / Tabs":[14,20,"Medium"], "Label / Desktop Nav":[13,18,"Medium"],
  "Label / Phone Nav":[11,14,"Medium"], "Metadata":[12,16,"Regular"], "Overlay / Numeric":[11,14,"Semi Bold",true]
};
const textStyles = {};
for(const [name,[size,line,weight,latin]] of Object.entries(styleConf)){
  textStyles[name]=$fig.textStyle({name,fontName:latin?inter(weight):noto(weight),fontSize:size,lineHeight:{unit:"PIXELS",value:line}});
}
const text=(name,characters,x,y,width,size,line,hex,weight="Regular",opts={})=>{
  const {align="LEFT",latin=false,style,lines=1}=opts;
  return $fig.text({name,characters,x,y,width,height:line*lines,fontName:latin?inter(weight):noto(weight),fontSize:size,
    lineHeight:{unit:"PIXELS",value:line},textAutoResize:"NONE",textAlignHorizontal:align,textAlignVertical:"CENTER",
    fills:[fill(hex)],...(style?{textStyle:textStyles[style]}:{})});
};
const paths = {
  search:'<circle cx="11" cy="11" r="7"/><path d="m20 20-4-4"/>',
  history:'<path d="M3 12a9 9 0 1 0 3-6.7L3 8m0-5v5h5m4-1v5l3 2"/>',
  home:'<path d="m3 10 9-7 9 7v9a2 2 0 0 1-2 2h-4v-6H9v6H5a2 2 0 0 1-2-2z"/>',
  activity:'<path d="M12 21v-8M12 13C5 13 3 9 3 4c5 0 9 2 9 9Zm0 0c7 0 9-4 9-9-5 0-9 2-9 9Z"/>',
  star:'<path d="m12 3 2.8 5.7 6.2.9-4.5 4.4 1.1 6.2-5.6-3-5.6 3 1.1-6.2L3 9.6l6.2-.9z"/>',
  user:'<circle cx="12" cy="8" r="4"/><path d="M4 21v-2a5 5 0 0 1 5-5h6a5 5 0 0 1 5 5v2z"/>',
  back:'<path d="m12 5-7 7 7 7M5 12h15"/>',
  more:'<circle cx="5" cy="12" r="1"/><circle cx="12" cy="12" r="1"/><circle cx="19" cy="12" r="1"/>',
  pause:'<path d="M9 5H7v14h2zM17 5h-2v14h2z"/>',
  speaker:'<path d="m11 5-6 4H2v6h3l6 4zM15 9a4 4 0 0 1 0 6m3-9a8 8 0 0 1 0 12"/>',
  chat:'<path d="M20 14a3 3 0 0 1-3 3h-4l-4 3v-3H7a3 3 0 0 1-3-3V8a3 3 0 0 1 3-3h10a3 3 0 0 1 3 3zM8 9h8m-8 4h5"/>',
  expand:'<path d="M8 4H4v4m12-4h4v4M4 16v4h4m12-4v4h-4"/>',
  like:'<path d="M7 10 12 3c2 0 3 2 2 5l-.5 2H20a2 2 0 0 1 2 2l-2 7a2 2 0 0 1-2 2H7zM7 10H3v11h4"/>',
  coin:'<circle cx="12" cy="12" r="9"/><path d="m9 7 3 4 3-4m-6 5h6m-6 3h6m-3-4v7"/>',
  share:'<path d="m21 11-7-7v5C7 9 4 13 3 20c3-4 6-6 11-6v5z"/>'
};
const icon=(key,x,y,size,color)=> $fig.svg('<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="'+color+'" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round">'+paths[key]+'</svg>',{name:"Icon / "+key,x,y,width:size,height:size});
const blur=radius=>({type:"BACKGROUND_BLUR",radius,visible:true});
const shadow={type:"DROP_SHADOW",color:{...rgb("#201322"),a:0.18},offset:{x:0,y:8},radius:24,spread:0,visible:true,blendMode:"NORMAL"};
const sheen=(hex,alpha)=>({type:"GRADIENT_LINEAR",gradientTransform:[[0,1,0],[-1,0,1]],gradientStops:[{position:0,color:{...rgb(hex),a:alpha}},{position:1,color:{...rgb(hex),a:0}}]});
const shellStyle=$fig.effectStyle({name:"Material / Liquid Glass / Light",effects:[blur(24),shadow]});
const playerStyle=$fig.effectStyle({name:"Material / Player Glass",effects:[blur(12)]});
const photo=(name,x,y,w,h,r=0)=>shape(name,x,y,w,h,"#30343D",r);
const bank = frame("02 组件与材质",2040,0,1050,630,[],{fills:[fill("#FFFFFF")],cornerRadius:20});
const card = (mobile) => {
  const w=mobile?174:332, h=mobile?98:187, gap=mobile?6:8, line=mobile?20:22;
  const cover=frame("封面与时长",0,0,w,h,[
    photo("Photo",0,0,w,h,mobile?8:10),
    shape("时长背景",w-44,h-24,38,18,"#000000",4,.72),
    text("时长","12:48",w-44,h-22,38,11,14,"#FFFFFF","Semi Bold",{align:"CENTER",latin:true,style:"Overlay / Numeric"}).textProp("Duration")
  ],{cornerRadius:mobile?8:10,clipsContent:true});
  const title = text("标题","雨夜末班车：沿着海岸线回家",0,0,w,mobile?14:15,line,C.light.text,"Medium",{lines:2,style:"Title / Card / "+(mobile?"Phone":"Desktop")}).set({textAlignVertical:"TOP"}).textProp("Title");
  const meta=text("视频信息","夜行档案 · 12.8万播放",0,0,w,12,16,C.light.muted,"Regular",{style:"Metadata"}).textProp("Metadata");
  const info=$fig.autoLayout({name:"标题与元信息",width:w,layoutMode:"VERTICAL",itemSpacing:4},[title,meta]);
  return $fig.component({name:"Media / Video Card / "+(mobile?"Phone":"Desktop"),x:32,y:mobile?95:310,width:w,height:h+gap+line*2+20,layoutMode:"VERTICAL",itemSpacing:gap,fills:empty},[cover,info]);
};
const cardM=card(true),cardD=card(false);
const related=(mobile)=>{
  const w=mobile?358:336, cw=mobile?120:128, h=mobile?68:72, gap=mobile?10:12;
  return $fig.component({name:"Media / Related / "+(mobile?"Phone":"Desktop"),x:mobile?400:400,y:mobile?96:190,width:w,height:h,fills:empty},[
    photo("Related photo",0,0,cw,h,8),
    text("推荐标题","海边小站：镰仓沿线的日常与黄昏",cw+gap,0,w-cw-gap,14,20,C.dark.text,"Medium",{lines:2,style:"Title / Related"}).set({textAlignVertical:"TOP"}).textProp("Title"),
    text("推荐数据","夜行档案 · 28.6万播放",cw+gap,42,w-cw-gap,12,16,C.dark.muted,"Regular",{style:"Metadata"}).textProp("Metadata")
  ]);
};
const relatedM=related(true),relatedD=related(false);
const glass=(mobile)=>{
  const w=mobile?342:404,h=mobile?60:56,itemW=(w-24)/4,itemH=h-12;
  const children=[shape("Shell / Glass tint",0,0,w,h,"#FFFFFF",h/2,.74,{strokes:[fill("#FFFFFF",.72)],strokeWeight:1,strokeAlign:"INSIDE",effects:shellStyle}),
    $fig.rectangle({name:"Shell / Top sheen",x:0,y:0,width:w,height:h/2,cornerRadius:h/2,fills:[sheen("#FFFFFF",.24)]}),
    shape("Selection / Liquid droplet",6,6,itemW,itemH,"#F5D7E3",itemH/2,.92,{strokes:[fill("#FFFFFF",.66)],strokeWeight:1,strokeAlign:"INSIDE"})];
  const names=["首页","动态","收藏","我的"], keys=["home","activity","star","user"];
  names.forEach((name,i)=>{
    const x=6+(itemW+4)*i,color=i===0?C.light.accent:"#44444E", size=mobile?20:18;
    children.push(icon(keys[i],mobile?x+(itemW-size)/2:x+22,mobile?12:19,size,color));
    children.push(text("Navigation / "+name,name,mobile?x:x+46,mobile?34:19,mobile?itemW:36,mobile?11:13,mobile?14:18,color,"Medium",{align:mobile?"CENTER":"LEFT",style:mobile?"Label / Phone Nav":"Label / Desktop Nav"}));
  });
  return $fig.component({name:"Navigation / Liquid Glass / "+(mobile?"Phone":"Desktop"),x:400,y:mobile?305:390,width:w,height:h,fills:empty},children);
};
const navM=glass(true),navD=glass(false);
bank.append(text("组件名称","KiliKili 组件与材质",32,24,440,24,32,C.light.text,"Bold"),cardM,cardD,relatedM,relatedD,navM,navD);
const feedTitles=["雨夜末班车：沿着海岸线回家","阿尔卑斯的日出：云海之上的第一缕光","一把好键盘：从轴体到手感","深夜食堂：在东京街巷吃一碗面","沿海公路自驾：从镰仓到伊豆","雨夜咖啡馆：听一场城市的雨","日本屋久岛：走进千年杉森林","北海道的冬天：在雪国等一班列车","京都的树影与晚风","樱花落进春天里","城市亮灯以后","在有猫的岛上住一天"];
const times=["12:48","18:40","12:06","15:27","20:33","16:02","21:17","19:05","10:25","13:02","11:21","17:36"];
const meta=["夜行档案 · 12.8万播放","山野纪行 · 142万播放","键盘日志 · 98万播放","食行日本 · 320万播放","公路旅行家 · 187万播放","城市切片 · 76万播放","山野纪行 · 128万播放","旅途影像簿 · 30万播放","旅途影像簿 · 26万播放","山野纪行 · 41万播放","城市切片 · 75万播放","旅途影像簿 · 34万播放"];
const relTitles=["海边小站：镰仓沿线的日常与黄昏","雨中的江之岛：海风、灯火与旧时光","末班车的司机：在海岸线上坚守的30年","海岸线的另一端：灯塔、浪声与归途","沿着东海道：从镰仓到伊豆的海景列车"];
const relMeta=["夜行档案 · 28.6万播放","行走日本 · 9.4万播放","城市轨道志 · 7.6万播放","海岛影像 · 8.7万播放","旅途影像簿 · 32.1万播放"];
const brand=(x,y,mobile,color)=>text("KiliKili 字标","KiliKili",x,y,116,mobile?20:22,mobile?24:28,color,"Bold",{latin:true,style:"Brand / "+(mobile?"Phone":"Desktop")});
const home=(m)=>{
  const w=m?390:1440,h=m?844:900, inset=m?16:32, cw=m?174:332,colGap=m?10:16,rowGap=m?16:24,cardH=m?164:259;
  const top = m?28:0,cy=m?76:64;
  const nodes=[brand(inset,top+(m?12:18),m,C.light.text)];
  if(m){
    [290,336].forEach((x,i)=>{nodes.push(shape("顶栏按钮背景",x,top+4,40,40,C.light.pale,12));nodes.push(icon(i===0?"search":"history",x+10,top+14,20,C.light.text));});
  }else{
    nodes.push(shape("搜索框",540,14,360,36,C.light.pale,18));
    nodes.push(icon("search",554,23,18,C.light.muted));
    nodes.push(text("搜索提示","搜索视频、番剧、UP 主或话题",581,22,305,13,20,C.light.muted));
    nodes.push(icon("history",1255,22,20,C.light.text));
    nodes.push(text("观看历史","观看历史",1283,22,64,13,20,C.light.text,"Medium"));
    nodes.push(photo("AvatarPhoto",1372,14,36,36,18));
  }
  ["推荐","热门","追番","直播"].forEach((v,i)=>nodes.push(text("频道 / "+v,v,inset+i*(m?52:56),cy+10,36,14,20,i===0?C.light.accent:C.light.text,"Medium",{style:"Label / Tabs"})));
  nodes.push(shape("频道选中线",inset+4,cy+(m?35:38),m?18:20,2,C.light.accent,1));
  const sequence=m?[0,1,2,3,4,5,9,11]:Array.from({length:12},(_,i)=>i);
  const cols=m?2:4, rows=[];
  for(let i=0;i<sequence.length;i+=cols){
    const row = $fig.autoLayout({name:"推荐行 "+(i/cols+1),layoutMode:"HORIZONTAL",itemSpacing:colGap,fills:empty},sequence.slice(i,i+cols).map(id=>$fig.instance(m?cardM:cardD,{name:"Card / "+id,props:{Title:feedTitles[id],Metadata:meta[id],Duration:times[id]}})));
    rows.push(row);
  }
  nodes.push($fig.autoLayout({name:"推荐流 / Auto Layout",x:inset,y:m?128:120,width:w-inset*2,layoutMode:"VERTICAL",itemSpacing:rowGap,fills:empty},rows));
  nodes.push($fig.instance(m?navM:navD,{name:"Liquid Glass / 固定底栏",x:m?24:518,y:m?760:820,constraints:{horizontal:"CENTER",vertical:"MAX"}}));
  return frame(m?"Home / Phone · 首页推荐":"Home / Desktop · 首页推荐",m?0:470,0,w,h,nodes,{fills:[fill(C.light.canvas)],clipsContent:true});
};
const darkGlass=(name,x,y,w,h)=>shape(name,x,y,w,h,"#140F19",18,.64,{effects:playerStyle,strokes:[fill("#FFFFFF",.18)],strokeWeight:1,strokeAlign:"INSIDE"});
const watch=(m)=>{
  const w=m?390:1440,h=m?844:900,x=m?0:32,y=m?76:80,pw=m?390:1016,ph=m?219:572;
  const top=m?28:0, c=C.dark,white="#FFFFFF";
  const nodes=[icon("back",m?16:32,top+(m?14:22),20,c.text),brand(m?55:72,top+(m?12:18),m,c.text)];
  if(m){ nodes.push(icon("more",349,top+14,20,c.text)); }
  else {
    nodes.push(shape("搜索框",540,14,360,36,c.panel,18,1,{strokes:[fill(c.line)],strokeWeight:1,strokeAlign:"INSIDE"}));
    nodes.push(icon("search",554,23,18,c.muted));nodes.push(text("搜索提示","搜索视频、番剧、UP 主或话题",581,22,305,13,20,c.muted));
    nodes.push(photo("AvatarPhoto",1372,14,36,36,18));
  }
  const inset=m?12:16,gh=m?84:112,toolY=ph-(m?44:48),trackY=toolY-8,trackW=pw-inset*2;
  const video=[photo("Main video photo",0,0,pw,ph,m?0:12),
    $fig.rectangle({name:"控制区渐变",x:0,y:ph-gh,width:pw,height:gh,fills:[{type:"GRADIENT_LINEAR",gradientTransform:[[0,1,0],[-1,0,1]],gradientStops:[{position:0,color:{r:0,g:0,b:0,a:0}},{position:1,color:{r:0,g:0,b:0,a:.72}}]}]}),
    shape("进度 / 总长",inset,trackY,trackW,3,white,1.5,.28),shape("进度 / 已缓冲",inset,trackY,trackW*.53,3,white,1.5,.48),
    shape("进度 / 已播放",inset,trackY,trackW*.289,3,c.accent,1.5),$fig.ellipse({name:"进度滑块",x:inset+trackW*.289-6,y:trackY-4.5,width:12,height:12,fills:[fill(c.accent)]}),
    darkGlass("播放控制 / 玻璃",inset,toolY,72,36),icon("pause",inset+10,toolY+9,18,white),icon("speaker",inset+44,toolY+9,18,white),
    text("进度时间","03:42 / 12:48",inset+83,toolY+11,112,11,14,white,"Semi Bold",{latin:true,style:"Overlay / Numeric"})];
  const rightW=m?76:216, rightX=pw-inset-rightW;
  video.push(darkGlass("附加控制 / 玻璃",rightX,toolY,rightW,36),icon("chat",rightX+10,toolY+9,18,white),icon("expand",pw-inset-27,toolY+9,18,white));
  if(!m){
    video.push(text("弹幕","弹幕",rightX+34,toolY+8,38,12,20,white,"Medium"),text("倍速","倍速",rightX+82,toolY+8,36,12,20,white,"Medium"),text("画质","1080P",rightX+129,toolY+9,42,12,18,white,"Medium",{latin:true}));
  }
  nodes.push(frame("播放器 / 16:9",x,y,pw,ph,video,{cornerRadius:m?0:12,clipsContent:true}));
  const ix=m?16:32, iy=m?307:668, infoW=m?358:1016,titleLine=m?28:32, creatorY=iy+titleLine+32;
  nodes.push(text("视频标题","雨夜末班车：沿着海岸线回家",ix,iy,infoW,m?20:24,titleLine,c.text,"Bold",{style:"Heading / "+(m?"Phone":"Desktop")}),
    text("视频统计","12.8万播放 · 2天前",ix,iy+titleLine+4,190,12,16,c.muted,"Regular",{style:"Metadata"}),
    photo("AvatarPhoto",ix,creatorY+5,m?36:40,m?36:40,20),
    text("UP 主","夜行档案",ix+48,creatorY+5,104,14,20,c.text,"Medium"),
    text("粉丝数","9.6万粉丝",ix+48,creatorY+26,104,12,16,c.muted,"Regular",{style:"Metadata"}));
  const followX=m?ix+infoW-64:ix+143;
  nodes.push(shape("关注按钮",followX,creatorY+8,m?64:72,32,c.accent,16),text("关注","关注",followX,creatorY+14,m?64:72,14,20,"#32101D","Medium",{align:"CENTER"}));
  const actionY=m?creatorY+56:creatorY, actionX=m?ix:ix+infoW-296, actionW=m?89.5:74;
  ["点赞","投币","收藏","分享"].forEach((name,i)=>{
    nodes.push(icon(["like","coin","star","share"][i],actionX+actionW*i+(actionW-20)/2,actionY+8,20,c.text));
    nodes.push(text("互动 / "+name,name,actionX+actionW*i,actionY+30,actionW,12,16,c.muted,"Regular",{align:"CENTER",style:"Metadata"}));
  });
  const tabY=m?actionY+64:creatorY+50;
  nodes.push(shape("详情分隔",ix,tabY,infoW,1,c.line),text("简介 Tab","简介",ix,tabY+9,36,14,20,c.text,"Medium",{style:"Label / Tabs"}),text("评论 Tab",m?"评论 (1468)":"评论",ix+54,tabY+9,124,14,20,c.muted,"Medium",{style:"Label / Tabs"}),shape("简介选中线",ix+3,tabY+35,18,2,c.accent,1));
  const copy=m?"一趟开往城市尽头的末班车。雨夜、海岸线、零散的乘客，和他们各自的归途。":"一趟雨夜的末班车，从镰仓一路开出，沿着海岸线驶向夜色。镜头记录下车站、海风，和那些沿途朴素而动人的瞬间。";
  nodes.push(text("简介",copy,ix,tabY+45,infoW,14,22,c.muted,"Regular",{lines:2,style:"Body"}).set({textAlignVertical:"TOP"}));
  const rx=m?ix:1072,ry=m?tabY+104:80;
  nodes.push(text("接下来播放","接下来播放",rx,ry,236,16,22,c.text,"Medium",{style:"Heading / Section"}));
  for(let i=0;i<(m?2:5);i++){
    nodes.push($fig.instance(m?relatedM:relatedD,{name:"Related / "+i,x:rx,y:ry+34+i*(m?80:84),props:{Title:relTitles[i],Metadata:relMeta[i]}}));
  }
  return frame(m?"Watch / Phone · 视频详情":"Watch / Desktop · 视频详情",m?0:470,1050,w,h,nodes,{fills:[fill(c.canvas)],clipsContent:true});
};
const screens = [home(true),home(false),watch(true),watch(false)];
const spec = frame("03 尺寸、字体与材质",2040,686,1050,630,[
  text("规范标题","KiliKili · Slint 设计交接",32,32,850,24,32,C.light.text,"Bold"),
  text("尺寸规范","手机 390 × 844  ·  桌面 1440 × 900\n首页封面 174 × 98 / 332 × 187\n推荐流左右边距 16 / 32  ·  列距 10 / 16\n播放画面 390 × 219 / 1016 × 572  ·  桌面推荐栏 336\n手机导航 342 × 60、圆角 30  ·  桌面导航 404 × 56、圆角 28",32,92,950,16,34,C.light.text,"Regular",{lines:5}),
  text("字体规范","Noto Sans SC 中文  ·  Inter 品牌与时间码\n视频标题 20 / 28、24 / 32  ·  卡片 14 / 20、15 / 22  ·  元信息 12 / 16",32,288,950,16,34,C.light.text,"Regular",{lines:2}),
  text("材质规范","Liquid Glass  ·  #FFFFFF 74%  ·  背景模糊 24  ·  描边 1\n水滴 #F5D7E3 92%，位置过渡 260 ms  ·  按下高度 92%\n播放器玻璃 #140F19 64%  ·  背景模糊 12  ·  进度轨道高 3",32,396,950,16,34,C.light.text,"Regular",{lines:3})
],{fills:[fill("#FFFFFF")],cornerRadius:20});
await $fig.done();
return {screens:screens.map(n=>({id:n.node.id,name:n.node.name,width:n.node.width,height:n.node.height,children:n.node.children.length})),components:bank.node.id,spec:spec.node.id};
