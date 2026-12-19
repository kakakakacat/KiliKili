# 本 fork 与上游的分叉面

> **已冻结（2026-12-08，#454）**：本文统计的是本仓库 Flutter 代码树与上游 PiliPlus
> Flutter 代码的分歧。#454 删除 Flutter 后，本仓库已没有可与上游逐文件比较的 Dart 树，
> 这份统计随之失去意义，**不再更新**。数据截至 `v0.1.0` / 删除前；文中的 `lib/...`
> 等路径要用 `git show v0.1.0:<路径>`（或删除前的提交 `030ec0ca1:<路径>`）查看。今后与上游同步只剩「读上游的修复、改到
> Rust 与 Slint」这一种方式，见 RFC-0001 §16.7。

状态：**已实测**（由 git 历史计算，非估计）
日期：2026-11-10
修订：2026-11-11 —— 按 §6 的方法重算。实质改动 15 → **16**（新增
`lib/pages/setting/models/play_settings.dart`，`9d1d5c3c9` 默认开启自动播放），
仅重命名波及 951 → 950，新增文件 167 → **187**（弹幕解码 `9d1d5c3c9`）
修订：2026-11-11（弹幕引擎 issue #42、DmView 字幕、清晰度/音质选择、
字幕格式转换）—— 实质改动 16 → **23**，仅重命名波及 950 → **943**
（`lib/grpc/dm.dart`、`lib/grpc/grpc_req.dart`、
`lib/pages/danmaku/controller.dart`、`lib/pages/video/controller.dart`、
`lib/services/download/download_service.dart`、`lib/utils/video_utils.dart`、
`lib/utils/subtitle_utils.dart` 七个文件从「只有重命名」变成有逻辑改动），
新增文件 187 → **255**。本次数字含**尚未提交**的工作树改动
修订：2026-11-11（业务层 typed 直连：S13 #64、S3 #53、S9 #59、S1 #51、
S15 #66 已合并）—— 实质改动 23 → **90**，仅重命名波及 943 → **845**，
新增文件 255 → **376**，**删除文件 0 → 57**。分叉面的性质从这一轮起变了：
以前是「在上游文件里插开关」，现在是**删上游文件**（见 §4.1 与 §4.2）
修订：2026-11-11（typed 直连第二轮：S10 两批 #73 #83、S11a 第一批 #76
已合并，S11a 第二批为 #86）—— 实质改动 90 → **130**，仅重命名波及
845 → **779**，新增文件 376 → **428**，删除文件 57 → **105**。
「修改」总数随之从 935 降到 909：又有一批上游模型从 M 转成了 D
修订：2026-11-11（S11a 第三批，剩余六条只读，为本次）—— 实质改动
130 → **142**，仅重命名波及 779 → **755**，新增文件 428 → **455**，
删除文件 105 → **121**。`lib/models_new/live/` 累计删到 39 个，超过
pgc 成为删得最多的一块
修订：2026-11-11（typed 直连第三轮：取流 #79，已并入 #87）——
实质改动 142 → **150**，仅重命名波及 755 → **745**，新增文件
455 → **455**（新增与删除各有进出，净持平），删除文件 121 → **124**。
「修改」总数 907 → 895。
修订：2026-11-12（弹幕进度游标 issue #89 为本次）—— 实质改动
150 → **152**，仅重命名波及 745 → **742**，新增文件 455 → **459**，
删除文件 124 → **125**，「修改」总数 895 → **894**。本次数字含**尚未提交**
的工作树改动。
修订：2026-11-12（ADR-013 写操作，纯文档）—— 新增文件 459 → **460**
（`docs/architecture/adr/ADR-013-write-operations.md`），其余不变。
修订：2026-11-12（弹幕屏蔽规则的两个写操作，#66 的尾巴，为本次）——
实质改动 152 → **151**，新增文件 460 → **461**，删除文件 125 → **126**，
「修改」总数 894 → **893**，仅重命名波及不变（742）。**实质改动反而少了
一个**：`lib/http/danmaku_block.dart` 整个删掉，从「修改」转进了「删除」。
这是写操作迁移的常态——它和只读切片一样，迁完就把上游那个文件删了。
修订：2026-11-12（短评五条 #60 + 想听/分组排序 #66，为本次）—— 实质改动
151 → **152**，仅重命名波及 742 → **739**，新增文件 461 → **465**，
删除文件 126 → **128**，「修改」总数 893 → **891**。
删掉 `lib/http/music.dart` 与 `lib/http/pgc.dart` 两个整文件；
`lib/http/follow.dart`、`lib/pages/follow_tag_sort/view.dart`、
`lib/pages/pgc_review/post/view.dart` 三个从「仅重命名」转入「有实质改动」。
修订：2026-11-12（头像主题色边框 #109）——实质改动 152 → **154**，
仅重命名波及 739 → **737**；修改总数仍为 891，新增和删除数不变。
`NetworkImgLayer` 与“我的”页从仅重命名文件转为有实质改动。
修订：2026-11-12（自动播放默认值 #16）——实质改动 154 → **155**，
仅重命名波及 737 → **736**；修改总数仍为 891，新增和删除数不变。
`storage_pref.dart` 从仅重命名转为有实质改动。
修订：2026-11-12（关注/粉丝列表，#66 收尾，为本次）—— 实质改动
154 → **157**，仅重命名波及 737 → **732**，新增文件 465 → **469**，
删除文件 128 → **130**，「修改」总数 891 → **889**。本次数字含**尚未提交**
的工作树改动。`lib/http/{follow,fan}.dart` 两个整文件删掉（从 M 转进 D，
其中 `follow.dart` 上一版刚进「有实质改动」，这一版就删干净了）；
`lib/http/dynamics.dart`、`lib/models/dynamics/up.dart`、
`lib/pages/fan/controller.dart`、`lib/pages/follow/child/child_controller.dart`
四个从「仅重命名」转入「有实质改动」。

修订：2026-11-12（竖版视频封面改大卡片 + 底部叠加文案，issue #108，
为本次）—— 实质改动 154 → **168**，仅重命名波及 737 → **724**，新增文件
465 → **471**，「修改」总数 891 → **892**，删除文件不变（128）。这是
**第一次因为界面改动而扩大分叉面**：以前每一轮都是迁业务逻辑，这一轮动的
是上游的视图层，性质不同，见 §4.4。

修订：2026-11-13（issue #108 横版视频及合集封面统一为大卡片）——
实质改动 168 → **217**，仅重命名波及 724 → **675**；修改的上游文件
仍为 892。新增文件按当前分支重算为 **472**，其中 `lib/common/` 为 3 个。
本轮新增的 49 个实质改动文件集中在搜索、收藏、历史、稍后再看、离线缓存、
动态、播放列表及其共用卡片，见 §4.4。

修订：2026-11-13（合入最新 main，包含关注/粉丝列表 #111）——按 §6 重算：
修改的上游文件 **890**，其中实质改动 **220**、仅重命名 **670**；新增
**476**，删除 **130**。这组数包含两条分支各自的改动，不把同一文件重复计数。

修订：2026-11-13（#108 封面角标等高）——新增一个布局回归测试，新增文件
**476 → 477**；修改的上游文件集合与其分类不变。

修订：2026-11-13（#122 导航玻璃胶囊、#124 封面顶部信息行）——按 §6 对当前
工作树重算：修改的上游文件仍为 **890**，其中实质改动 **220 → 224**、
仅重命名 **670 → 666**；新增文件 **477 → 478**，删除仍为 **130**。
新增实质改动的四个上游文件是 `floating_navigation_bar.dart`、
`pages/main/view.dart`、`models_new/{history,later}/list.dart`。

修订：2026-11-13（#122 Liquid Glass、#105 完整选中态）——继续修改上述导航文件，
并增加一个折射着色器；`pubspec.yaml` 已属实质改动文件，修改文件的分类与数量
不变，新增文件 **478 → 479**，删除文件不变。

修订：2026-11-13（#128 底部导航左右转场）——`lib/pages/main/controller.dart`
从仅重命名变成实质改动；修改的上游文件仍为 **890**，其中实质改动
**224 → 225**、仅重命名 **666 → 665**；新增和删除文件数不变。

修订：2026-11-13（合入自动播放默认值 #16）——按 §6 的分类，
`storage_pref.dart` 从仅重命名转为有实质改动：实质改动 **225 → 226**，
仅重命名 **665 → 664**；修改和删除文件总数不变。合入 ADR-012 #49 后，
新增文件 **479 → 480**（`docs/architecture/adr/ADR-012-grpc-transport.md`）。

前述 #89 修订的差额**不全是那次改动**：上一版是在 #79 的工作树上算的，#90 合进
main 前的最后一个提交（CDN 判据跟着算法搬家）没算进去——它删掉四个 Dart
测试、新增 `bili-core/src/{cdn,playback}.rs` 与 `test/bridge/playback_bridge_test.dart`，
`test/utils/cdn_url_test.dart` 从「修改」转成「删除」。**本次自己只动了三个
数**：新增 +1（`bili-danmaku/src/cursor.rs`），以及
`lib/pages/danmaku/view.dart`、`lib/pages/video/introduction/local/controller.dart`
两个文件从「仅重命名波及」转入「有实质改动」。

取流这一片的分叉面与前几片不同：除了删上游模型，还**把上游文件里的算法
搬空了**。`lib/utils/video_utils.dart` 的 `getCdnUrl`（两条正则 + mcdn /
szbdyd 分支）与 `findTargetVideo` / `findTargetAudio` 的原实现整体移到
`bili-core`，上游文件里只剩转发。同步上游时这几处的冲突**不要照上游解**
——上游改的是实现，我们这边已经没有实现了，要改的是 Rust 侧
（见 RFC §2.3 与 ADR-011 补充十三）。

关联：RFC-0001 §10.1（分支与 upstream 同步）、ADR-011（typed 直连）

RFC §10.1 规定了要固定 `UPSTREAM_COMMIT` 并记录 rebase/merge 策略，但没有
一份「本 fork 到底改了上游哪些文件」的清单。下一次同步上游时，没有这份
清单就只能靠冲突列表现场判断哪些冲突是自己的改动、哪些是误伤。本文补上。

修订：2026-11-13（#106 动态页空态操作）——修改上游的
`lib/common/widgets/loading_widget/http_error.dart`、`lib/pages/dynamics/view.dart`、
`lib/pages/dynamics_tab/view.dart`。按 §6 检查，这三个文件此前都只被重命名提交
`ba430476b` 触及，本次转为实质改动：实质改动 **226 → 229**、
仅重命名 **664 → 661**；修改总数、新增及删除数不变。
本次统一错误态胶囊内的图标与文案，匿名态导航到登录页，登录态刷新动态及 UP 列表。

修订：2026-11-13（#133 gRPC 公共前置）——按 §6 对当前 index 重算：
上游修改文件 **890**，其中实质改动 **230**、仅重命名 **660**；
新增 **510**、删除 **144**。生成器输入快照等另有 10 项重命名，沿用
现有统计口径，不计进 A/D；数字包含当前工作树改动。metadata 编码、帧与传输
迁到 Rust，旧字幕 JSON 桥接/降级及无消费者 metadata 生成文件删除；Device
仍被 dynamic/v2 间接消费，随 S5/S6 的最后消费者迁完再删。

修订：2026-11-13（#141 播放页控制层与标题展开动画）——按 §6 对当前工作树
重算：上游修改文件仍为 **890**，其中实质改动 **230 → 231**、仅重命名
**660 → 659**；新增 **510 → 511**，删除仍为 **144**。
`lib/common/widgets/expandable.dart` 从仅重命名转为有实质改动；
同一次改动还碰了 `lib/plugin/pl_player/view/view.dart`（控制层出现/隐藏
100 → 60ms）与 `lib/pages/video/introduction/ugc/view.dart`（标题旁加三角
指示），这两个已由 §4.1 的 S3 行覆盖，不重复计数。
顺带修正 §5：那张按区域分布的表自 #133 起就没更新，总数还停在 480。

修订：2026-11-13（#143 单击显隐控制层的空等）——按 §6 对当前工作树重算：
上游修改文件 **890 → 891**，其中实质改动 **231 → 232**、仅重命名仍为
**659**；新增 **511**、删除 **144** 不变。`lib/scripts/double_tap_gesture.patch`
此前与上游逐字相同（连包名重命名都没碰到它），本次首次改动，直接进入
「有实质改动」。`lib/plugin/pl_player/view/view.dart` 已由 §4.1 的 S3 行覆盖，
不重复计数。

修订：2026-11-13（S4 视频页写操作 #54，为本次）——按 §6 对当前工作树
重算：上游修改文件仍为 **891**，其中实质改动 **232 → 238**、仅重命名
**659 → 653**；新增 **511 → 521**，删除 **144 → 146**。

六个上游文件从仅重命名转为有实质改动：`lib/pages/article/controller.dart`、
`lib/pages/fav/pgc/controller.dart`、`lib/pages/member/controller.dart`、
`lib/pages/video/reply/widgets/reply_item_grpc.dart`、
`lib/pages/whisper_link_setting/controller.dart`、`lib/utils/request_utils.dart`
——它们都是改调用点，把 `VideoHttp` 的写操作换成 `RustVideoWrite`。另外
十一个被触及的上游文件（`lib/http/video.dart`、`lib/pages/video/**`、
`lib/plugin/pl_player/controller.dart` 等）已由 §4.1 的既有行覆盖，不重复计数。

删除的两个是 `lib/models_new/triple/{ugc,pgc}_triple.dart`——这是**第一次
删掉上游从未被我们改过的文件**：它们此前连包名重命名都没碰到（`fromJson`
里没有 import），既不在「修改」里也不在「仅重命名」里，直接从未触及转进
「删除」。所以本次修改总数一个没动，删除数 +2。

修订：2026-11-14（S5 #55 的动态红点 gRPC 路径）——`lib/grpc/dyn.dart`
从仅包名重命名转为实质改动，`lib/pages/main/controller.dart` 此前已因 #128
列入实质改动。按 §6 对合并后的工作树重算：上游修改文件仍为 **891**，
其中实质改动 **238 → 239**、仅重命名 **653 → 652**；新增文件
**521 → 526**，删除仍为 **146**。

修订：2026-11-14（S5 #55 继续迁点赞列表、点赞与置顶）——
`lib/pages/member_dynamics/controller.dart` 和
`lib/pages/common/dyn/like_list/{controller,view,widgets/item}.dart`
四个文件此前仅被包名重命名提交触及，本次转为实质改动。`lib/http/dynamics.dart`、
`lib/pages/article/controller.dart`、`lib/utils/request_utils.dart` 已在既有实质
改动集合里。按 §6 对本轮工作树核对：上游修改文件仍为 **891**，实质改动
**239 → 243**、仅重命名 **652 → 648**；新增 **526**、删除 **146** 不变。

修订：2026-11-15（S5 #55 预约功能迁 Rust）——动态发布页、预约创建页和动态附加卡片的
三个上游文件从仅重命名转为实质改动；`lib/http/dynamics.dart` 已计入既有实质改动。
移除两个预约响应模型。按 §6 的集合口径，本分支在上次统计基础上实质改动
**243 → 246**、仅重命名 **648 → 645**，修改总数仍为 **891**；新增仍为 **526**，
删除 **146 → 148**。

修订：2026-11-15（S5 #55 投票查看、提交与管理迁 Rust）——动态投票卡片、创建页、
选项编辑页和投票摘要模型四个上游文件转为实质改动；删除关注者投票列表模型。
按 §6 的集合口径，实质改动 **246 → 250**、仅重命名 **645 → 641**，修改总数仍为
**891**；新增仍为 **526**，删除 **148 → 149**。

修订：2026-11-16（#138 首页分类胶囊）——按 §6 检查，
`lib/pages/home/view.dart` 此前仅被重命名提交 `ba430476b` 触及，本次转为
实质改动。同步 main 后按 §6 重算：修改 **890**、实质改动 **253**、
仅重命名 **637**、新增 **527**、删除 **149**；另有 10 项重命名不计入 A/D。
相较同一 main 基线，本切片使实质改动 +1、仅重命名 −1，其余数量不变。
分类增加辅助图标和胶囊背景，选中态跟随现有 TabController，移除底部指示条。
同步上游时保留这层样式与选中态绑定，分类数据和页面切换逻辑仍按上游同步。

修订：2026-11-16（#136 音量竖向胶囊）——修改
`lib/plugin/pl_player/view/view.dart`，该文件此前已被 #79、#141、#143 实质修改，
本次不扩大上游修改文件集合，新增文件 **527 → 529**，并重算 §5 的区域分布。
新增独立展示组件
`lib/plugin/pl_player/widgets/volume_indicator.dart` 与
`test/plugin/pl_player/volume_indicator_test.dart`；手势与音量控制器不变。
同步上游时保留竖向填充展示，只合入控制行为相关的改动。

修订：2026-11-13（#140 短信验证码空白页）——修改上游的
`lib/http/login.dart`、`lib/models/login/captcha_config.dart`、
`lib/pages/login/controller.dart`、`lib/pages/login/geetest/geetest_webview_dialog.dart`；
按 §6 检查，四者此前均只有重命名提交 `ba430476b`，本次各转入实质改动。
新增 `geetest_html.dart` 与其脚本回归测试；原生 iOS 构建补丁保持适用。
本次相对父提交：实质改动 +4、仅重命名 -4、新增 +2，修改及删除总数不变。

