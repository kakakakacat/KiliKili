# KiliKili UI — Apple-inspired Minimal Glass

**Approved direction:** Apple-inspired minimal transparent glass, selected by the project owner on 2026-12-08. This is an original KiliKili visual language, not an Apple UI clone.

## Visual principles
- Quiet, content-first composition with generous whitespace.
- Translucent floating surfaces, thin bright borders, subtle highlights and restrained shadows.
- Minimal monochrome line icons with consistent stroke and optical alignment.
- Soft neutral backgrounds, near-black primary text and restrained KiliKili pink accent.
- Rounded capsules for navigation and key controls; avoid excessive nested cards.
- Preserve video artwork as the visual focus.

## Navigation and responsive layout
- Mobile: floating Liquid Glass bottom bar; icon above label; safe-area-aware placement.
- Desktop: compact sidebar and adaptive video grid; desktop is art-directed, not a scaled phone layout.
- Keep existing page routes, navigation callbacks and unread indicators.

## Glass material tiers
- High: backdrop blur and subtle highlight only on supported backends and limited surfaces.
- Standard: translucent fill, 1px edge and restrained shadow.
- Lite: static translucent/solid fill and edge; use on weak GPUs and unsupported renderers.
Never continuously blur large scrolling or video surfaces. Preserve a legible opaque fallback.

## Tokens
The initial Slint implementation lives in `app-slint/ui/design.slint`, `theme.slint`, `glass_nav.slint` and shared components. Treat code tokens as the implementation source; this document describes intent, not a duplicate numeric token table. Keep semantic tokens skin-aware and light/dark compatible.

## Animation handoff
Every animation spec must state trigger, from/to state, duration, easing, interruption/cancellation, reduced-motion behavior and fallback. Prefer native Slint transitions:
- navigation selection: short position/color transition with restrained spring-like settling;
- dialog/sheet: opacity + vertical translation, with a non-motion reduced-motion path;
- like/favorite actions: brief scale/opacity feedback, never prolonged looping;
- page transitions: subtle fade/translation; avoid parallax that competes with video.

Durations shown in concept demos are provisional until implemented and reviewed in the actual Slint renderer.

## Scope
Home, player, dynamic, favorites, profile, search, popular, settings, login, all dialogs/sheets/menus, loading/skeleton/empty/error/offline states, guest/authenticated states, mobile/tablet/desktop, light/dark and skins.

## Reference concepts

- [Home and player concept board](references/concepts/home-player.jpg)
- [Dynamic, favorites and profile concept board](references/concepts/dynamic-favorites-profile.jpg)
- 直播 / 直播间 / 分区 / 番剧 / 影视 / 热门（#808）：Claude 画布「KiliKili 直播 / 分区 / 番剧 / 影视 / 热门 · 玻璃化设计稿」，所有者 2026-12-11 批准，直播间改为跟随主题；规格 `specs/tabs-live-808.json`。

These compressed repository previews preserve the selected art direction; consult the original high-resolution conversation attachments when inspecting fine details. Concept images are illustrative, not pixel-perfect golden screenshots. Deterministic reference captures and exact specs must be approved separately before visual-diff acceptance.

## Search module (#831)

仓库所有者于 2026-12-12 确认搜索模块的[浅色](references/concepts/search-831-light.png)、[深色](references/concepts/search-831-dark.png)手机及桌面概念稿。实施规格见 [search-831.json](specs/search-831.json)。概念稿不能作为像素级基准；搜索路由、导航可见性、实际筛选项及即时提交行为以现有实现为准，不新增搜索接口或导航标签。

## Player loading (#836)

仓库所有者于 2026-12-12 在 Claude 画布「KiliKili 播放器加载动画」上选定「光环」：玻璃圆片里一段随皮肤取色的弧线，旋转并伸缩。首次加载带「加载中」，播放中缓冲只出圆片且连续 300 ms 才出。实施规格见 [player-loading-836.json](specs/player-loading-836.json)。弧线已由 #960 换成图标猫头，圆片与出现规则不变。

## Favorites subpages (#838)

仓库所有者于 2026-12-12 确认 Claude 画布「KiliKili 收藏夹子页面 · 玻璃化设计稿（#838）」：收藏夹详情、收藏夹搜索、新建 / 编辑收藏夹、收藏夹排序与收藏内容排序，手机浅 / 深与桌面。实施规格见 [fav-subpages-838.json](specs/fav-subpages-838.json)；设计稿里没做的几处（搜索结果数、字数计数、桌面封面浮层）写在规格的 `deviation` 里。

## Dynamic subpages (#840)