修订：2026-11-16（#140 短信登录交互）——`lib/pages/login/view.dart` 此前
仅由包名重命名提交触及，本次转为实质改动；相对本分支上一提交，实质改动
+1、仅重命名 −1，修改总数不变。控制器与 WebView 弹窗已在 #140 修改集合中。
新增验证码输入组件、自适应弹窗外壳及对应 Widget 测试；同步上游时保留焦点、
自动提交防重与自适应约束，验证码请求及签名仍沿用现有实现。

修订：2026-11-16（S14 登录流程迁 Rust，issue #65）——`lib/http/login.dart`
整个删掉，连同它独有的模型 `lib/models_new/login_devices/{data,device}.dart`、
`lib/models/login/captcha_config.dart` 与对应测试
`test/pages/login/geetest/captcha_config_test.dart`。按 §6 分类：
`lib/pages/login_devices/{controller,view}.dart`、`lib/pages/setting/view.dart`
三个此前只被重命名提交 `ba430476b` 触及的文件转为实质改动；四个原在「修改」
里的文件转入「删除」——`login.dart` 与 `captcha_config.dart` 刚被 #140 改成
实质改动，`login_devices/data.dart` 与那个测试则一直是仅重命名；
`login_devices/device.dart` 此前完全未被触及，也直接进入「删除」。

修改 **891 → 887**、实质改动 **258 → 259**、仅重命名 **633 → 628**、
删除 **149 → 154**、新增 **537 → 563**（Rust 侧 5 个模块 + 1 个 golden 测试
+ 16 份 fixture 与快照，Dart 侧 FRB 绑定、取数封装与两个测试各若干）。
`lib/pages/login/controller.dart` 已在 #140 转为实质改动，本次不再重复计入。

这一片的分叉面性质与取流那次相同，但更彻底：**上游文件里不再剩转发**。
登录的签名、RSA 加密、设备号生成、三种状态的判别全部在
`rust/crates/bili-{protocol,domain,api}/src/login*.rs`，宿主侧只剩「把
cookie 存进账号体系」。同步上游时 `lib/http/login.dart` 的任何改动都
**不要照上游解**——那个文件在本 fork 已经不存在，要改的是 Rust 侧
（见 RFC §2.3 与 ADR-011 补充十三）。

修订：2026-11-16（S11b #62，含合入最新 main）——按 §6 对合并后的 index 实测：
修改上游文件 **882**，其中实质改动 **264**、仅重命名 **618**；
新增 **584**、删除 **163**，另有 **10** 项重命名不计入 A/D。
直播 token/历史预取/SC/长连接整体迁入 Rust，旧 TCP、弹幕和 SC 模型、
粉丝勋章兼容层与一次性 parity 删除；聊天、SC、勋章消费者直接使用 typed 数据。
同步上游时将协议/过滤/表情分段改动落在 Rust，宿主仅合布局与交互。
数字包含本次暂存改动，不含被工具自动改写后恢复的编辑器和 macOS 配置。

修订：2026-11-17（S6/S7 #56、#57，合入最新 main 后）——按 §6 对当前
工作树重算：修改上游文件 **824**，其中实质改动 **344**、仅重命名 **480**；
新增 **712**、删除 **271**，另有 **10** 项重命名不计入 A/D。
用户接口、关注分组、历史/稍后再看、空间各列表改为 typed Rust；旧模型与
通过后的一次性 parity 同 PR 删除。动态两条留给 #150，收藏课堂共享模型
仍有生产者，投稿卡片仅保留无解析的视图适配。数字不含工具改写的编辑器配置。

修订：2026-11-18（material_ui 1.11.1 + 上游补丁更新 #168）——按 §6 实测：
修改上游文件 **824 → 834**，其中实质改动 **344 → 354**、仅重命名仍 **480**；
新增 **713**、删除 **271** 不变。新进「修改」桶的 10 个全部来自 cherry-pick
上游 `915276c87 update patches`（`lib/scripts/material/` 下 8 个 patch +
`dyn_tab_bar.dart`）。**这 10 个是上游自己的内容，不是本 fork 的分歧**——
§6 以「最近一次上游合并的 tip」为基准，cherry-pick 进来的上游改动会被记成
我们的改动，下次真正 merge 上游后它们会自动归零。
同日 cherry-pick 的另三个上游 commit（`f61cdab35` `3bfb84e37` `217fb54f5`）
未改变任何数字——那几个文件早已在「修改」桶里。

修订：2026-11-18（S8 收藏夹迁 Rust，issue #58，为本次）——按 §6 对当前
index 实测：修改上游文件 **834 → 815**（19 个从 M 转进 D），其中实质改动
**354 → 378**、仅重命名 **480 → 437**；新增 **713 → 742**，删除
**271 → 302**。
`lib/http/fav.dart` 整个删掉，连同 `lib/models_new/fav/` 全部 20 个、
`lib/models_new/sub/{sub,sub_detail}/` 四个、
`lib/models_new/space/{space_fav,space_cheese}/` 六个模型。
`lib/models_new/fav/fav_detail/cnt_info.dart` **不是删除而是搬家**
（移到 `lib/models_new/media_list/`）：播放列表那一片还在用它，而它原来的
目录整个没了。
`lib/services/rust/sub_compat.dart` 也删了——它的注释里写着「收藏夹那片迁完
`favSeasonList` 的那个 PR 应当连同本文件一起删」，这一刻到了。
新进「有实质改动」桶的 22 个上游文件集中在收藏夹各页（详情、搜索、排序、
创建、面板、四个页签）、订阅与合集详情、个人空间收藏页、追番列表与「我的」。
数字不含工作树里本就改着的三个本机文件（编辑器配置与 macOS 构建配置）。

修订：2026-11-18（登出成功后返回首页，issue #164，为本次）——按 §6 对当前
工作树实测：**四个数一个都没变**。改的 `lib/pages/setting/view.dart` 早在
S14 登录切片（`34a34982b`）就进了「有实质改动」桶，本次只是在同一个文件里
多改几行，既不新增文件也不删文件。修改上游文件仍 **815**，其中实质改动
**378**、仅重命名 **437**；新增 **742**、删除 **302**。
记这一条是为了留下「查过了」这个事实——否则下一个人会以为漏了。

修订：2026-11-18（登录页胶囊按钮，issue #162，为本次）——按 §6 对当前
工作树实测：只动一个数，新增 **742 → 743**
（`lib/common/widgets/capsule_tab.dart`）。改的 `lib/pages/login/view.dart`
早在 #140 就进了「有实质改动」桶，修改上游文件仍 **815**，其中实质改动
**378**、仅重命名 **437**，删除 **302** 不变。

胶囊 Tab 没有就地复用首页那份（#138 写在 `lib/pages/home/view.dart` 里）：
那是上游文件，把它抽成公共组件会让这次界面改动顺带改到一块无关的上游代码，
每次同步都要多解一处冲突。新组件放在 `lib/common/`（本 fork 自己的目录，
不参与上游同步），首页那份等有单子统一时再并过来。这是 §4.4 那类
「界面改动扩大分叉面」里成本最低的一种：**只增不改**。

修订：2026-11-19（S2 评论过滤规则下沉 Rust，issue #52，为本次）——按 §6 对
当前分支实测：修改上游文件仍 **812**，其中实质改动 **378 → 380**、
仅重命名 **434 → 432**，新增 **743 → 750**，删除 **302** 不变。
转入「有实质改动」的两个是 `lib/grpc/reply.dart`（四条过滤规则搬走，
只剩取数与应用判定结果）与 `lib/common/constants.dart`（`goodsUrlPrefix`
随规则搬到 `bili_domain::reply_filter`，上游那一份删掉）。

这一片的分叉面与取流那次同类：**把上游文件里的算法搬空了**，不是插开关。
同步上游时 `lib/grpc/reply.dart` 里涉及过滤判定的冲突**不要照上游解**——
上游改的是实现，我们这边已经没有实现了，要改的是 Rust 侧
（见 §4.1 末尾那三条判据与 ADR-011 补充十三）。

注意本片**只搬了规则**：`ReplyGrpc` 的五条 gRPC 取数、`reply/v1` 的
2 万行 pb 子树与 27 个直接吃 pb 的 UI 文件都还在，属于 #52 的续单。
在那之前 `lib/services/rust/rust_reply_filter.dart` 里有一段
`ReplyInfo` → 规则输入的投影，按 AGENTS.md §2 例外写明了随哪一片删除。

修订：2026-11-19（S2 续单：评论 gRPC 取数与 pb 子树，issue #176，为本次）
——按 §6 对当前分支实测：修改上游文件 **812 → 811**，其中实质改动
**380 → 398**、仅重命名 **432 → 413**，新增 **750 → 758**，删除
**302 → 305**。

**19 个文件从「仅重命名波及」转进「有实质改动」**，是本仓库单次最多的一
批：`lib/pages/{common/reply,video/reply,video/reply_reply,video/reply_new,
video/reply_search_item,main_reply,my_reply,common/dyn,setting/models}` 下
的评论相关文件、`lib/common/widgets/context_menu/reply_menu_helper.dart`
与 `lib/utils/config_archive.dart`。原因是上一片（#52）只搬了规则，这一片
把**取数、消息解码与实体形状**一起换掉了，吃 `ReplyInfo` 的每个文件都要
改。

`lib/grpc/reply.dart` 从「有实质改动」转进「删除」——与取流、收藏那几次
同一个形状：上游文件里的东西搬空之后整个删掉，而不是留一个空壳。另外
删掉 `lib/grpc/bilibili/main/community/reply/v1.pb{,enum}.dart`
（`v1.pbjson.dart` 被 git 判成重命名到 `tool/proto-generator/inputs/`，
因此不计入删除；它作为生成器的输入快照留着，见 ADR-012 决策四 4.3）。

同步上游时这一片的冲突判据与 #52 那条相同，范围扩大到整个评论区：
`lib/grpc/reply.dart` 已经不存在，上游对它的改动**不要照搬**；吃评论
实体的那 28 个 UI 文件里，涉及字段形状的冲突要改的是
`bili_domain::reply_grpc` 与 `bili_api::grpc_reply`，不是 Dart 侧
（§4.1 末尾那三条判据与 ADR-011 补充十三）。

一处**没有**扩大分叉面的地方：共享的 pb 子树
（`dagw/component/avatar`、`pagination`、`account/service`、`vas/garb`、
`app/dynamic/v2`）都还有别的 importer，逐个 `grep -rl` 确认后原样保留。

修订：2026-11-20（S2 续单：正文分词与线程化视图合成，issue #179，为本次）
——按 §6 对当前分支实测：修改上游文件 **811** 不变，其中实质改动 **398**、
仅重命名 **413** 也都不变；新增 **758 → 766**，删除 **305** 不变。

本次碰的四个上游文件（`lib/pages/video/reply/widgets/reply_item_grpc.dart`、
`lib/pages/video/reply_reply/{tree,controller}.dart`、
`lib/pages/setting/models/reply_settings.dart`）在 #176 那一轮**已经**转进
「有实质改动」，所以分类一个没动——这正是连着迁同一片的常态：第一刀把
文件从上游那一侧切下来，后面几刀只是在我们自己这一侧继续削。

新增的 8 个文件全在本 fork 自己的目录里（`rust/crates/bili-domain/` 的两个
模块与两份 golden、两份 fixture，`test/services/rust/` 的两份一次性对照），
不扩大与上游的接触面。

分叉面的**性质**变了一点，值得记一笔：前两片（#52 规则、#176 取数）搬走的
是「上游文件里本来就独立的一段」，这一片搬的是**嵌在 widget 里的算法**——
`_buildMessage` 原本与 `InlineSpan` 的拼装缠在一起，`ReplyTree.build` 原本
与折叠态缠在一起。同步上游时这两处的冲突判据因此更细：上游改的若是**画法**
（颜色、间距、用哪个 widget），照上游解；若是**判定**（哪一段算链接、占位
父评论挂在哪），要改的是 `bili_domain::reply_richtext` /
`bili_domain::reply_thread`，Dart 侧已经没有那段实现了。
修订：2026-11-21（五端发布包签名，#121，为本次）—— 实质改动
354 → **356**，仅重命名波及 480 → **478**，「修改」总数仍为 834；新增文件
713 → **715**（`docs/release/SIGNING.md`、`tool/verify-release-signatures.sh`），
删除文件不变。`.github/workflows/build.yml` 与 `ios.yml` 从「仅包名重命名」
转入有实质改动——前者给四个可复用工作流补 `secrets: inherit`，后者写下
「iOS 侧载没有仓库侧发布身份」这个结论。`linux_x64.yml` / `mac.yml` /
`win_x64.yml` 本来就在实质改动里，这次只是加签名链路，计数不变。

修订：2026-11-22（S12 消息中心与私信设置 #63，为本次）——**重算时发现
§2 那张表已经过时**：它停在 2026-11-18（#58 之后），此后合并的 S2 续单
（#176、#179）、#184、#190 等都没有回填。本次按 §6 的方法整表重算。

合并前的 HEAD（`ceabd1672`）实际是：修改 **811**（仅重命名波及 411 /
有实质改动 400），新增 **840**，删除 **305**——与表里写的 834 / 715 / 271
相差甚远，差值全部来自那几次漏填。

加上本次改动后：修改 811 → **800**，仅重命名波及 411 → **383**，
有实质改动 400 → **417**，新增 840 → **841**，删除 305 → **334**。
本次数字含**尚未提交**的工作树改动。

「修改」又少 11 个、「删除」多 29 个，是迁移的常态：`lib/models_new/msg/**`
与 `lib/models_new/{single_unread,msgfeed_unread}/` 共 29 个上游模型整个删掉，
从 M 转进了 D。`lib/http/msg.dart` **没有**跟着删——它还剩三条不属于消息域
的接口（两条 multipart 上传与一条动态删除），所以仍留在「有实质改动」里。

修订：2026-11-22（S12 gRPC 续单 #63，私信那一半，为本次）——
修改 800 → **799**，仅重命名波及 383 → **371**，有实质改动 417 → **428**，
新增 841 → **875**，删除 334 → **344**。本次数字含**尚未提交**的工作树改动。

修订：2026-11-24（Android CI 签名 #146）——`build.yml` 早在 #121 就属于
「有实质改动」，`android/app/build.gradle.kts` 也早在 #184 属于该类，
本次继续改它们不会让修改类目增加；`ci.yml` 是本 fork 新增的文件。
新增 `tool/android-signing.py` 与签名解析回归测试；本轮按工作树重新统计，
新增文件 **916**，其余数量不变。实测发现 SDK 37 的 `apksigner` 使用按签名
方案命名的输出，校验脚本兼容新旧格式；两个构建入口均运行回归测试。
按 §6 的上游 tip 与当前工作树核对。

新增那 34 个里绝大多数不是手写代码：IM 的 proto 生成产物、三份描述符快照
（`tool/proto-generator/inputs/bilibili/{app/im,im}/**`——Dart 子树删掉之后
生成器要靠它们才跑得起来），以及 golden 的冻结快照。

删除的 10 个是 `lib/grpc/im.dart` 与 `lib/grpc/bilibili/{app/im,im}/**`
三棵 pb 子树，**16.6k 行生成的 Dart**。这是单次迁移删掉的最大一块，但它
在「删除文件数」上只体现为 10——按文件数看不出这一片的分量，按行数才看
得出来。

修订：2026-11-24（Player Port Flutter 适配 #4，已同步 main 的 #146 / #210）——
按 §6 对当前提交整表实测：修改 **787**，其中实质改动 **441**、仅重命名
**346**；新增 **967**、删除 **381**。旧表遗漏的后续切片与 spike 一并重算。
本轮修改播放器控制器、暂停按钮、视频详情、自动跳过和片段预览，位置/状态
消费者统一到 Rust 批准的快照；新增三个 Dart 平台适配模块、Rust 确认状态机、
FRB 导出、两份集成测试与一个运行脚本。同步上游时，平台 API 的变化映射到
media-kit 适配器，时序、错误与资源决策修改 Rust，不恢复旧的 Dart 算法。

修订：2026-11-24（#4 继续实跑）——同一上游 tip 对暂存工作树重算：
修改 **787**（实质 **441**、仅重命名 **346**），新增 **979**、删除 **381**。
新增 12 个文件用于基线、原生契约对照和独立移动/桌面验收宿主；未增加产品
上游文件的分叉面。原生 spike 的 lockfile 同步 main 已引入的 reqwest 功能依赖，
没有升级现有包版本。
修订：2026-11-25（应用图标 #208 与启动图 #14 为本次）——按 §6 的方法对
**main 当前状态**整表重算：修改 **851**（实质 **509**、仅重命名 **342**），
新增 **1009**、删除 **369**。

与上一条比，删除从 381 降到 369 **不是把文件找回来了**——上一条算的是
#4 分支的暂存工作树，里面含尚未合并的删除；这一条只算 main。两者基准不同，
不要当成同一条曲线上的相邻两点。

本轮分叉面多出一个**此前没有的类别：平台打包资源**。在此之前这份文档几乎
全是 Dart 代码与 Rust 新增，图标和启动图一直与上游逐字节相同；#208 换掉五端
启动器图标、#14 续上 `logo_2` 与启动图之后，**62 个上游资源文件**转入「修改」，
另有 3 个新增（`assets/app_icon/`）。清单见 §4.5。这类文件的同步策略和代码
不同：上游再改图标时不要手工合并，重跑生成器即可。

修订：2026-11-25（Android 打开 Impeller #230 为本次）——按 §6 的方法对
分支重算：修改 **851** 不变（实质 **509 → 510**、仅重命名 **342 → 341**），
新增 **1009**、删除 **369** 均不变。只动了一个文件
`android/app/src/main/AndroidManifest.xml`，它从「仅因包名重命名而改动」
转入「有实质改动」——这是**第一个因渲染后端而进入分叉面的 Android 构建
配置文件**，此前这个文件与上游只差包名。同步注意点见 §4.3 对应行。

修订：2026-11-25（登录页整页胶囊化 #236 为本次）——按 §6 重算：
**851 / 341 / 510，新增 1009、删除 369，一个数都没变**。记一笔是为了留下
「查过了」这个事实：`lib/common/widgets/capsule_tab.dart` 删除、
`lib/common/widgets/capsule_segmented_tab_bar.dart` 新增，一进一出抵消；
`lib/pages/login/view.dart` 与 `lib/pages/login/sms_code_field.dart` 分别早在
#140 和 #162 就已在「有实质改动」与「新增」桶里，再改不改变归类。

修订：2026-11-26（#242 预回归的三个 P1：#255、#256、#257 为本次）——
`lib/pages/search_panel/view.dart` 此前只被重命名提交 `ba430476b` 触及，本次转为
实质改动：仅重命名 **340 → 339**、实质改动 **513 → 514**；修改总数、新增与删除不变。
同时改到的 `http_error.dart`（#106）、`search_panel/controller.dart`（S9）、
`reply_reply/{controller,view}.dart`（#176）早已在实质改动桶里，不改变归类。

修订：2026-11-26（「我的」卡片与胶囊融合布局，#262）——
`lib/pages/mine/{view,controller}.dart` 与 `widgets/fav_item.dart` 均已在实质
改动集合内，本轮继续调整不增加上游接触面。新增纯视觉组件、布局/交互测试与
实现计划三个文件；按 §6 对本轮工作树重算，修改 **853**、新增 **1077**、
删除 **369**。工具栏不再使用会整体缩放点击区域的 `PlayerBar`，同步上游时
保留受约束的换行布局、真实无痕选中态和显式主题菜单；收藏路由与取数不变。

修订：2026-11-26（#262 验收：背景延伸至状态栏）——顶部避让从主页面公共
容器移到各页面：只有「我的」背景延伸到状态栏，交互内容仍由内部安全区避让；
其他页面内容起点不变。`lib/common/widgets/main_layout.dart` 此前仅有包名重命名，
本次加入页面顶部避让控件后转为实质改动：修改总数 **854** 不变，
仅重命名 **339 → 338**、实质改动 **515 → 516**，新增 **1077**、删除 **369** 不变。

修订：2026-11-26（#262 验收：工具融入账户卡片）——移除独立顶栏和标题；
工具胶囊在宽度足够时与昵称同行靠右，窄屏、大字号或工具较多时位于头像右侧、
顶部与头像对齐，独立入口保留卡片外的返回按钮。硬币与经验增加各自的图标胶囊，
动态/关注/粉丝以胶囊、箭头和按压反馈表达可点击。继续修改已属实质改动的
`mine/view.dart` 及本 fork 新增的视觉组件/测试，上游分类与文件数量不变。

## 1. 基准

```
UPSTREAM_TIP = 2dd24225b01a4d7b7aab6ac8eb3398c1bf1d0642
  "feat: update offline ugc season info"  2026-11-10
  由合并提交 9756ee5b0 "Merge branch 'bggRGjQaUbCoE:main' into main" 带入
```

**不要用 `docs/m0/BASELINE.md` 里的 `UPSTREAM_COMMIT`（`f52160af0`）来算分叉。**
那是最初的 fork 基线，此后已经合并过一次上游。拿它做 diff 会把上游自己的
后续改动也算成我们的改动——实测会多算出近千个文件。正确基准是**最近一次
上游合并带进来的 tip**，即该合并提交的第二个父节点。

## 2. 数量

| 类别 | 数量 |
| --- | ---: |
| 修改的上游既有文件 | **856** |
| &nbsp;&nbsp;其中：仅因包名重命名而改动 | **313** |
| &nbsp;&nbsp;其中：有实质改动 | **543** |
| 新增文件 | **1245** |
| 删除文件 | **379** |

2026-11-30（#406 分支，基于 main `9aa94752f`）按 §6 整表重算：**856 / 313 / 543 / 1245 / 379**。
同一方法在 `9aa94752f` 上读出 **856 / 316 / 540 / 1239 / 378**——表里原先的 855 / 318 / 537 / 1219
没有回填 #388 / #389 及其间合并的增量。#406 本身：`lib/models/common/account_type.dart` 此前与上游
相同、现转入实质改动（修改 +1）；`lib/utils/accounts.dart`、`lib/pages/setting/models/privacy_settings.dart`
从「仅重命名」转入「实质改动」；删除 `lib/utils/accounts/api_type.dart`（修改 −1、仅重命名 −1、删除 +1）；
新增 6 个（`bili-domain/src/account.rs`、它的 golden 测试与两份 fixture、`bridge_flutter/src/api/account.rs`、
`lib/rust/api/account.dart`），见 §6 后的 #406 一节。

2026-12-04（#563 分支，基于 main `34bf415af`）只记增量、没有整表重算：修改 **−1**、仅重命名 **−1**、实质 0
（`lib/pages/live_room/send_danmaku/view.dart` 此前只被重命名提交触及、现转入实质 +1；`lib/http/live.dart` 整个删掉，
此前已有实质改动，实质 −1、删除 **+1**；其余碰到的 `lib/http/api.dart`、`report.dart`、直播各页控制器与
`header_control.dart` 此前已有实质改动）、新增 **+4**（`bili-api/src/live_write.rs`、`bridge_flutter/src/api/live_write.rs`、
`lib/rust/api/live_write.dart`、`lib/services/rust/rust_live_write.dart`）。

2026-12-01（#461 分支，基于 main `d0de90d61`）只记增量、没有整表重算：修改 **−2**、仅重命名 0、实质 **−2**
（`lib/pages/member_like_arc/{controller,view}.dart` 并进 `member_coin_arc` 后删掉，两者此前已有实质改动；碰到的
`lib/pages/member_home/**`、`lib/pages/member_coin_arc/**` 此前已有实质改动）、新增 **+5**（`app-slint/src/space_home.rs`、
`app-slint/src/space_arc.rs`、`app-slint/ui/space_home.slint` 与两个图标）、删除 **+2**。见 §6 后的 #461 一节。

2026-12-02（#486 分支，基于 main `d3b8d7b66`）只记增量、没有整表重算：修改 **−2**、仅重命名 **−4**、
实质 **+2**（`lib/pages/dynamics/controller.dart`、`lib/pages/dynamics/widgets/up_panel.dart`、
`lib/pages/dynamics_detail/view.dart`、`lib/pages/setting/models/dyn_settings.dart` 此前只被重命名提交触及，本次转入
实质；`lib/http/member.dart`、`lib/models/dynamics/up.dart` 从实质转进删除）、新增 **+9**、删除 **+3**
（另删上游从未改过的 `lib/http/error_msg.dart`）。见 §6 后的 #486 一节。

2026-12-01（#467 分支，基于 main `762059009`）只记增量、没有整表重算：修改 0、仅重命名 0、实质 0
（碰到的 `lib/pages/member/widget/medal_wall.dart`、`lib/pages/member_guard/{controller,view}.dart`、
`lib/pages/member_upower_rank/{controller,view}.dart`、`lib/utils/bili_utils.dart` 此前已有实质改动）、新增 **+4**
（`bili-domain/src/space_rank.rs`、`app-slint/src/space_rank.rs`、`app-slint/src/medal_wall.rs`、`app-slint/ui/space_rank.slint`）、删除 0。

2026-12-01（#462 分支，基于 #461 分支 `ac383134b`）只记增量、没有整表重算：修改 0、仅重命名 0、实质 0
（碰到的 `lib/pages/member_video/widgets/video_card_h_member_video.dart`、`lib/models_new/space/space_archive/item.dart`
此前已有实质改动）、新增 **+3**（`app-slint/src/space_video.rs`、`app-slint/ui/space_video.slint`、
`app-slint/ui/icons/play_circle.svg`）、删除 0。

2026-12-01（#458 分支，基于 main `7a7983008`）只记增量、没有整表重算：修改 0、仅重命名 0、实质 0
（碰到的 `lib/pages/member_profile/view.dart` 此前已有实质改动）、新增 **+9**（`bili-domain/src/profile.rs`、
`bili-api/src/profile.rs`、`bili-api/tests/profile_golden.rs` 与四份 fixture、`bridge_flutter/src/api/profile.rs`、
`lib/rust/api/profile.dart`）、删除 **+2**（`lib/models_new/account_myinfo/data.dart`、
`lib/models/common/member/profile_type.dart`，两者此前与上游相同）。见 §6 后的 #458 一节。

2026-12-01（#457 分支，基于 main `7a7983008`）只记增量、没有整表重算：修改 0、仅重命名 **−2**、
实质 **+2**（`lib/models/common/member/tab_type.dart`、`lib/pages/setting/models/style_settings.dart` 此前只被
重命名提交触及；其余碰到的 `lib/pages/member*` 控制器此前已有实质改动）、新增 **+1**
（`bili-domain/src/space_rules.rs`）、删除 0。见 §6 后的 #457 一节。

2026-12-02（#487 分支，基于 main `d3b8d7b66`）只记增量、没有整表重算：修改 **−5**、仅重命名 **−8**、实质 **+3**
（`lib/models/common/dynamic/article_type.dart` 此前与上游相同、现有实质改动；`lib/pages/article/view.dart`、
`lib/pages/article/widgets/opus_content.dart` 此前只被重命名提交触及；其余碰到的 `lib/http/dynamics.dart`、
`lib/models/dynamics/result.dart`、`lib/pages/article/controller.dart`、`lib/common/constants.dart`、`pubspec.*`
此前已有实质改动）、新增 **+15**（`bili-domain/src/article.rs` 与 `article/html.rs`、`bili-api/src/article.rs`、
`bili-api/tests/article_golden.rs` 与八份 fixture、`bridge_flutter/src/api/article.rs`、`lib/rust/api/article.dart`、
`test/services/rust/article_parity_test.dart`）、删除 **+12**（`article_content_model.dart`、六个 `eva3_*.dart`、
`models_new/article/article_view/` 三个、`pages/article/widgets/{article_ops,html_render}.dart`；其中 6 个此前只被
重命名提交触及、6 个与上游相同）。见 §6 后的 #487 一节。

2026-12-01（#431 分支，叠在 #430 分支上）只记增量、没有整表重算：修改 0、仅重命名 0、实质 0、新增 **+2**
（`app-slint/src/blacklist.rs`、`app-slint/ui/blacklist_page.slint`）、删除 0；没有碰上游文件。见 §6 后的 #431 一节。

2026-12-01（#430 分支，叠在 #429 分支上）只记增量、没有整表重算：修改 0、仅重命名 0、实质 0
（碰到的上游文件 `lib/utils/request_utils.dart` 此前已有实质改动）、新增 **+3**（`app-slint/src/follow_tags.rs`、
`app-slint/ui/follow_tags.slint`、`app-slint/ui/icons/group.svg`）、删除 0。见 §6 后的 #430 一节。

2026-12-01（#429 分支，叠在 #428 分支上）只记增量、没有整表重算：修改 **+1**、实质 **+1**（`lib/models/common/follow_order_type.dart`，此前未改）、
仅重命名 0、新增 **+2**（`app-slint/src/follow.rs`、`app-slint/ui/follow_page.slint`）、删除 0；其余碰到的上游
文件（`lib/utils/bili_utils.dart`、`lib/pages/follow/`、`follow_tag_sort`、`follow_type`）此前都已有实质改动。
见 §6 后的 #429 一节。

2026-12-01（#428 分支，叠在 #427 分支上）只记增量、没有整表重算：修改 0、仅重命名 0、实质 0
（碰到的上游文件 `lib/pages/subscription/controller.dart`、`lib/pages/subscription_detail/controller.dart`
此前都已有实质改动）、新增 **+3**（`app-slint/src/sub.rs`、`app-slint/ui/sub_page.slint`、
`app-slint/ui/icons/delete_outline.svg`）、删除 0，见 §6 后的 #428 一节。

2026-12-01（#426 分支，叠在 #425 分支上）只记增量、没有整表重算：修改 0、仅重命名 0、实质 0
（碰到的宿主文件此前都已有实质改动）、新增 **+2**（`app-slint/src/fav_tabs.rs`、`app-slint/ui/fav_tabs.slint`）、
删除 0，见 §6 后的 #426 一节。

2026-12-01（#425 分支，叠在 #424 分支上）只记增量、没有整表重算：修改 0、仅重命名 0、实质 0
（碰到的宿主文件此前都已有实质改动）、新增 **+3**（`app-slint/src/fav_edit.rs`、`app-slint/ui/fav_edit.slint`、
`app-slint/ui/icons/arrow_up.svg`）、删除 0，见 §6 后的 #425 一节。

2026-12-01（#424 分支，叠在 #423 分支上）只记增量、没有整表重算：修改 0、仅重命名 **−1**、
实质 **+1**（`lib/pages/common/page_order/page_order_mixin.dart` 此前只被重命名提交触及）、新增 **+7**
（`app-slint` 的 `fav.rs` / `fav_detail.rs` / `fav_page.slint` 与四个图标）、删除 0，见 §6 后的 #424 一节。

2026-12-01（#420 分支，基于 main `bd5bf0505`）只记增量、没有整表重算：修改 0、仅重命名 **−1**、
实质 **+1**（`lib/utils/bili_utils.dart` 此前只被重命名提交触及）、新增 **+1**
（`bili-domain/src/mine.rs`）、删除 0，见 §6 后的 #420 一节。

2026-12-01（#386 分支，基于 main `2e232076f`）只记增量、没有整表重算：修改 0、仅重命名 **−2**、
实质 **+2**（`lib/common/widgets/dialog/report.dart`、`lib/pages/dynamics_repost/view.dart` 此前只被重命名
提交触及；`lib/http/reply.dart`、`video.dart`、评论组件与回复页此前已有实质改动）、新增 **+11**
（`bili-domain/src/reply_action.rs`、`bili-api/src/reply_write.rs`、`bridge_flutter/src/api/reply_write.rs`、
`lib/rust/api/reply_write.dart`、`lib/services/rust/rust_reply_write.dart`、`app-slint` 的 `reply_write.rs` /
`reply_write.slint` 与四个图标）、删除 0。

2026-11-30（#389 分支，基于 main `463fac896`）只记增量、没有整表重算：修改 0、仅重命名 0、
实质 0（`lib/pages/video/controller.dart` 与 UGC / PGC 两个简介控制器此前已有实质改动）、新增 **+5**
（`bili-core/src/share_link.rs`、`bridge_flutter/src/api/share_link.rs`、`lib/rust/api/share_link.dart`、
`app-slint/src/share.rs`、`app-slint/ui/icons/timer.svg`）、删除 0，见 §6 后的 #389 一节。

2026-11-30（#388 分支，基于 main `8b94265a6`）只记增量、没有整表重算：修改 **+1**
（`lib/http/sponsor_block_api.dart` 此前与上游相同）、仅重命名 **−2**、实质 **+3**
（`post_segment_model.dart`、`segment_type.dart` 此前只被重命名提交触及）、新增 **+5**
（`bili-domain/src/sponsor_block/submit.rs` 与四个图标）、删除 0，见 §6 后的 #388 一节。

2026-11-30（#387 分支，基于 main `990ebca89`）按 §6 重算：**855 / 318 / 537 / 1219 / 378**。
同一方法在 `990ebca89` 上读出 855 / 319 / 536 / 1210 / 378——上一版记的 320 / 535 / 1190 / 394
已被其间合并的分支带过时（本次只回填，没有逐条追溯）。本分支的增量：
`lib/models/common/sponsor_block/segment_model.dart` 从「仅重命名」转入「实质改动」；新增 9 个
（`bili-domain/src/sponsor_block/skip.rs`、`app-slint` 的 `sponsor.rs` / `toast.rs` /
`sponsor.slint` / `toast.slint` 与四个图标），见 §6 后的 #387 一节。

2026-11-29（#364 分支，基于 #363）新增 Slint 搜索结果页的 UI 与宿主文件各 1 个；
未碰上游既有文件，按 §6 的增量为 **855 / 320 / 535 / 1190 / 394**。综合结果中
赛事 / 活动 / 用户 / 代表作 / 番剧 / 视频的顺序和直播活动 URL 筛选也在
`bili_domain::search::SearchAllResult::ordered_entries`，不由 Slint 再定一次。

2026-11-29（#363 分支，基于 main `549eeff98`）按 §6 重算：**855 / 320 / 535 / 1188 / 394**。
同一方法在 `549eeff98` 与本分支上对比：`lib/pages/search_panel/video/controller.dart` 从
「仅重命名」转入「实质改动」（321 / 534 → 320 / 535，其余七个面板文件此前已是实质改动）；
删除三份此前与上游完全一致的 `lib/models/common/search/{video,user,article}_search_type.dart`
（391 → 394）；新增 4 个（1184 → 1188，见 §6 后的 #363 一节）。

2026-11-29（#361 分支，基于 main `efabb79d8`）按 §6 重算：**855 / 321 / 534 / 1184 / 391**。
同一方法在 `efabb79d8` 上读出 855 / 323 / 532 / **1187** / 390——上一行记的 1178 已经落后：
#358 / #360 新增的 9 个 `app-slint` 文件（`popular.rs`、`popular_page.slint`、四个图标等）
没有回填。#361 本身：`lib/pages/home/controller.dart` 与 `lib/pages/search/view.dart` 从
「仅重命名」转入「实质改动」（323 / 532 → 321 / 534）；删除 `lib/models/search/suggest.dart`
（390 → 391，它此前与上游完全一致）；新增 3 个、删掉 6 个自己加过的文件（1187 → 1184，见 §6 后的 #361 一节）。