仓库所有者于 2026-12-12 看过 Claude 画布「KiliKili 动态模块子页面 · 玻璃化设计稿（#840）」后说「写代码吧」：动态详情、发布动态、发起投票、直播预约、话题详情、推荐话题、我的动态、专栏详情与文集，手机浅 / 深与桌面。实施规格见 [dyn-subpages-840.json](specs/dyn-subpages-840.json)；引用块去掉左竖条、话题头部用渐变代替底图、底栏改成悬浮胶囊等几处写在规格的 `deviation` 里。

## 消息模块（#847）

所有者于 2026-12-13 确认[消息模块交互稿](references/concepts/messages-847/index.html)。
[重点交互](references/concepts/messages-847/key.png)覆盖会话菜单、免打扰、未读、聊天气泡和输入栏。
[实施规格](specs/messages-847.json)记录双栏出现条件和动态菜单等差异。浏览器概念图仅供设计对照。

## Apple 视频图层（#784）

iOS / macOS 使用系统视频图层时，由 `WindowBacking` 保留窗口底色、只在直角播放区留透明洞。
[实施规格](specs/player-layer-784-apple.json)继承现有控件、圆角和转场；macOS 圆角播放区用共享缓冲，
不改成直角。SSH 环境下无法验证实际窗口合成与动画，按发布验收 SL78–SL81 补验。

Windows / Linux 的 #784 切片只把出帧移到共享 GL 线程，现有播放区、圆角、控件和窗口
样式不变，全程由 Slint 贴图，不使用透明洞；实施规格见
[桌面共享纹理接线](specs/player-thread-784-desktop.json)。实际平台外观按 SL82–SL84 后续验证。

## 启动动画与通用加载（#960）

仓库所有者于 2026-12-16 看过 Claude 画布「KiliKili 启动动画与通用加载动画」后定：启动动画「钻进屏幕」与「躲猫猫」
每次冷启动随机用一种，首屏就绪就提前退场、不必播完；通用加载用「左右张望」；播放器的光环也换成猫头。
实施规格见 [cat-motion-960.json](specs/cat-motion-960.json)，[Slint 软件渲染出图](references/concepts/cat-motion-960.png)
（蓝底代替首页）只供设计对照。猫头用图标本身的颜色，不跟皮肤。


## 设置首批（#985-A）

批准的 [Figma 画布和批注](https://www.figma.com/design/5UkNv8RrfwRdELvVqWtdZ8?node-id=2-792)。覆盖设置首页、分类、搜索与桌面主题模式选择。按原顺序渲染完整设置，示例稿未摆出的账号入口、说明和设置项不删；主题选择沿用原有回调。窄屏选择、关于、导入导出、危险确认及其它独立设置子页保持原样。可机读约束见 [settings-985-a.json](specs/settings-985-a.json)，人工路径见 SL985-A。

## 设置子页与关于（#985-B）

以所有者通过的排版修订稿为准，首版 Figma 不作实现依据。复用 A 的面板、语义色和关于页宽窄分流；独立子页采用有上限的流式列，长正文换行或单独滚动，确认与取消不跟正文滚走。保留入口、写入时机、系统权限、数据和平台能力；不为预览造真实账号或设备功能。便携约束见 [settings-985-b.json](specs/settings-985-b.json)，验收见 SL985-B。

## 直播分区标签排版（#991 首批）

仅重排「全部标签」的目录 / 编辑、常用标签和详情的全屏分区选择：窄屏横滑分组、双列，宽屏左侧分组、按可用宽度增列。每项左侧是 B 站已下发的原色图标，右侧为原名，没图时只显示名称，不补素材。排序和详情顶部子分区仍是原有文字条；不改变取数、编辑规则、路由或直播卡片。尺寸及数据边界见 [live-area-tags-991.json](specs/live-area-tags-991.json)，人工验证见 SL991-A。

## 我的工具页（#986）

所有者于 2026-12-17 批准观看记录及搜索、稍后再看及搜索、我的订阅及合集详情、我的评论的在线概念稿。以同一画布的页眉、窄屏单列／桌面按可用宽度分列、16:10 的媒体与清晰批操作为核心。复用现有主题、后退栈和虚拟列表，不重做「我的」或收藏根页，不把概念稿的合成数据作为生产素材。点击入口仍由现有宿主决定；清空、选中项移除及评论原文删除保持各自范围。可移植规格见 [mine-tools-986.json](specs/mine-tools-986.json)，设备路径见 SL986-A 至 SL986-D。

## 发现频道二级页（#991）

按业主确认的[评审规格](specs/discovery-secondary-991.json)统一发现二级页；直播分区标签名称、顺序、原图及缺图回退仍由 #1011 保持。保留 #808 首页、直播间及 #831 全站搜索。未改变接口、导航、列表槽位或实际系统手势。

### Windows 底部主导航过渡（#1034）

仅 Windows 底栏点击异项时移动并淡入新页，保持导航与覆盖层固定。详细时序见[实施规格](specs/windows-root-tabs-1034.json)。