2026-11-29（#343 分支，基于 main `d1b799a73`）按 §6 重算：**855 / 323 / 532 / 1178 / 390**。
同一方法在 `d1b799a73` 上读出的正是上一行的 855 / 1173 / 390，#343 只新增 5 个文件
（见 §6 后的 #343 一节），`lib/pages/pgc/controller.dart` 此前已属实质改动，分类不变。

2026-11-29（#340 分支，基于 main `6962951c2`）按 §6 整表重算：**855 / 323 / 532 / 1173 / 390**。
上一行记的 855 / 331 / 524 / 1123 / 389 到这次之前已经落后了：同一方法在
`6962951c2` 上读出 **855 / 325 / 530 / 1167 / 389**——#335 的 `app-slint/`
工程、#336 的推荐切片、#291 的倍速等陆续新增了 44 个文件，#336 自述的「实质 +2」
也没回填到这张表（又一次 §2 末尾说的「漏的是数字」）。#340 本身：
`lib/pages/rank/controller.dart` 与 `view.dart` 从「仅重命名」转入「实质改动」
（325 / 530 → 323 / 532），删除 `lib/models/common/rank_type.dart`（389 → 390；
它此前与上游完全一致，不在修改集合里），新增 6 个（见 §6 后的 #340 一节）。

2026-11-28（#287 合入 main 后重算）：**855 / 331 / 524 / 1123 / 389**。
与上一行记的 1118 的差来自两处，都对得上：#325（#292 动态头像）新增了
`test/common/animated_avatar_decode_test.dart` 与两张 webp fixture 却没改本文
（1118 → 1121），本片再加 `short_tab_indicator.dart` 与它的测试（→ 1123）。
分类里 `vertical_tabs.dart` 从「仅重命名」转入「实质改动」（332 / 523 → 331 / 524），
判据按 §6 第 3 步：此前触及它的非合并提交只有重命名那一个。

**量法一致性**：本表的新增/删除一直是在**不做改名检测**下数的（`--no-renames`）。
开着 git 默认的改名检测会把 16 个文件记成 R，同一棵树读出来是 1107 / 373，
对不上历史行。重算时照 §6 的命令跑并加 `--no-renames`，否则会以为自己算错了。

2026-11-28 按 §6 对 issue #203 工作树实测：相对本片前 `origin/main`
的 854 / 1104 / 384，音频片本身修改少 1、增加 13、删除多 5。删掉的上游文件
为 `lib/grpc/audio.dart`、`lib/grpc/view.dart` 与 listener 三个 pb 生成文件；
前两个原属「仅重命名」。`source_type.dart`、音频视图、动态卡与
`app_scheme.dart` 从「仅重命名」转入实质改动，所以分类从 338 / 516
变为 332 / 521。`iterable_ext.dart` 的 `findTargetMedia` 已无消费者，
随音频路径一并删除。同步上游时这五个被删文件的协议改动应进 Rust，
音频页面的 UI 改动仍按宿主文件核对。随后合入 main 的 #175 / #319，
`lib/scripts/{build,patch}.ps1` 增加实质改动，新增 `pub-cache.ps1`，
故本表最终为 855 / 332 / 523 / 1118 / 389。

其后 #268 删除「显示上次看到位置提示」开关，第一次改动 `lib/utils/storage_key.dart`（此前与上游
完全一致）：修改 853 → 854、实质改动 514 → 515。
本轮 #262 新增三个文件后为 1077；最新 main 合入后的分类为 854 / 339 / 515；状态栏验收修复后为 854 / 338 / 516。
#265 新增 `lib/common/widgets/video_card/cover_zoom.dart`，新增 1077 → 1078，其余不变（见 §4.6）。
下述 1074 是本轮之前的基线。

基线数字为 2026-11-26 在 main `fc92bca4b`（#258、#261 合并后）上按 §6 的重算值：修改 / 新增 / 删除
853 / 1074 / 369 实测。比 #250 分支那次的 853 / 340 / 513 / 1042 / 369：新增多 32 个，全部来自
#249 的真机导航采样（`docs/qa/measurements/nav-127-{anonymous,authenticated}-2026-11-26/`）；
#255–#257 让 `lib/pages/search_panel/view.dart` 从「仅重命名」转入实质改动（340 / 513 →
339 / 514，见文首 2026-11-26 那条修订）；#252、#249、#259 改的都是已在实质改动名单里的文件，
修改数不变。

#250 分支那次的说明：比 #242 那次的
852 / 340 / 512 / 1019 / 369：`android/app/src/main/res/values-v31/styles.xml` 因 Android 12+
启动画面单独配图第一次与上游不同（修改 +1、实质 +1）；新增 +23，其中 22 个来自 #250（各密度
`android12splash.png` 10 个、插件补齐的各密度前景/单色图 9 个、`assets/app_icon/` 的透明源与
启动图源、`tool/app-icon-generate.py`），另 1 个是 #242 那次少算的——按同一方法在 `213084d8c`
上实测已是 1020。

#242 那次的说明（852 / 340 / 512 / 1019 / 369）：比 11-25 的 851 / 341 / 510 / 1009 / 369：
#15 的经典粉色让 `theme_color_type.dart` 第一次与上游不同（修改 +1、实质 +1）；#242 让
`lib/pages/about/view.dart` 从「仅重命名」转入「实质改动」；新增多出的 10 个来自 #239–#241
的 spike 与工具（含 `spikes/slint-mpv/avsync.py`）。

「修改」总数一路下降（935 → 909 → 897 → 891 → 887），部分文件是因迁移被
删除，从 M 转到了 D。#108 的界面改动一度把它顶回 892；合入 #111 的关注/
粉丝切片后是 890，#140 的登录修复使其回到 891，S14 登录切片再删掉四个后
是 887；S11b 后为 882，S6/S7 后为 824；#168 cherry-pick 上游补丁更新后为 834
（那 10 个是上游自己的内容，见顶部 2026-11-18 修订条）。

**这串数字在 2026-11-18 到 2026-11-22 之间断了一次**：S2 续单（#176、#179）、
#184、#190 合并时都没有回填，于是表里停在 834 / 715 / 271，而实际已经走到
811 / 840 / 305。S12（#63）重算时才发现，按 §6 的方法整表重做，现为
800 / 841 / 334，S12 的 gRPC 一半之后是 799 / 875 / 344。断过这一次说明「每次改动同步更新文档」这条约定在合并
密集时最容易漏——漏的不是结论，是**数字**，而数字恰恰是这份文档唯一的内容。

2026-11-23 再次按 §6 整表重算，现为 **787 / 908 / 365**（含 #166 与 S5 续单
第一批 #150 两个分支的工作树改动）。本轮「修改」又少了 12 个、「删除」多了
21 个：专栏信息、文集、话题顶部与搜索、推荐话题、部落气泡六条迁走之后，
`lib/models_new/bubble/`（11 个）、`article/article_info` 与 `article_list`
（6 个）、`dynamic/dyn_topic_top` 与 `dyn_topic_pub_search`（5 个）、
`dynamic/dyn_reaction`（2 个，全仓库零调用点）整目录删除。新增主要是 Rust
侧与 M0 的 spike 代码。

同日再记一次（ADR-015 / #193 的图片上传）：**787 / 915 / 366**。「修改」没
变（`lib/http/msg.dart` 还剩 `removeDynamic`，归 #150，所以它仍是 M 而不是
D），删除多一个（`models_new/upload_bfs/`），新增七个是 Rust 侧的 upload
模块、桥接、ADR-015 与两份测试。

新增来源主要是 Rust 侧的 crate 与测试；删除来源是各切片迁完后删掉的上游模型，
到 S12 为止删得最多的是 `lib/models_new/` 下的 live、pgc 与 msg 三块。

## 3. 包名重命名：分叉面的主体

`ba430476b chore: rename app package identifiers to KiliKili` 把每个 Dart
文件的 `package:PiliPlus/` 改成了 `package:kilikili/`，一次触及 992 个文件。
**当前分叉面里 346 个文件只有这一处差异。**

对同步的影响很具体：上游每改动一个 Dart 文件，我们这边大概率冲突，但
**冲突内容永远是那一行 import**。处理方式是取上游版本后重新套用重命名，
而不是逐个手工合并。值得为此准备一条命令，而不是每次人肉处理。

这也意味着：**冲突数量多不代表分叉深**。真正需要人判断的是下面 §4 的
那些文件，其中大部分又集中在 §4.1 的一类上。

## 4. 有实质改动的上游文件

513 个。业务层 typed 直连迁移集中列在 §4.1，竖版与横版封面卡片改版
见 §4.4，应用图标与启动图见 §4.5，其余改动逐个列在 §4.3。

### 4.1 typed 直连迁移触及的上游文件

ADR-011 决策四定下「迁一条路径就连同 Dart 原实现一起删」之后，分叉面的
形状变了：**不再是在上游文件里插一个 `rust.*` 开关，而是把上游的 `fromJson`
模型与 `lib/http/*.dart` 里的函数删掉，调用点改吃 FRB 的 typed 结构。**

| 切片 | issue / PR | 触及的上游文件 |
| --- | --- | --- |
| S13 SponsorBlock | #64 / #68 | `lib/http/sponsor_block.dart`、`lib/pages/sponsor_block/*` |
| S3 视频页只读 | #53 / #70 #71 | `lib/http/video.dart`、`lib/pages/hot`、`popular_*`、`rank/zone`、`video/{ai_conclusion,note,related,introduction}`、`plugin/pl_player/*`、`lib/models/model_hot_video_item.dart` |
| S9 搜索 | #59 / #72 | `lib/http/search.dart`、`lib/pages/search*`、`lib/pages/search_panel/**`、`lib/models/search/result.dart`、`lib/utils/recommend_filter.dart` |
| S1 评论 REST 只读 | #51 / #75 | `lib/http/reply.dart`、`lib/utils/reply_utils.dart`、`lib/pages/emote/*`、`lib/pages/dynamics/widgets/author_panel.dart`、`lib/pages/common/publish/common_rich_text_pub_page.dart` |
| S15 杂项 | #66 / #77 | `lib/http/{music,danmaku_block}.dart`、`lib/pages/{music,match_info,blacklist,danmaku_block}/**`、`lib/pages/search_panel/all/*`（赛事卡片）、`lib/models/user/danmaku_rule.dart` |
| S10 PGC 第一批 | #60 / #73 | `lib/http/pgc.dart`、`lib/pages/pgc_*`、`lib/pages/fav/pgc/**`、`lib/models/common/pgc_review_type.dart` |
| S10 PGC 第二批（番剧/课堂详情） | #60 / #83 | `lib/http/pgc.dart`、`lib/pages/video/introduction/pgc/**`、`lib/pages/episode_panel/**`；留下单向适配 `lib/services/rust/pgc_detail_compat.dart` |
| S11a 直播第一批（只读七条） | #61 / #76 | `lib/http/live.dart`、`lib/pages/{live,live_area,live_area_detail,live_follow,live_room}/**`、`lib/pages/dynamics/widgets/live_*`、`lib/services/audio_handler.dart` |
| S11a 直播第二批（取流） | #61 / #86 | `lib/http/live.dart`、`lib/pages/live_room/controller.dart`、`lib/utils/video_utils.dart`（`getLiveCdnUrl` 改吃 FRB 的 `LiveCodec`）；留下单向适配 `lib/services/rust/live_playurl_compat.dart` |
| 弹幕屏蔽规则的两个写操作 | #66 #50 / #100 | `lib/pages/danmaku_block/controller.dart`、`lib/pages/video/widgets/header_control.dart`；**删掉 `lib/http/danmaku_block.dart`**。仓库头两条走 Rust 的写操作，形状见 ADR-013 |
| 短评五条写操作 | #60 #50 / 本次 | `lib/pages/pgc_review/**`；**删掉 `lib/http/pgc.dart`**（迁完整个文件只剩这五条） |
| 想听 / 关注分组排序 | #66 #50 / #104 | `lib/pages/music/view.dart`、`lib/pages/follow_tag_sort/view.dart`、`lib/http/follow.dart`（瘦身）；**删掉 `lib/http/music.dart`** |
| S15 关注/粉丝列表（#66 收尾） | #66 / 本次 | `lib/pages/follow/child/child_controller.dart`、`lib/pages/fan/controller.dart`、`lib/http/dynamics.dart`（`followings` 改吃 Rust，同一条接口不留第二份实现）、`lib/models/dynamics/up.dart`；**删掉 `lib/http/{follow,fan}.dart`**；临时单向适配与 `FollowData` 后随 S6/S7 删除 |
| S4 视频页写操作（点赞/点踩/投币/三连/关注/删评论/追番/四条上报/不感兴趣） | #54 #50 / 本次 | `lib/http/video.dart`（瘦身到只剩 `replyAdd` 与四条只读）、`lib/common/widgets/video_popup_menu.dart`、`lib/pages/{article,blacklist,member,fan,whisper_link_setting,live_room,fav/pgc}/controller.dart`、`lib/pages/common/common_intro_controller.dart`、`lib/pages/dynamics/widgets/author_panel.dart`、`lib/pages/video/{controller.dart,introduction/{ugc,pgc}/controller.dart,reply/widgets/reply_item_grpc.dart}`、`lib/plugin/pl_player/controller.dart`、`lib/utils/request_utils.dart`；**删掉 `lib/models_new/triple/{ugc,pgc}_triple.dart`**。`replyAdd` 刻意留在 Dart，理由见 ADR-013 |
| S11a 直播第三批（剩余六条只读） | #61 / #87 | `lib/http/live.dart`、`lib/pages/{live_emote,live_search,live_dm_block}/**`、`lib/pages/live_room/{controller.dart,contribution_rank/**}`、`lib/pages/member/{view.dart,widget/{medal_wall,user_info_card}.dart}`、`lib/pages/common/publish/common_rich_text_pub_page.dart`；留下单向适配 `lib/services/rust/live_rest_compat.dart` |

| S6/S7 用户与空间 | #56 #57 / 本次 | `lib/http/member.dart`、`lib/pages/{member*,history*,later*,follow*,user*,privacy*}/**` 与共享卡片/多选层；**删掉 `lib/http/user.dart`、`lib/grpc/space.dart` 及独有模型**。`memberDynamic` / `dynSearch` 留给 #150；`SpaceArchiveItem` 与 `SpaceWebVideoModel` 仅作界面适配，收藏课堂模型随剩余生产者迁移删除 |
| S2 评论过滤规则 | #52 / 本次 | `lib/grpc/reply.dart`（`needRemoveGrpc` 与三个私有判定搬进 `bili_domain::reply_filter`，只剩取数与应用 mask）、`lib/common/constants.dart`（删 `goodsUrlPrefix`）。**只搬规则**：五条 gRPC取数、`reply/v1` pb 子树与 27 个吃 pb 的 UI 文件留给续单；`lib/services/rust/rust_reply_filter.dart` 里的投影随那一片删除 |

**同步时怎么处理这一类冲突**：上游在这些文件里的改动，多数落在我们已经
删掉的模型或函数上。判据是「这段逻辑现在归谁」——

- 改的是**协议理解**（字段名、取值含义、请求参数）→ 同步到 `rust/crates/
  bili-api` 的对应模块，并重新生成该切片的 golden 快照；
- 改的是**界面措辞或交互**→ 照常同步到 Dart 调用点；
- 改的是**已删除的模型文件**→ 丢弃上游该改动，但要确认它不属于前一类。

不要因为冲突就把上游版本整个取回：那会把已经删掉的 Dart 解析路径重新
引回来，而 Rust 侧的同名路径仍在，变成两份实现并存且只有一份被调用。

### 4.2 删除的上游文件

276 个，与 §2 同口径，按实际路径分类：

| 区域 | 数量 | 内容 |
| --- | ---: | --- |
| `lib/models_new/` | 232 | 空间 60、直播 47、PGC 25、评论 18、视频 13、member 10，及历史、稍后再看、账号与其他已迁模型；包含 triple 两个模型 |
| `lib/models/` | 14 | 旧用户资料/计数及 Hive 适配器、member 资料、登录配置、赛事、弹幕规则与取流模型，分区表 `RankType`（#340），搜索联想词 `SearchSuggestModel`（#361），搜索筛选项三份 `*_search_type.dart`（#363） |
| `lib/http/` | 10 | `black`、`danmaku_block`、`fan`、`follow`、`live`（直播写操作，#563）、`login`、`match`、`music`、`pgc`、`user` |
| `lib/grpc/` | 15 | metadata 生成代码 14 个，以及迁空的 `space.dart` |
| `lib/tcp/` | 1 | 直播弹幕 TCP 宿主实现 |
| `lib/pages/` | 1 | 无消费者的 REST 图文卡片 |
| `test/` | 4 | 旧验证码配置测试与三项已下沉 Rust 的音画质/CDN 测试 |

`lib/models_new/live/live_feed_index/watched_show.dart` 仅剩动态响应生产者，
随 #150 迁移删除；其余已迁的直播模型不再保留。空间课堂模型仍被收藏课堂
生产者消费；无 `fromJson` 的投稿视图适配随共享视频卡片基类删除。

上游若改动这些文件，同步时按 §4.1 的判据处理；**不要恢复文件本身**。

### 4.3 其余有实质改动的上游文件

| 文件 | 改动来源 | 性质 |
| --- | --- | --- |
| `.gitattributes` | `f113d9136` | 补全跨平台换行符规则 |
| `.gitignore` | `6b54c9b01` `dd23f968c` | 忽略 Rust `target/` 等产物 |
| `analysis_options.yaml` | `ee41df52c` | 排除 FRB 生成的 Dart 代码 |
| `README.md` / `README.en.md` | `e0b32bfda` `c7dc17c1a` `f92a9890c` #305 | 改写为面向用户的功能、截图与获取说明；中英文同步维护 |
| `pubspec.yaml` / `pubspec.lock` | `ee41df52c` `57485ede8` #242 | 引入 `flutter_rust_bridge` 与 `rust_builder`；版本名改为 KiliKili 自己的 `0.1.0`（同步上游时**不要**带回上游的 `version:`；`+N` 由 CI 按提交数改写） |
| `lib/pages/about/view.dart`、`lib/common/constants.dart` | #242 | 「关于」页加「基于 PiliPlus」与「开源许可证」两项（只增不改，GPL-3.0 要求注明来源） |
| `lib/main.dart` | `ee41df52c` | 启动时初始化 Rust Core |
| `lib/common/widgets/image/network_img_layer.dart` | #109 | 头像图片与占位图统一绘制主题色圆边框 |
| `lib/pages/mine/view.dart` | #109 | 未登录头像改走共用头像组件，保持边框一致 |
| `lib/common/widgets/floating_navigation_bar.dart`、`lib/pages/main/view.dart` | #122 | 三种首页底栏共用 64px 高度（#248）、图标与文字的可见间距各减半（#259：悬浮底栏在布局代理里让文字上移 5；MD3 底栏 `labelPadding` 改为仅底部 8 并把图标下移 4；经典底栏图标下移 3、整条上移 1.5，组合仍垂直居中）、玻璃背景、胶囊裁切、4px 内容内边距与边缘留白；安全区仅在胶囊外处理，分栏中心对齐选中背景，图标与文字组合居中；保留导航与隐藏行为。玻璃底色的不透明度先在 #122 降到 0.10–0.24，#252 因「太透、文字看不清」提回 0.68–0.78（液态玻璃着色器只折射不模糊，中间区域要靠底色压暗背板）；选中项图标与文字改用主题色（#252，配色在 `lib/utils/theme_utils.dart`） |
| `lib/pages/main/controller.dart` | #128、#127 | 遵循「首页切换页面动画」设置：关闭时底栏与侧栏均直接切换，避免固定 240ms 转场及途经页初始化；开启时仍由 TabBarView 按方向滑动 240ms。同步上游时保留开关语义，不对 PageView 强制加动画 |
| `lib/scripts/patch.ps1` | #175 | pub cache 的位置改为按**宿主系统**判断（`PUB_CACHE` > Windows 的 `%LOCALAPPDATA%\Pub\Cache` > `~/.pub-cache`），不再跟着 `$platform` 走——原来只有 `windows` 那一支读 `LOCALAPPDATA`，于是「在 Windows 上打 Android 包」必然找不到缓存。判断本身在我们自己的 `lib/scripts/pub-cache.ps1` 里，`patch.ps1` 只剩三行引用；这条对所有 Windows 开发者都成立，但**所有者 2026-11-28 决定不提给上游**，分叉面里长期留着这一条 |
| `lib/scripts/double_tap_gesture.patch` | #143 | 给 Flutter SDK 的 `DoubleTapGestureRecognizer` 加一个 `doubleTapTimeout` 参数（默认仍为 `kDoubleTapTimeout`，只有播放器选择性调短）；**改了它就多一个只在打过补丁的 SDK 上才存在的符号**，见 AGENTS §5 |
| `lib/scripts/material/*.patch`（8 个）、`lib/common/widgets/flutter/dyn_tab_bar.dart` | #168 | cherry-pick 上游 `915276c87`，把补丁对齐到 `material_ui` 1.11.x；`tabs.patch` 新引入 `minimumIndicatorWidth`，**又一个只在打过补丁的包里存在的符号**。补丁与 `material_ui` 版本强绑定：1.10.0 上 `scaffold.patch` 打不上，必须连同 `pubspec.lock` 的版本一起动 |
| `lib/common/widgets/expandable.dart` | #141 | 展开/折叠时长 300 → 180ms，抽成共用常量 `kIntroExpandDuration`，并新增标题旁的三角指示 `ExpandIndicator` |
| `lib/http/video.dart` | `f321aea73` `43827d42f` `9385cf06d` 及 S3 | 视频详情与取流接入 Rust（**仍是 JSON 往返 + 开关**，见 #79）；S3 又从中删去了五条只读接口，见 §4.1 |
| `lib/http/search.dart` | `130b9f533`、S9、#361 | S9 之后整条搜索是 typed 直连、**无开关无回退**，见 §4.1；#361 起联想词也迁走，本文件已没有搜索域的函数 |
| `lib/pages/setting/models/play_settings.dart` | `9d1d5c3c9` | 自动播放默认值改为开启（issue #16） |
| `lib/utils/storage_pref.dart` | issue #16 | 未设置时默认开启自动播放，与设置页开关的默认值一致；已保存的选择不变 |
| `lib/pages/danmaku/controller.dart` | 本次（issue #42） | 分段改走 Rust 弹幕引擎（带开关与运行中降级）；原 `handleDanmaku` 的循环原样移入新文件 `lib/pages/danmaku/engine.dart` |
| `lib/grpc/dm.dart` | 本次（issue #42、DmView 字幕） | 新增 `dmSegMobileRaw`（只取回字节交给 Rust）与 `dmViewSubtitles`（字幕解析走 Rust，带开关与回退） |
| `lib/pages/video/controller.dart` | 本次（DmView 字幕） | 取字幕改调 `DmGrpc.dmViewSubtitles` |
| `lib/services/download/download_service.dart` | 本次（DmView 字幕） | 同上 |
| `lib/utils/video_utils.dart` | 本次（清晰度/音质选择） | `findTargetVideo` / `findTargetAudio` 先走 Rust，失败回退原实现 |
| `lib/utils/subtitle_utils.dart` | 本次（字幕转换） | `json2Vtt` / `json2Srt` 的实现移到纯 dart 的 `lib/utils/subtitle_format.dart`，此处只保留委托 |
| `lib/grpc/grpc_req.dart` | issue #42 | 抽出 `_post`，新增 `requestRaw`；`request` 行为不变 |
| `lib/pages/danmaku/view.dart` | 本次（issue #89） | `videoPositionListen` 的 `latestAddedPosition` 换成 Rust 的进度游标（`bili_danmaku::cursor`）；该不该取桶、要不要先清屏都由 Rust 判定 |
| `lib/pages/video/introduction/local/controller.dart` | 本次（issue #89） | 单集列表循环播放改走 `PlPlayerController.seekTo`，不再直接调 `videoPlayerController.seek` |
| `test/utils/accounts/deleted_account_test.dart` | `83244c723` | 适配 CI 上打补丁后的 Flutter |
| `assets/linux/DEBIAN/control` | `5ecebd8f8` 及本次 | 依赖声明改由构建期生成（见 §5） |
| `.github/workflows/linux_x64.yml` | `d9b23ba4e` `45cfe832c` `6d35ee6e9`、#121、#450 | RPM 选包修复、产物体积闸门、依赖自动生成、GPG 签名与校验（#121）；#450 起整条构建换成 Slint 宿主（libmpv 随 AppImage / tar.gz，deb / rpm 声明系统依赖），只保留签名链路与产物命名。**上游若改这个文件，不要同步回 Flutter 的构建步骤** |
| `.github/workflows/mac.yml` | `6d35ee6e9`、#121、#450 | 产物体积闸门、Developer ID 签名与公证（#121）；#450 起换成 Slint 宿主的 .app，libmpv 框架随包，dmg 改用 hdiutil 打；#967 起不再合成通用二进制，按芯片出 arm64 / x86_64 两个 dmg。同上，不同步回 Flutter 步骤 |
| `.github/workflows/win_x64.yml` | `6d35ee6e9`、#121、#450 | 产物体积闸门、signtool 代码签名（#121）；#450 起换成 Slint 宿主，Inno Setup 脚本移到 `app-slint/packaging/windows/`，不再经 fastforge。同上，不同步回 Flutter 步骤 |
| `.github/workflows/build.yml` | #121、#146、#448 | 四个可复用工作流补 `secrets: inherit`；Android 验证包与正式包使用独立证书，缺密钥或指纹不符即失败，防止产出临时 debug 签名的 Release；#448 的 `android` job 改为调 `app-slint-android.yml`（Slint 包，只出 arm64-v8a），Flutter 的 Android 打包与 `build_android_slint` 输入删除 |
| `android/app/build.gradle.kts` | #184、#146 | NDK 版本固定；无签名配置的正式 Android release 在 `preReleaseBuild` 失败，普通 debug 开发不受影响；`.dev` 验证包允许本地 debug 回退 |
| `.github/workflows/ios.yml` | #121、#449 | 保留侧载未签名分发规则；#449 将 Flutter 构建替换为 Slint Rust staticlib + Xcode 打包。该文件此前已归入实质改动，分类数量不变 |
| `lib/pages/login/view.dart` | #140、#162、#236 | 短信登录交互修复（#140）之后，界面整页改胶囊：顶部登录方式是一条**分段胶囊**（`CapsuleSegmentedTabBar`，四格等分、选中块滑动，窄屏丢图标保文字），五个输入栏是填充 + 全圆角（多行的 Cookie 用 24 圆角），主操作是整行 56 高胶囊。**上游若改这个文件，照常同步里面的逻辑与字段，但不要把布局与装饰同步回来**——那一层这边已经整个换掉，判据同 §4.4 |
| `android/app/src/main/AndroidManifest.xml` | 本次（#230） | `io.flutter.embedding.android.EnableImpeller` 由 `false` 改为 `true`。该 opt-out 是 2024 年底随上游带进来的，Flutter 3.47 已把它标为 deprecated；关着它时 `ImageFilter.isShaderFilterSupported` 为 false，玻璃导航栏的折射 shader 根本不会运行，Android 只能退到 `ImageFilter.blur`——这就是 iOS 透明、Android 像高斯模糊的全部原因。**上游若再改这一段，不要跟着关回去**；上游自己迟早会删掉这个 meta-data，届时整行一并删除即可，默认就是开 |
| `lib/pages/rcmd/{controller,view}.dart`、`lib/pages/setting/models/recommend_settings.dart`、`lib/utils/storage_{key,pref}.dart` | #108、#263、#268 | #268：删掉「上次看到这里，点击刷新」提示卡与「显示上次看到位置提示」开关（`savedRcmdTip`、`lastRefreshAt` 全部移除），「保留上次内容」时新旧内容直接相接；**上游若改这几处，不要把提示卡与开关同步回来**。#263：首屏铺满：页面用网格自身的 `getLayout` 按视口尺寸算一屏容量（外层 `LayoutBuilder`，只在尺寸、dpi、列宽变化时重算），控制器在刷新后不足容量就续拉，最多 3 次；骨架数同容量。**「续拉阈值与次数」按 AGENTS §2 属于应在 Rust 的策略，留在宿主是因为推荐流未迁，随推荐切片迁移时改为 Rust 接口参数并删掉这段** |
| `lib/common/widgets/loading_widget/http_error.dart` | #106、#255 | 错误态胶囊（#106）；屏高 < 580 时缩小插图与上下边距，避免文案与重试按钮落到首页悬浮底栏下面，常规手机保持上游尺寸 |
| `lib/pages/video/reply_reply/{controller,view}.dart` | #176、#256 | 线程化进度条只在拉取期间显示（新增 `fetchingTree`），上游让它常驻，未拉取时是一根来历不明的主题色条。**同步上游时保留这个开关** |
| `lib/pages/search_panel/{controller,view}.dart` | S9、#257 | 搜索面板加页脚：加载更多失败时显示原因并可点重试，到底时显示「没有更多了」。刻意没改 `CommonListController`——几十个列表共用，改它的上游冲突面太大 |

`lib/plugin/pl_player/controller.dart` 不在这张表里，它已经由 §4.1 的 S3 一行
覆盖；issue #89 又给它加了 seek 代际 `_seekEpoch`，这里不重复计数。那条代际
带来一个**跨文件的约束**：所有跳转都必须走 `seekTo`，绕过去的跳转不会自增
代际，弹幕会把它当成回跳而整段不再显示。同步上游时若引入新的
`videoPlayerController.seek(...)` 调用点，要一并改掉。

`.github/workflows/build.yml` 与 `ios.yml` 在 #121 之前只有包名重命名，
现已进入上表。

修订：2026-11-27（#295 标题与 UP 名移到封面下方）——本轮触及的上游文件
在此之前都已属于「实质改动」（逐个对照上游 tip 核过），修改 / 新增 / 删除
三个数都不变；表格与说明按新布局改写，见 §4.4。

修订：2026-11-28（#175 pub cache 按宿主系统判断）——`lib/scripts/patch.ps1`
此前与上游逐字相同（连包名重命名都没碰到它），本次首次改动，直接进入
「有实质改动」：修改 **854 → 855**、实质改动 **516 → 517**，仅重命名仍为 **338**；
新增 **1078 → 1079**（`lib/scripts/pub-cache.ps1`），删除 **369** 不变。
`tool/prepare-build.sh` 是我们自己的文件，不计进上游分叉面。

修订：2026-12-06（#450 桌面三端打包换成 Slint）——`linux_x64.yml` / `mac.yml` /
`win_x64.yml` 本来就在实质改动里，计数不变；`distribute_options.yaml`（fastforge
的配置，此前与上游逐字相同）随 fastforge 一起不再使用而删除：**删除 +1**，
其余不变。`windows/packaging/exe/` 与 `assets/linux/DEBIAN/` 这两处 Flutter 打包
素材原样留着（v0.1.0 应急分支用 tag 里那份，不依赖 main），随 #454 一起删；
Slint 用的副本在 `app-slint/packaging/`，是我们自己的文件。

修订：2026-12-07（#448 第三段）——`build.yml` 本来就在实质改动里，加 Slint
Android 的 job 后计数不变。

### 4.4 封面卡片改版触及的上游文件

issue #108 把视频封面从「顶部封面图 + 底部独立文案区」改成
「整张封面 + 底部叠加文案」，遮罩配色由 `bili_core::cover_scrim` 按封面
取色算出。搜索结果、收藏、历史、稍后再看等原先的横向图文行也使用
同一组件；格子改为按封面比例排布。离线缓存优先从本地封面文件取色，
断网时文案仍与实际显示的封面匹配。

#295 又把「UP 名 + 标题」挪回封面**下方**（叠在封面上会挡住封面底部的
内容）：两者排成同一段文字，最多两行；发布日期和操作按钮在卡片右下角。
封面底部只剩一条矮遮罩，放分区、在线人数、简介这类辅助信息，没有就不画。
格子因此变回「封面 16:10 + 文字区」，与上游的思路相近，但结构仍是
`CoverScrimCard`，不是上游的那棵树。

| 文件 | 性质 |
| --- | --- |
| `lib/common/widgets/video_card/video_card_v.dart` | 首页推荐卡，改用新的 `CoverScrimCard` |
| `lib/common/style.dart` | 新增 `coverCardRatio`（封面比例，#295 起为 16:10）与 `coverCardRadius`（14）两个常量 |
| `lib/common/widgets/video_popup_menu.dart` | #108 曾加 `onCover`（白色图标 + 阴影），#295 按钮移出封面后删掉，回到上游写法 |
| `lib/common/skeleton/video_card_v.dart` | 骨架与卡片同构：封面块 + 下方两条文字占位，否则加载完会重排 |
| `lib/pages/{rcmd,live,live_follow,live_search,live_area_detail,search_panel/live,pgc,pgc_index,member_pgc,member_coin_arc,member_like_arc,member_home}/**` | 卡片本体改用 `CoverScrimCard`；grid delegate 按「封面比例 + `CoverScrimCard.textExtent`」切格子 |
| `lib/common/widgets/video_card/video_card_h.dart`、`lib/utils/grid.dart` | 横版视频卡改用共用卡片；`Grid.coverCardDelegate` 统一给搜索、热门、相关视频等格子加上文字区高度 |
| `lib/pages/{search_panel,member_search,video/reply_search_item,history,history_search,later,later_search,fav_detail,fav_search,fav_sort,fav,member_video,member_video_web,member_favorite,member_season_series,member_cheese,music,subscription,subscription_detail,download}/**` | 视频、番剧、课程、收藏夹与离线缓存原有横向图文行改为整张封面卡；保留选择、进度、菜单与跳转入口 |
| `lib/pages/{dynamics,video/medialist}/**`、`lib/services/rust/rust_cover_scrim.dart` | 动态与播放列表共用遮罩；离线文件经同一 Rust 算法取色 |

卡片上的信息分三层，改哪一层决定了去哪里改：**封面下方**是「UP 名 + 标题」
与右下角的日期、按钮，在卡片底色上（#295）；UP 名是排在标题最前面的
主题色底白字胶囊（`WidgetSpan`，按行切分时按量好的尺寸占位）；**底部遮罩**只放
辅助信息，颜色由 `cover_scrim` 保证对比度（#108 时 UP 名药丸的配色也在
Rust 里算，#295 随药丸一起删掉）；**封面顶部**的视频播放量、
弹幕数和时长共用紧贴边缘的单行深色渐变层（#124），与底部遮罩的 Rust
对比度保证分开。历史与稍后再看的徽标随之下移，避免压住信息行；直播围观数在封面左上角，
只有图标和白字、不带底色。`CoverScrimCard` 自带的阴影与 14px 圆角是**有意偏离
全局 `cardTheme`** 的（那边 `shadowColor` 是透明），理由写在该类的
`elevation` 字段注释上。

**同步时怎么处理这一类冲突**：上游若改这些文件里的**信息**（多了一个角标、
换了一个字段），照常同步到新的卡片结构里；若改的是**布局**（padding、
Column 顺序、文字层级），丢弃——那一层我们已经整个换掉了。遮罩的取色与
对比度在 Rust，上游不会有对应改动。

这一类与 §4.1 的区别值得记一笔：§4.1 是把业务逻辑搬出宿主，分叉面是
「上游文件变空」；这里是**纯视图层改动**，上游文件还在、还是 Widget 树，
只是树形不同。所以它不适用 §4.1 的「协议改动同步到 bili-api」判据。

### 默认主题色（#15）

`lib/models/common/theme/theme_color_type.dart` 的粉色改为经典粉 `#FB7299`，
`lib/utils/storage_pref.dart` 的默认色板索引改为 1，动态取色默认关闭。
亮色、暗色与纯黑主题继续使用现有种子配色生成方式。

刻意保留色板顺序：索引 0 仍是原绿色，已保存的颜色、动态取色开关与自定义
ARGB 值继续生效；没有保存过相关选项的用户使用新的默认值。同步上游时保留
这两个默认值与经典粉色值，不要因上游调整色板而重排持久化索引。

按 §6 检查这两个文件：`storage_pref.dart` 已有 fork 实质改动，色板文件此前
与上游一致，本次新增一个实质改动文件，不增加文件总数。

### 4.5 应用图标与启动图（#208、#14、#250）

#250（2026-11-26）把各端图标从深蓝底改成白底，并给 Android 12+ 启动画面单独
配了透明底标记——此前那一段没配 `image`，系统拿带深蓝背景层的启动器图标画在
白底启动画面上。上游文件里因此多了 `values-v31/styles.xml` 一个（修改 +1）。

上游资源文件全部由生成器产出，**没有一处是手改的**：

| 位置 | 个数 | 产出方式 |
|---|---:|---|
| `android/app/src/main/res/`（mipmap、drawable、`values*/colors.xml`、`values*/styles.xml`） | 22 | `flutter_launcher_icons` + `flutter_native_splash` |
| `ios/Runner/Assets.xcassets/`（AppIcon 20 张、LaunchImage/LaunchBackground 8 张） | 28 | 同上 |
| `macos/Runner/Assets.xcassets/AppIcon.appiconset/` | 7 | `flutter_launcher_icons` |
| `windows/runner/resources/app_icon.ico` | 1 | `tool/app-icon-generate.py` |
| `assets/images/logo/`（`logo.png`、`desktop/logo_large.png`、`ico/app_icon.ico`） | 3 | `tool/app-icon-generate.py` |
| `assets/images/logo/logo_2.png` | 1 | 源图（单色遮罩，见下） |

**唯一的源是 `assets/app_icon/source_transparent.png`**（1024²，透明底粉色标记，
#250 从旧深色图标按「粉 × α + 深蓝 × (1-α)」反解出来，抗锯齿边缘保留）。
`assets/app_icon/{icon,macos,splash_android12}.png` 与上表里插件不管的 Windows
ico、托盘图、Linux 图标都由 `tool/app-icon-generate.py generate` 从它生成；
`android_foreground.png` 本来就是透明底，直接作为自适应图标前景。iOS 不接受带
alpha 的图标，所以 `icon.png` 必须是不透明白底。

**同步策略与代码相反：上游再动图标或启动图时不要合并它们的改动，直接取我们
这边的版本，或者改完源图依次重跑**：

```sh
python3 tool/app-icon-generate.py generate   # 需要 Pillow + numpy
dart run flutter_launcher_icons
dart run flutter_native_splash:create
```

两处容易踩的地方：

- `logo_2.png` **不是普通图片，是单色遮罩**。`up_panel.dart` 与
  `save_panel/view.dart` 都用 `Image.asset(..., color: ...)` 显示它，整张图会被
  染成一种颜色。换图必须保持透明底、单色、内部无填充，否则会糊成一个色块。
  它在 UP 面板里只有 38px，标记占画布的比例要按那个尺寸确认可读，不能只看
  512px 的原图。
- `flutter_native_splash:create` 每次都会把 `styles.xml` 里 `statusBarColor`
  挪位置并删掉一个空行。那是生成器的固定行为，**不要还原**——还原了下次再生成
  又会变回去，白白制造一轮 diff。

### 4.6 封面放大转场（#265）

从任意封面卡片（`CoverScrimCard`：首页推荐、热门、搜索、动态、UP 空间、
历史、稍后再看、收藏、相关推荐等）点进播放页时，封面从卡片位置放大到播放器
位置，播放页其余内容在转场后段淡入并微微上移；返回时内容先淡出、播放器缩回
卡片。卡片上的封面和进播放页传的封面地址对不上时（例如番剧卡片是季度封面、
进的是单集）不放大，照常切页。「页面过渡动画」设为 `noTransition` 时也直接切页。

实现全在新增的 `lib/common/widgets/video_card/cover_zoom.dart`：卡片封面外包
`Hero`，点下去（指针抬起）时记成「刚点的那张」，`toVideoPage` 按封面地址
认领（4 秒内有效），所以各入口不用单独传参；播放页播放器区域放同 tag 的 `CoverZoomHold`，
视频首帧画出之前一直盖着封面；路由换成 `CoverZoomPageRoute`（`GetPageRoute`
的子类，只换 `buildTransitions`，外层仍套全局转场以保留 secondary 动画与
iOS 边缘返回）。飞行和落地用的都是卡片上那张已解码的图，不重新加载。

| 文件 | 改动 |
| --- | --- |
| `lib/utils/page_utils.dart` | `toVideoPage` 认领刚点的封面，认领到时改推 `CoverZoomPageRoute`，路由名仍是 `/videoV` |
| `lib/pages/video/view.dart` | `videoPlayer` 的 Stack 里加 `CoverZoomHold`（只在认领到封面进来时） |

**同步时**：上游改 `toVideoPage` 的参数或 `videoPlayer` 的层次，照常同步，
保留认领封面的那一段和那一层 `CoverZoomHold`；上游若给播放页换了路由或
转场写法，要确认 `/videoV` 仍能被 `CoverZoomPageRoute` 推起来
（`Get.arguments` 依赖 `RouteSettings.arguments`）。

### 同步时的注意点

- `lib/http/video.dart` 与 `lib/http/search.dart` 是**上游高频改动区**，
  同时又是 Rust 取数路径的接入点。上游在这两个文件里的改动必须同步到
  Rust 侧：取流那条还是 JSON 往返，错配会被 shadow 比对发现（RFC §16.7）；
  **搜索与其余 typed 直连的路径没有 shadow 这层网**——对照只剩冻结的
  golden 快照，所以同步协议改动时必须同时更新 fixture 并重新生成快照，
  否则差异要到真机上才暴露。
- `pubspec.lock` 冲突时不要手工编辑，重新解析并核对 4 个 Git 依赖的
  revision 是否仍与 `docs/m0/BASELINE.md` §4.1 记录的一致。
- 三个 workflow 的改动都是**产物正确性**相关，不是风格调整，不要因为
  冲突就回退成上游版本。

## 5. 新增文件

1078 个，不与上游冲突，按区域分布：

| 区域 | 文件数 | 内容 |
| --- | ---: | --- |
| `rust/` | 591 | Rust workspace：7 个 crate、golden fixture 与快照 |
| `rust_builder/` | 46 | cargokit，把 Rust 接入 Flutter 各端构建 |
| `lib/services/` | 48 | typed 取数封装、会话寿命与传输适配 |
| `test/` | 55 | parity、单元与真实桥接集成测试 |
| `lib/rust/` | 40 | FRB 生成的 Dart 绑定 |
| `tool/` | 44 | 构建、生成、签名校验与运行时验证脚本 |
| `docs/` | 90 | RFC、ADR、M0 记录、QA 与实施计划 |
| `spikes/` | 105 | 原生播放器与平台集成实验台 |
| `shaders/` | 1 | Liquid Glass 背板折射着色器 |
| `lib/common/` | 6 | 共用视图与交互组件（含 #265 的封面放大转场） |
| `lib/pages/` | 8 | 弹幕引擎、验证码、SC 展示和页面辅助 |
| `lib/plugin/` | 4 | 音量指示组件、Player Port 平台适配与观察端 |
| `lib/utils/` | 2 | 字幕格式转换 |
| 其他 | 38 | workflow、平台集成、发布资源与仓库配置 |

`rust/` 的增量主要是 fixture 与快照：切片优先带「脱敏后的真实响应 +
冻结的解析结果」两份，这是 typed 直连的长期对照物（ADR-011 决策五）。
S16 listener 的匿名请求返回 -101，暂用明确标明来源的手工 fixture 约束
投影规则，真实响应形状留到 QA M37，不能把这份 fixture 写成抓包样本。

### 动态按需图片切片（#150，2026-11-28）

按 §6 对 `2dd24225b..origin/main` 与本工作树逐文件核对：这次触及的
`lib/http/dynamics.dart`、`lib/models/dynamics/result.dart`、
`lib/pages/dynamics/widgets/rich_node_panel.dart` 三个上游文件在本片之前
均已与上游分叉，因此修改文件总数与「实质改动」分类的增量都是 **0**。
同步上游时，按需图片请求及 `src` 投影应在 Rust 侧核对；卡片树仍按后续
多态卡片切片处理。

## 6. 如何重新计算

这份清单会过时。重算方式：

```sh
# 1. 找到最近一次上游合并带进来的 tip
git log --merges --format='%h %p %s' | grep bggRGjQaUbCoE | head -1
#    第二个父节点就是 UPSTREAM_TIP

# 2. 修改 / 新增 / 删除的上游文件
git diff --name-only --diff-filter=M <UPSTREAM_TIP>..HEAD
git diff --name-only --diff-filter=A <UPSTREAM_TIP>..HEAD
git diff --name-only --diff-filter=D <UPSTREAM_TIP>..HEAD   # 迁移删掉的模型

# 3. 区分「仅重命名波及」与「实质改动」：
#    对每个文件，看 UPSTREAM_TIP..HEAD 之间触及它的非合并提交集合，
#    若只有重命名提交，则归入前者。
git log --no-merges --format='C %h %s' --name-only <UPSTREAM_TIP>..HEAD
```

第 3 步必须按**提交集合**判断，不能用「是否被重命名提交触及」来判断——
重命名提交同时也碰了 workflow 和 DEBIAN 文件，用后者会把真实改动误判成
重命名波及。

### 个人空间错误反馈（#260，2026-11-27）

`lib/pages/member/controller.dart` 与 `view.dart` 增加独立资料错误提示和重试；
错误不再覆盖昵称，重试不清空资料与当前标签。同步上游时保留这条失败路径。
空间及两条话题 APP 请求的签名在 Rust 侧完成，Dart 服务层按接口透传所选账号
的 access_key 与公开客户端标识；这些 APP 请求不混入 Web Cookie。
按 §6 对两个宿主文件核查：相对 `2dd24225b` 均为修改，且此前已有
`e42504535`、`f5b50aabb` 等非重命名提交，因此本次不改变其「实质改动」分类，
上游文件修改数与分类数的增量均为 0；新增控制器回归测试与实现计划各一份。

### TabBar 圆角短条（#287，2026-11-28）

全局主题在 `lib/utils/theme_utils.dart` 设置固定 24×3 逻辑像素的圆角短条，
颜色随 `ColorScheme.primary` 变化；`lib/common/widgets/flutter/vertical_tabs.dart`
把主题短条转为竖向，避免横向装饰在排行榜侧栏画错方向。同步上游时保留这条
竖向适配，页面自己指定的指示条仍优先于主题。`lib/common/widgets/short_tab_indicator.dart`
和对应测试是本仓库新增文件。

合入 `origin/main` 后按 §6 对 `2dd24225b` 和当前工作树实测：修改的上游文件
**855**，其中仅包名重命名 **331**、实质改动 **524**；`vertical_tabs.dart` 从前者
转入后者（此前只被重命名提交触及），`theme_utils.dart` 原已属实质改动。
新增 **1123**、删除 **389**；新增数包含本次短条组件和测试文件，未计未纳入版本
控制的尺寸示意图。（本段原先记的 856 / 337 / 519 / 1092 / 369 是 2026-11-28 上午
那一版 main 下的读数，这次合入后重算，见 §2。）

### 播放器灵活倍速（#291，2026-11-29）

`lib/plugin/pl_player/controller.dart`、`view/view.dart`、
`lib/pages/setting/pages/play_speed_set.dart` 及 `lib/utils/storage_pref.dart`、
`storage_key.dart` 增加倍速输入、步进和跨视频记忆。
同步上游时保留 Rust 领域层的输入范围、步进与 1× 切换规则，宿主只处理菜单、
播放器调用与本地存储。相对上游 tip `2dd24225b` 核查，上述 5 个宿主文件
此前均已在「修改」集合中，本次让该集合增加 **0** 个文件。

### 首页推荐迁入 Rust（#336，2026-11-29）

`lib/http/video.dart` 删掉 `rcmdVideoList` / `rcmdVideoListApp` 与两个过滤函数，
`lib/pages/rcmd/controller.dart` 的攒屏循环改调 Rust，`lib/utils/recommend_filter.dart`
只留设置取值、删掉判定函数；`lib/http/download.dart` 与
`lib/pages/setting/widgets/select_dialog.dart` 各删一行随之失效的 import。
`lib/models/home/rcmd/result.dart` 与 `lib/models/model_rec_video_item.dart` 的
`fromJson` 换成 `fromRust`，模型类本身保留（列表控件依赖它们）。

按 §6 核查：相对 `2dd24225b`，前五个文件此前已有非重命名提交，分类不变；
**`result.dart` 与 `model_rec_video_item.dart` 此前只有重命名提交，本次从
「仅重命名波及」转为「实质改动」**（实质 +2、仅重命名 −2，修改总数不变）。
同步上游时这两个模型的 `fromJson` 不要带回来——协议解析的唯一实现在
`bili_api::video_rcmd`。新增文件：`lib/services/rust/rust_video_rcmd.dart`、
生成的 `lib/rust/api/video_rcmd.dart` 与 parity 测试各一份。

### 分区表下沉 Rust（#340，2026-11-29）

`lib/models/common/rank_type.dart`（`RankType` 枚举）删除，21 个分区的名称、
`rid` / `seasonType` 与「番剧走 web 变体、其余走 season 变体」的判断搬到
`bili_domain::rank_zone`，由 Slint 宿主的分区页与 Flutter 共用。
`lib/pages/rank/controller.dart`、`view.dart` 改读 `RustRankZone.all`，
`zone/controller.dart`、`zone/view.dart` 改收一个 `RankZoneInfo`。

按 §6 核查：`rank/controller.dart` 与 `rank/view.dart` 此前只有重命名提交，
本次转入「实质改动」；两个 `zone/` 文件此前已有 #70 / #73 / #108 的非重命名提交，
分类不变。**同步上游时不要把 `RankType` 带回来**：上游若增删分区，改
`bili_domain::rank_zone::ZONES`（及其单测里的对照表）。新增文件：
`rust/crates/bili-domain/src/rank_zone.rs`、`bridge_flutter/src/api/rank_zone.rs`、
生成的 `lib/rust/api/rank_zone.dart`、`lib/services/rust/rust_rank_zone.dart`，
以及 Slint 侧的 `app-slint/ui/rank_page.slint` 与 `icons/follow.svg`。

### 番剧 / 影视标签参数与时间表合并下沉 Rust（#343，2026-11-29）

`lib/pages/pgc/controller.dart` 删掉按标签写死的取值（影视 `indexType = 102`、
追番列表 `type` 1 / 2、只有番剧有时间表）与 `_mergeTimelines`，改读
`RustPgc.tabInfo` 与 `RustPgc.homeTimeline`；表与合并规则在
`bili_domain::pgc_home`，取数并合并在 `bili_api::pgc::fetch_home_timeline`，
Slint 宿主的番剧 / 影视标签与 Flutter 共用。

按 §6 核查：`lib/pages/pgc/controller.dart` 此前已有非重命名提交（#60 等），
分类不变，修改总数不变。**同步上游时不要把 `_mergeTimelines` 与这几个字面量
带回来**：上游若改时间表查的类别、天数或合并方式，改 `bili_domain::pgc_home`
（及其单测）。新增文件：`rust/crates/bili-domain/src/pgc_home.rs`、
`bridge_flutter/src/api/pgc_home.rs`、生成的 `lib/rust/api/pgc_home.dart`，
以及 Slint 侧的 `app-slint/src/pgc.rs` 与 `app-slint/ui/pgc_page.slint`。

### 搜索页切片：联想词、默认搜索词、搜索历史（#361，2026-11-29）

- `lib/pages/search/controller.dart`：联想词改调 `RustSearch.suggest`；记 / 删历史改调
  `searchHistoryRecord` / `searchHistoryRemove`（规则在 `bili_domain::search`，存储仍是 Hive）。
- `lib/pages/search/view.dart`：联想词直接画 Rust 拆好的 `spans`，不再自己调 `Em.regTitle`。
- `lib/pages/home/controller.dart`：`querySearchDefault` 改调 `RustSearch.defaultWord`。
- `lib/http/search.dart`：删 `searchSuggest`。
- 删除上游文件 `lib/models/search/suggest.dart`。

**同步上游时**：上游若改联想词 / 默认词的请求参数、取 `name` 还是 `show_name`，或历史的
去重与上限，改 `bili_api::search` / `bili_domain::search`（及单测），不要把 Dart 那几段带回来。

新增：`rust/crates/bili-api/tests/search_default_golden.rs`、
`tests/fixtures/search_default/{real.raw.json,README.md}`。删掉的自建文件：
`lib/services/rust/rust_search_suggest.dart`、`search_suggest_result.dart`、生成的
`lib/rust/api/search_suggest.dart`、`bridge_flutter/src/api/search_suggest.rs`、
`test/services/rust/search_suggest_test.dart`、`tool/fixture-gen/search_suggest_fixture.dart`；
`bridge_flutter/tests/search_suggest.rs` 改名为 `search_history.rs`。

### 搜索结果筛选项下沉 Rust（#363，2026-11-29）

删除 `lib/models/common/search/{video,user,article}_search_type.dart`：视频的排序 / 时长 / 分区 /
发布时间、用户的排序与分类、专栏的排序与分区，连同参数值搬到 `bili_domain::search_filter`；
`SearchVideoController` 里发布时间区间的日期换算（预设档位、自定义日期、选择器初值与最早日期）
一并下沉。`lib/pages/search_panel/` 下的 `controller.dart`、`all/controller.dart`、
`{video,user,article}/{controller,view}.dart` 改读 `RustSearchFilter`。
`lib/models/common/search/search_type.dart`（`SearchType`）**刻意没动**：#364 将
Slint 的七标签表放进 `bili_domain::search_filter::SEARCH_TABS`，Flutter 的六标签
`SearchType` 仍供现有页面的 GetX tag 与 referer 使用。

**同步上游时不要把这三份枚举带回来**：上游若增删筛选项或改参数值，改
`bili_domain::search_filter` 的表（及单测里的对照），界面措辞以外的东西不回 Dart。
新增文件：`rust/crates/bili-domain/src/search_filter.rs`、`bridge_flutter/src/api/search_filter.rs`、
生成的 `lib/rust/api/search_filter.dart`、`lib/services/rust/rust_search_filter.dart`。

### 空降助手跳过判定下沉 Rust（#387，2026-11-30）

`lib/pages/sponsor_block/block_mixin.dart` 里的跳过判定——按分类开关过滤、`SkipType`
状态机（总是 / 一次 / 手动 / 仅显示）、离开片段时重置手动提示、起播连跳
（`getFirstSegment`）、进度条比例——搬到 `bili_domain::sponsor_block::skip`，Dart 只存跟踪
状态跨 FFI 传（`sponsorSkipPlan` / `sponsorSkipOnPosition` / `sponsorSkipFirstSegment`）。
`lib/models/common/sponsor_block/segment_model.dart` 只剩查表（删 `fromItemModel` 与
`IntRecordExt`）；`lib/pages/video/controller.dart` 的两个 `handleSBData` 调用点改吃 Rust 的
`SkipSegment`，下载缓存那条经 `sponsor_block_compat.dart` 的反向适配转过去。

**同步上游时**：上游若改跳过规则（何时跳、手动提示何时重置、最短时长、起播 100ms 阈值），
改 `skip.rs`（及单测），不要把 Dart 判定带回来；界面（提示文案、按钮、对话框）照常同步到 Dart。

### 空降助手写接口迁到 Rust（#388，2026-11-30）

投票 / 改分类（`voteOnSponsorTime`）、跳过上报（`viewedVideoSponsorTime`）、提交片段
（`POST skipSegments`）三条写接口从 `lib/http/sponsor_block.dart` 删掉，改走
`bili_api::sponsor_block`（`vote_on_segment` / `report_viewed` / `post_segments`），Dart 经
`RustSponsorBlock.vote` / `changeCategory` / `reportViewed` / `postSegments` 调用；
`lib/http/sponsor_block_api.dart` 删了对应的三个路径常量。`postPortVideo` 不在范围内，留着。
提交面板的编辑约束——分类允许哪些动作（原 `SegmentType.toActionType`，已删）、改分类 / 改动作 /
改起止时的连带修正（原 `PostPanel.updateSegment` 与两个 `onSelected`）——搬到
`bili_domain::sponsor_block::submit`，`PostSegmentModel` 只留可变表单状态与 `toRust` / `assign`
两个形状转换（动态截图对话框也用它，所以没删）。

**同步上游时**：上游若改这三条写接口的请求面或提交面板的约束，改 `bili_api::sponsor_block`
与 `submit.rs`（及单测），不要把 Dart 实现带回来；面板的布局与文案照常同步到 Dart。

### 空降助手搬运视频同步迁到 Rust（#531，2026-12-03）

`postPortVideo`（`POST portVideo`）随 Slint 的「搬运视频同步」一起迁到
`bili_api::sponsor_block::post_port_video`，Dart 经 `RustSponsorBlock.postPortVideo` 调用；
`lib/http/sponsor_block.dart` 与 `lib/http/sponsor_block_api.dart` 至此整个删除。简介里
YouTube 链接的识别式（原 `UgcIntroPanel.youtubeRegExp`）搬到
`bili_domain::sponsor_block::port_video::youtube_video_id`，Dart 经 `RustSponsorBlock.youtubeId`
调用；确认框与「取消 / 已绑定时照旧开链接」的流程留在 `ugc/view.dart`。

**同步上游时**：上游若改绑定接口的请求面或识别式，改 `bili_api::sponsor_block` 与
`port_video.rs`（及单测），不要把 Dart 实现带回来；对话框文案照常同步到 Dart。

### 投屏：DLNA 与 TV 取流迁到 Rust（#390，2026-11-30）

- `lib/pages/dlna/view.dart`：发现与控制改调 `lib/rust/api/cast.dart`（`cast-dlna`
  crate），开始 / 轮询快照 / 停止；投送失败改为提示并取消高亮（基线的异常没人接）。
  Android 本地网络权限的申请原样保留。
- `lib/pages/video/controller.dart`：`onCast` 改调 `RustCast.tvPlayUrl`，UGC / PGC 的
  `object_id` / `playurl_type` 二选一移进 `bili_api::tv_play_url`。
- `lib/http/video.dart`：删 `tvPlayUrl`。
- `pubspec.yaml` / `pubspec.lock`：删 `dlna_dart` 依赖。
- 删除上游文件 `lib/utils/dlna_utils.dart`（乐播 `controlURL` 兼容，上游 #3507）与
  `test/utils/dlna_utils_test.dart`；兼容逻辑与用例搬进 `cast_dlna::description`。

**同步上游时**：上游若改 `dlna_dart` 的版本、搜索节奏、设备挑选或兼容补丁，改
`rust/crates/cast-dlna`（及单测），不要把 `dlna_dart` 依赖与 `dlna_utils.dart` 带回来；
上游若改 `tvPlayUrl` 的参数，改 `bili_api::tv_play_url` 与 `tests/fixtures/tv_play_url/request.json`。

新增：`rust/crates/cast-dlna/`、`rust/crates/bili-api/src/tv_play_url.rs`、
`bili-api/tests/tv_play_url_golden.rs`、`tests/fixtures/tv_play_url/`、
`bridge_flutter/src/api/cast.rs`、生成的 `lib/rust/api/cast.dart`、
`lib/services/rust/rust_cast.dart`、`test/services/rust/tv_play_url_parity_test.dart`。

### 分享链接下沉 Rust（#389，2026-11-30）

UGC / PGC 简介控制器 `actionShareVideo` 里的链接拼接（`/video/<BV>/`，分 P 大于 1 才带
`?p=N`；PGC `/bangumi/play/ep<id>`）与 `VideoDetailController.playedTimePos`（精确分享的
`t=秒`，已删）搬到 `bili_core::share_link`，Dart 经 `ugcShareLink` / `pgcShareUrl` 调用。
秒数照 Dart `ms / 1000` 的写法（整秒 `12.0`）。音频页（`lib/pages/audio/controller.dart`）
的链接不带分 P 与时间，不在本单范围，原样留着。

**同步上游时**：上游若改分享链接或时间参数的拼法，改 `share_link.rs`（及单测），不要把
Dart 拼接带回来；菜单项与文案照常同步到 Dart。

### 账号模型与按接口选账号下沉 Rust（#406，2026-11-30）

`ApiType.apiTypeSet` / `loginApi`（`lib/utils/accounts/api_type.dart`，已删）搬到
`bili_domain::account` 的接口表，键仍是 Dart `Api.*` 常量原值；`AccountManager.findAccount`、
`RustRequest.accountFor`、设置页「了解账号模式」改查 Rust。未登录拒发心跳、`Accounts.history` 的
回退、`LoginAccount` 的 mid / csrf / 账号头（含 `IdUtils.genAuroraEid`，已删）、`getCookies` 的
路径排序、Cookie 登录的 `validateCookie`（已删）也都改由 Rust 推导。`Accounts.set` 的槽位挪动与
`setAccount` 的同 mid 覆盖仍在 Dart（和 Hive 对象缠在一起），Rust 有同规则的 `AccountSlots` 给
Slint 用，随 Flutter 改接 `bili-store`（ADR-005 决策五 E2，#407 起待所有者定）时删 Dart 那份。

**同步上游时**：上游若在 `apiTypeSet` / `loginApi` 增删接口，或改账号头、Cookie 规则，改
`bili_domain::account`（及 `tests/fixtures/account/baseline.json` 与单测），不要把 Dart 表带回来；
`AccountType` 的文案照常同步到 Dart。

### 投屏：DLNA 与 TV 取流迁到 Rust（#390，2026-11-30）

- `lib/pages/dlna/view.dart`：发现与控制改调 `lib/rust/api/cast.dart`（`cast-dlna`
  crate），开始 / 轮询快照 / 停止；投送失败改为提示并取消高亮（基线的异常没人接）。
  Android 本地网络权限的申请原样保留。
- `lib/pages/video/controller.dart`：`onCast` 改调 `RustCast.tvPlayUrl`，UGC / PGC 的
  `object_id` / `playurl_type` 二选一移进 `bili_api::tv_play_url`。
- `lib/http/video.dart`：删 `tvPlayUrl`。
- `pubspec.yaml` / `pubspec.lock`：删 `dlna_dart` 依赖。
- 删除上游文件 `lib/utils/dlna_utils.dart`（乐播 `controlURL` 兼容，上游 #3507）与
  `test/utils/dlna_utils_test.dart`；兼容逻辑与用例搬进 `cast_dlna::description`。

**同步上游时**：上游若改 `dlna_dart` 的版本、搜索节奏、设备挑选或兼容补丁，改
`rust/crates/cast-dlna`（及单测），不要把 `dlna_dart` 依赖与 `dlna_utils.dart` 带回来；
上游若改 `tvPlayUrl` 的参数，改 `bili_api::tv_play_url` 与 `tests/fixtures/tv_play_url/request.json`。

新增：`rust/crates/cast-dlna/`、`rust/crates/bili-api/src/tv_play_url.rs`、
`bili-api/tests/tv_play_url_golden.rs`、`tests/fixtures/tv_play_url/`、
`bridge_flutter/src/api/cast.rs`、生成的 `lib/rust/api/cast.dart`、
`lib/services/rust/rust_cast.dart`、`test/services/rust/tv_play_url_parity_test.dart`。

### 账号管理与登录设备入口合流（#409，2026-12-01）

Flutter 的 `lib/pages/login/controller.dart` 将 Cookie 切分交给 Rust
`cookie_login_pairs`，保留值中的等号并跳过无效片段；同步上游时保留这条委托。
Slint 从「我的」页进入账号管理；顶栏右键保留登录设备与三种日志入口，避免
#409、#412 与 #421 互相覆盖。切换和删除账号同步刷新「我的」页，FRB 绑定按
合并后的导出面重新生成。
### 「我的」剩余判定下沉 Rust（#420，2026-12-01）

规则都在新的 `bili_domain::mine`（带单测），Flutter 改接、删掉 Dart 原判定：

- `lib/pages/history/widgets/item.dart`、`lib/pages/mine/widgets/history_item.dart`：
  角标（「已收藏」优先、直播未开播置灰）、进度角标与进度条、菜单里给不给「稍后再看」、
  点开去哪里（专栏 / 直播 / 番剧 / 课程 / 稿件），改读 `HistoryItem` 上 Rust 算好的
  `badgeView` / `progressView` / `canWatchLater` / `openKind` / `articleId`。
- `lib/pages/history/controller.dart`、`lib/pages/history_search/*`：翻页游标与判到底改读
  `HistoryPage.isEnd` / `nextMax` / `nextViewAt`；删除 id 改读 `HistoryItem.delId`；
  「删除已看记录」按 `finished` 筛。
- `lib/pages/later/controller.dart`、`lib/pages/blacklist/controller.dart`：按总数判到底改调
  `RustHistory.reachedTotal`。
- `lib/pages/common/common_intro_controller.dart`、`lib/pages/fav_panel/view.dart`：面板计数、
  已满、提交差集与提交后收藏状态、快速收藏夹回退改调 `RustFav`。
- `lib/utils/bili_utils.dart`：删 `isDefaultFav` / `isPublicFav` / `isFavFolderFull`
  （`fav_create`、`fav_detail` 改调 `RustFav.isDefaultFolder` / `isPublicFolder`），
  `isPublicFavText` 只留文案。
- `lib/pages/group_panel/view.dart`：去掉默认分组、勾选后人数、提交 `'0'` 改调 `RustRelation`。
- `lib/pages/my_reply/view.dart`：本地评论的解码、跳过坏条目与 `ctime` 倒序改调
  `RustReplyGrpc.decodeStoredList`（`bili_api::reply_grpc_store::decode_stored_list`）。

**同步上游时**：上游若改以上任一判定（例如角标优先级、满额阈值、分组面板的默认分组），
改 `bili_domain::mine` 及单测，不要把 Dart 判定带回来。

按 §6 只记增量：修改 0、仅重命名 **−1**、实质 **+1**（`lib/utils/bili_utils.dart` 此前只被重命名
提交触及；其余宿主文件此前已有实质改动）、新增 **+1**（`rust/crates/bili-domain/src/mine.rs`）、删除 0。

### 收藏夹详情的剩余判定下沉 Rust（#424，2026-12-01）

规则在 `bili_domain::mine` 的「收藏夹详情」一节（带单测），`FavMedia` 的 FRB 镜像多带
`openKind` / `badge` / `isOgv` / `resource` 四个派生字段，Flutter 改接、删掉 Dart 原判定：

- `lib/pages/fav_detail/widget/fav_video_card.dart`：点开去哪（失效 → UP 主空间、音频、番剧、稿件）、
  角标（「音频」优先、否则番剧类型名）、番剧不显示播放 / 弹幕数改读 Rust 字段；取消收藏传 `resource`。
- `lib/pages/fav_detail/controller.dart`：`resources` 串改用 `FavMedia.resource`；判到底（倒序到第 1 页、
  正序 `has_more == false`、已加载达到内容数）改调 `RustFav.detailReachedEnd`。
- `lib/pages/common/page_order/page_order_mixin.dart`：倒序时的起始页与往前翻改调
  `RustFav.pageOrderFirstPage` / `pageOrderPrev`（订阅详情、黑名单等用同一个 mixin，规则不变）。
- `lib/utils/request_utils.dart`：复制 / 移动的 `resources` 倒序连接改调 `RustFav.moveResources`。

**同步上游时**：上游若改以上任一判定（例如失效的 `attr` 取值、复制顺序、倒序起始页），改
`bili_domain::mine` 及单测，不要把 Dart 判定带回来。

按 §6 只记增量：修改 0、仅重命名 **−1**、实质 **+1**（`page_order_mixin.dart` 此前只被重命名提交触及；
其余宿主文件此前已有实质改动）、新增 **+7**（`app-slint/src/{fav,fav_detail}.rs`、
`app-slint/ui/fav_page.slint`、`app-slint/ui/icons/{sort,sort_order,favorite,favorite_border}.svg`）、删除 0。

### 收藏夹编辑与排序的剩余判定下沉 Rust（#425，2026-12-01）

规则在 `bili_domain::mine` 的「收藏夹编辑与排序」一节（带单测），FRB 导出 `favEditFields` /
`favEditTitleEmpty` / `favPrivacy` / `favSortAllowed` / `favFolderReorderAllowed` /
`favFolderSortPayload` / `favSortOp`，Flutter 改接、删掉 Dart 原判定：

- `lib/pages/fav_create/view.dart`：默认收藏夹不显示封面 / 简介、名称只读，名称 20 / 简介 200 字上限，
  「名称不能为空」（不 trim），`privacy` 取值。
- `lib/pages/fav_folder_sort/view.dart`：默认收藏夹不能挪、`sort` 串。
- `lib/pages/fav_sort/view.dart`：每挪一步的操作串（往前挪落在原列表 `to - 1` 之后、往后挪落在 `to`
  之后，最前是 `0:0`）。
- `lib/pages/fav_detail/controller.dart`：超过 1000 条不让排序。

**同步上游时**：上游若改以上任一规则（长度上限、默认收藏夹能改什么、排序串格式），改
`bili_domain::mine` 及单测，不要把 Dart 判定带回来。

按 §6 只记增量：修改 0、仅重命名 0、实质 0、新增 **+3**（`app-slint/src/fav_edit.rs`、
`app-slint/ui/fav_edit.slint`、`app-slint/ui/icons/arrow_up.svg`）、删除 0。

### 收藏页其余标签的剩余判定下沉 Rust（#426，2026-12-01）

规则在 `bili_domain::mine` 的「收藏页其余标签」一节（带单测），FRB 在取数时直接算好挂在结果上，
Flutter 改接、删掉 Dart 原判定：

- `lib/pages/fav/pgc/widget/item.dart`：卡片说明行「最新一集 · 未完结时的更新时间 · 进度」
  （`FavPgcItem.meta`）。
- `lib/pages/fav/note/controller.dart`：删除用的 id（公开笔记 `cvid`、未发布 `noteId`，都没有退到
  `webUrl`；`FavNote.delId`）。
- `lib/pages/fav/topic/controller.dart`：按 `total` 判到底改用 `RustHistory.reachedTotal`
  （`mine::reached_total`）。

**同步上游时**：上游若改以上规则，改 `bili_domain::mine` 及单测，不要把 Dart 判定带回来。课堂角标
`marks.join('|')` 仍在 `MemberCheeseItem`（个人空间课程页共用这张卡），随个人空间课程页一起下沉。

按 §6 只记增量：修改 0、仅重命名 0、实质 0、新增 **+2**（`app-slint/src/fav_tabs.rs`、
`app-slint/ui/fav_tabs.slint`）、删除 0。

### 我的订阅的剩余判定下沉 Rust（#428，2026-12-01）

规则在 `bili_domain::mine` 的「收藏夹详情」一节后（`sub_detail_reached_end`、`sub_detail_starts_desc`，
带单测），FRB 经 `RustFav.subDetailReachedEnd / subDetailStartsDesc` 给 Flutter，删掉 Dart 原判定：

- `lib/pages/subscription_detail/controller.dart`：`checkIsEnd`（倒序取到第 1 页、正序条数达到视频数）
  与 `onInit` 里「视频数不为 0 就倒序」。
- `lib/pages/subscription/controller.dart` + `RustFav.cancelSub`：不再比 `type == 11`，改按
  `SubItem.kindView`（`SubItem::kind_view`）选收藏夹 / 合集两条接口。

**同步上游时**：上游若改以上规则，改 `bili_domain::mine` 及单测，不要把 Dart 判定带回来。

按 §6 只记增量：修改 0、仅重命名 0、实质 0、新增 **+3**（`app-slint/src/sub.rs`、
`app-slint/ui/sub_page.slint`、`app-slint/ui/icons/delete_outline.svg`）、删除 0。

### 关注 / 粉丝页的判定下沉 Rust（#429，2026-12-01）

规则在 `bili_domain::user_list` 的「关注 / 粉丝页的判定」一节（`is_custom_follow_tag`、`follow_order_type`、
`follow_user_is_following`、`follow_attribute_after_mod`，带单测），FRB 经 `RustRelation.*` 给 Flutter，删掉 Dart
原判定：

- `lib/utils/bili_utils.dart`：删 `isCustomFollowTag`，`follow/view.dart`、`follow_tag_sort/view.dart` 改调
  `RustRelation.isCustomFollowTag`。
- `lib/models/common/follow_order_type.dart`：删接口取值 `type`，只留文案；`FollowChildController` 改调
  `RustRelation.followOrderType`。
- `lib/pages/follow/widgets/follow_item.dart`、`follow/child/child_view.dart`：「已关注」判定与关注后的
  `attribute` 改调 Rust。
- `follow/child/child_controller.dart`、`follow_type/controller.dart`：判到底改用 `RustHistory.reachedTotal`。

**同步上游时**：上游若改以上规则，改 `bili_domain::user_list` 及单测，不要把 Dart 判定带回来。

### 设置关注分组后的结果码下沉 Rust（#430，2026-12-01）

`bili_domain::mine::group_save_mod`（带单测）：「设置关注分组」保存后，新分组里有特别关注（`-10`）就是
`-10`，否则 `2`。FRB 经 `RustRelation.groupSaveMod` 给 Flutter，`lib/utils/request_utils.dart` 的
`actionRelationMod` 删掉 Dart 里的 `result.contains(-10) ? -10 : 2`。

**同步上游时**：上游若改这条规则，改 `bili_domain::mine` 及单测，不要把 Dart 判定带回来。

按 §6 只记增量：修改 0、仅重命名 0、实质 0、新增 **+3**（`app-slint/src/follow_tags.rs`、
`app-slint/ui/follow_tags.slint`、`app-slint/ui/icons/group.svg`）、删除 0。

### Slint 黑名单与本地屏蔽集合（#431，2026-12-01）

没有新规则要下沉：在线列表、移出（`relation/modify act=6`）、按总数判到底（`mine::reached_total`）与
推荐 / 热门 / 评论的黑名单过滤都已在 Rust；新增的只有「添加时间」的带秒日期格式
`bili_core::display_format::full_date_seconds`（Flutter 仍用 `DateFormatUtils`，随页面迁移再删）。
本地屏蔽集合是宿主存储（Slint 存 `slint-store.json` 的 `black_mids`），Flutter 不改。

按 §6 只记增量：修改 0、仅重命名 0、实质 0、新增 **+2**（`app-slint/src/blacklist.rs`、
`app-slint/ui/blacklist_page.slint`）、删除 0。

### UP 主空间的判定下沉 Rust（#457，2026-12-01）

规则在 `bili_domain::space_rules`：关系状态的拼法与拉黑 / 移除粉丝后的状态、认识哪些标签（「小店」受开关）、
去掉空主页、初始标签（偏好 → 服务端 `default_tab`，`video` 即 `contribute` → 0）、兜底标签、投稿页补
「全部合集/列表」、投稿翻页参数与到底判定、「播放全部 / 继续播放」参数、空间收藏两组的到底判定、图文筛选的
兜底与只比 `meta`、网页投稿的总页数与到底。`fetch_space_page` 多收用户的偏好标签与小店开关，返回已过滤的
`tab2`、`initial_tab` 与 `relation_status`。Flutter 的 `lib/pages/member*` 控制器改接，删掉 Dart 判定；
`MemberTabType` 只剩设置页的选项表（`contains` 与静态开关删掉，留存理由写在文件头）。

按 §6 只记增量：修改 0、仅重命名 **−2**、实质 **+2**、新增 **+1**、删除 0。

### 编辑资料的三条接口下沉 Rust（#458，2026-12-01）

`lib/pages/member_profile/view.dart` 里取资料（`/x/v2/account/myinfo`）、改资料（`/x/member/app/{uname|sign|sex|birthday}/update`）、
上传头像（`/x/member/web/face/update`）三段裸 `Request()` 改由 `bili_api::profile` 发，改名扣 6 枚硬币、昵称 16 / 签名 70 字上限、
改成功后本地资料怎么变在 `bili_domain::profile`；页面只剩选图、裁剪、对话框与文案。删掉 `AccountMyInfoData` 与
`ProfileType`。同步上游时这一页的请求面改 Rust，不要把 Dart 请求加回来。

按 §6 只记增量：修改 0、仅重命名 0、实质 0、新增 **+9**、删除 **+2**。

### 空间主页标签与投币 / 点赞全量页（#461，2026-12-01）

`MemberHome` 里「摆哪几块、顺序、数量、本人才有的眼睛、「查看更多」去哪」与视频卡 / 投币点赞卡「点开去哪」下沉到
`bili_domain::space_rules`（`space_home_sections` / `space_home_more` / `space_home_live_hint` / `space_archive_open` /
`space_coin_like_open`）。`fetch_space_page` 多收 `is_owner`，返回 `home_sections` 与 `live_hint`；`SpaceArchiveItem`、
`CoinLikeArcItem` 带 `open_kind`。Flutter 的主页按块画、两张卡按 `openKind` 跳；`MemberCoinArcPage` 与
`MemberLikeArcPage` 两份一样的页面合成 `MemberCoinLikeArcPage(coin:)`，删掉 `lib/pages/member_like_arc/`。同步上游时
这两页改到合并后的那一份上。

按 §6 只记增量：修改 **−2**、仅重命名 0、实质 **−2**、新增 **+5**、删除 **+2**。

### 消息列表的新消息标记与已读同步（#107，2026-12-01）

Flutter 的四类通知在正文顶部显示「本次新消息」，私信显示「未读」与原有计数，
免打扰不再遮掉未读标记；文字与主题对比色同时提供区分，不只依赖红点。
首页 / 分类入口不再在点击时清零，返回后重新查询服务端；消息分类入口与首页
统一使用 REST 未读统计。查询失败保留已有数字，不能当成全部已读。

规则位于 `bili_domain::msg::feed_unread_flags`：回复优先比较首次响应的
`last_view_at`；赞使用服务端 `latest` 未读段；@ / 系统通知没有逐条已读字段，
以进入前的未读数对应倒序列表前 N 项，分页延续位置。计数不可用时不猜未读。
这是进入时的快照，取数触发服务端已读后标记保留到刷新 / 再次进入。
并发到达消息或其他客户端同时阅读时，计数回退无法证明逐条精确对应，须人工验收。

私信已读位点改为 `bili_domain::im::ImMessagePage::read_seqno` 给出的最新序号，
不再误用向前翻页的最老序号；独立的来源 18 提示仍不标已读。首次取数等待已读
请求结束，返回列表后按服务端状态刷新，失败不再靠本地清零掩盖。
同步上游时保留这些 Rust 规则，不要在宿主重新实现判定。

按 §6 对本次修改的上游文件核查：均已有非重命名提交，本次修改与分类增量均为 0；
新增 **+2**（`lib/common/widgets/message_unread.dart`、
`lib/pages/msg_feed_top/unread_snapshot.dart`），删除 0。

### UP 主横条、动态详情、空间动态与动态搜索下沉 Rust（#486，2026-12-02）

动态页 UP 主横条（`portal` / `uplist` / 「显示全部关注的 UP」走关注列表）、动态详情（`/x/polymer/web-dynamic/v1/detail`）、
空间动态（`feed/space`，WBI 签名 + 风控 token）与空间动态搜索（`feed/space/search`）改由 `bili_api::dyn_read` 发，
横条的首屏 / 翻页 / 到底 / 去重在 `bili_domain::dyn_up`，空间动态与搜索复用 #485 的卡片模型与屏蔽词 / 带货过滤。
删掉 `DynamicsHttp.{followUp,dynUpList,followings,dynamicDetail}`、整个 `lib/http/member.dart`（`memberDynamic` /
`dynSearch`）与 `lib/http/error_msg.dart`、`lib/models/dynamics/up.dart`、`DynamicsDataModel` 与
`lib/services/rust/follow_compat.dart`。屏蔽词 / 带货开关改为每次请求现读设置，设置页不再改写静态量。
同步上游时这几条请求面与横条规则改 Rust，不要把 Dart 请求加回来；卡片仍经 `dyn_feed_compat.dart` 交给
`DynamicItemModel`，随 #487 / #488 删。

按 §6 只记增量：修改 **−2**、仅重命名 **−4**、实质 **+2**、新增 **+9**、删除 **+3**。

### 图文 / 专栏详情（#487，2026-12-02）

`DynamicsHttp.opusDetail` / `articleView` 迁到 Rust（`bili_api::article`），图文段落、老专栏
`ops` 与 HTML 在 `bili_domain::article` 统一成正文块；`opus_content.dart` 改按块排版，
`html_render.dart`（flutter_html）与 `article_ops.dart` 删掉，`pubspec.yaml` 去掉 `flutter_html`。
同步上游时：上游对这几个文件的改动要改到 Rust 的块模型上，不要恢复 Dart 解析。
`result.dart` 的 `ItemModulesModel.fromOpusJson` 不再解析 `MODULE_TYPE_CONTENT` / `MODULE_TYPE_TOP`，
附加卡用的 `Common` 类从 `article_content_model.dart` 挪进 `result.dart`。

### 转发列表、话题 feed 与 @ 提及搜索（#488，2026-12-02）

转发列表（App gRPC `RepostList`）、话题 feed / 折叠（`feed/topic`、`topic/web/details/fold`）与
@ 提及搜索（`mention/search`）改由 `bili_api::dyn_list` 发；转发条目「摘要优先、否则描述」与正文
节点分类（表情 / 链接图标 / 投票 / 转发图）、话题页的到底判定与排序回落在 `bili_domain::dyn_list`。
删掉 `lib/grpc/dyn.dart`、`DynamicsHttp.{topicFeed,topicFold,dynMention}`、
`lib/models_new/dynamic/dyn_topic_feed/*` 与 `dyn_mention/{data,group}.dart`；`MentionItem` 去掉
`fromJson`、作为宿主选择态留下。话题 feed 的动态卡仍经 `dyn_feed_compat.dart` 交给
`DynamicItemModel`。同步上游时这几条请求与分类改 Rust，不要把 Dart 请求或 widget 里的分类加回来。

按 §6 只记增量：修改 **−6**、仅重命名 **−11**、实质 **+5**、新增 **+16**、删除 **+8**。

### 发布 / 转发 / 编辑 / 删除动态与评论区开关（#489，2026-12-02）

发新动态、转发、编辑（`feed/create/dyn`、`feed/edit/dyn`）、删除（`feed/operate/remove`）与
动态详情「互动设置」的评论区开关（`reply/subject/modify`）改由 `bili_api::dyn_publish` 发；
`dyn_req` 的正文节点（编辑器段落 → `type`/`biz_id`、转发转发时的 `//@作者:原文`）、`scene`、
`option`、`upload_id` 规则在 `bili_domain::dyn_publish`。删掉 `lib/http/msg.dart`、
`lib/http/reply.dart`、`DynamicsHttp.{createDynamic,editDyn}`，发布页基类的 `getRichContent`
换成只交出编辑器段落的 `dynEditItems`，转发页的 `getRepostContent` 换成 `_repostSource`。
同步上游时这几条请求与节点拼法改 Rust，不要把 Dart 请求或 `contents` 拼接加回来。

按 §6 只记增量：修改 **−2**、实质 **−2**、新增 **+5**、删除 **+2**（其余六个宿主文件此前
已有非重命名提交，分类不变）。
与 #488 合并后 `DynamicsHttp` 已无方法，`lib/http/dynamics.dart` 整个删除：在上面的增量之外再记
实质 **−1**、删除 **+1**。

### 附加卡预约按钮与投票面板规则（#491，2026-12-02）

预约卡显不显示、按钮文字 / 灰态 / 能否点（`reserve_shown` / `reserve_button`），投票面板能否投、
「投票选项 / 已结束 / 已完成」、最多选几项、选满后换掉最早选的那项、各项占比与百分比文字
（`VotePanel` / `vote_toggle` / `vote_percent_text`）改由 `bili_domain::dyn_attach` 定，
`additional_panel.dart` 与 `vote.dart` 经 FRB `api/dyn_attach.rs` 调用，删掉 `_cnt2Percentage` 与
`_onSelected` 里的选满逻辑。同步上游时这几条判定改 Rust，不要在 widget 里加回来。

按 §6 只记增量：新增 **+1**（`lib/rust/api/dyn_attach.dart`）；两个宿主文件此前已有实质改动，分类不变。

### Slint 登录区号表（#410，2026-12-04）

Slint 登录使用 `bili_domain::dial_prefix::dial_prefixes` 的 215 项数据，
顺序、id、名称与区号均与 Flutter 基线一致。短信冷却与失效边界也由 Rust
纯函数决定。Flutter 已按 #582 冻结，本切片不修改其区号表、控制器或 FRB。
登录请求协议未改变。

本次没有新增对上游 Dart 文件的改动或删除。新增 **+3**：Rust 区号表、
Slint 表单与桌面 WebView 模块。

### 私信消息内容 typed 模型与「点开去哪」（#550，2026-12-04）

私信 `content` 的 JSON 解析（文字切段含表情、图片、分享 V2、视频卡失效判定与时长、专栏卡、
直播分享卡、通知、提示条、图片卡、16 号多子卡）与每类卡片的去向改由 Rust 给：实体与纯规则
（`source` → 去向与类型名、BV 号匹配、正文切段）在 `bili_domain::im_content`，JSON 取字段在
`bili_api::im_content`，随 `ImMessage.body` 过 FRB。`chat_item.dart` 删掉 `jsonDecode` 与逐类
取字段，只按 `body` 画、按 `ImMsgTarget.kind` 分发；发送文字 / 图片 / 撤回的 `content` 组装改调
`RustIm.{textContent,pictureContent,drawBackContent}`，控制器不再累加 `eInfos`。同步上游时
这几类消息的字段与分支改 Rust，不要把 Dart 的 JSON 取字段加回来。

按 §6 只记增量：新增 **+5**（两个 Rust 模块、`im_content_golden.rs` 与两份 fixture）；
四个宿主文件此前已有实质改动，分类不变。

### 「保存为图片」卡片的链接与文案（#659，2026-12-06）

`lib/pages/save_panel/view.dart` 里二维码链接的拼法（`_reply2Uri`、按所在页面分支的
`_parseReply`、`_parseDyn`）、「识别二维码，观看视频」提示语与保存文件名搬到
`bili_core::save_card`，供 Slint 用；Flutter 已冻结，原样不动。与基线的一处有意差异：
音乐详情页里基线拼出 `enterUri=enterUri=…`（双前缀，官方客户端解析不了），这里只加一次。

第二段（同 #659）接上 Slint 的卡片排版、出图与入口：「保存评论链」挑哪几条（基线
`getParentChain`）、醒目留言图的文件名（昵称里的非法文件名字符换成 `_`，基线没处理）、
截图裁哪一块（`crop_rect`）也进 `save_card.rs`。出图方式选 A：`take_snapshot()` 截整窗后
按卡片几何裁剪，卡片限高、超长只存可见部分（基线是 3 倍整张长图）。系统分享图片尚未接。

按 §6 只记增量：新增 **+1**（`bili-core/src/save_card.rs`）；Dart 侧不动。

**同步上游时**：上游若改保存面板的链接、提示语、评论链规则或醒目留言文件名，改
`save_card.rs`（及单测）。
