# 协议变更记录

`bili-protocol::PROTOCOL_VERSION` 的变更历史。机制见
[ADR-008](adr/ADR-008-protocol-versioning.md)。

每次因上游协议变化而改动协议实现，都在此记一行，并重新生成全部
fixture（它们带有同一个版本号，对不上时 golden 测试会失败）。

> **2026-12-08（#454）**：Flutter 已从仓库删除。下文提到的 Dart 基线、
> `tool/fixture-gen/*.dart` 生成器与 `test/**/*_test.dart` 对照测试都已不在工作树里，
> 是当时的记录；要看原文件用 `git show v0.1.0:<路径>`（v0.1.0 之后才加的，用删除前的
> 提交 `030ec0ca1:<路径>`）。Rust 侧冻结的 fixture 与 golden 测试全部保留、继续生效。
> 「上游的 `lib/...`」指上游 PiliPlus 仓库，不受影响。

| 版本 | 日期 | 变更 | 来源 |
| --- | --- | --- | --- |
| 1 | 2026-11-10 | 初始快照：WBI 签名（`w_rid`/`wts`、`mixinKeyEncTab` 重排表）、nav 取 key 与按日缓存、playurl 请求面（`fnval=4048`、`fourk`、`fnver`、`voice_balance`、`gaia_source=pre-load`、`isGaiaAvoided=true`、`web_location=1315873`、`dm_img_list`/`dm_img_str`/`dm_cover_img_str`/`dm_img_inter`、PGC/PUGV 的 `biz_type`/`scene`/`from_client`/`drm_tech_type`/`app_id` 及其降级分支） | 基线 `v0.1.0:lib/utils/wbi_sign.dart`、`v0.1.0:lib/http/video.dart`（issue #7） |

## 新增覆盖面不计入版本号

上表记的是**上游协议变了、我们跟着改**。把一个此前没复刻过的协议面
搬进来（本 crate 多了一个模块，既有模块一行未动）不记在这里，也不 +1。

理由是版本号的用途：ADR-008 决策二让每份 fixture 带上它，是为了让
「fixture 停在旧协议」在 CI 里显形。新增一个模块不会让既有 fixture 过期，
+1 只会强制重新生成两份无关 fixture，产生一个没有信号的 diff——下次真的
有协议变更时，反而更难从历史里看出哪一次是真的。

新增的协议面各自带 fixture 与 golden 测试，按 ADR-008 决策三由 Dart 基线
产出期望值（#454 之后本仓库没有 Dart 基线，新增协议面的期望值要由另一份独立实现——
例如独立脚本或对照上游 PiliPlus 源码手算——产出，表里「生成器」一栏照填）：

| 协议面 | 加入于 | 生成器 | 测试 |
| --- | --- | --- | --- |
| gRPC metadata（设备/locale/network/fawkes）与弹幕/字幕 unary 请求面 | 2026-11-13，issue #133 | 迁移前 `2705b39d6` 的 protobuf.dart 编码（占位凭据） | `bili-api/tests/grpc_metadata.rs`、`grpc_fetch.rs` |
| APP 签名（`appkey`/`ts`/`sign`） | 2026-11-11，S11a 第一批 / issue #61 | `v0.1.0:tool/fixture-gen/app_sign_fixture.dart` | `bili-protocol/tests/app_sign_golden.rs` |
| BV 号 ↔ av 号编码（58 进制字母表、两次换位、异或掩码） | 2026-11-13，S4 / issue #54 | `v0.1.0:tool/fixture-gen/bvid_fixture.dart` | `bili-protocol/tests/bvid_golden.rs` |
| 直播取流请求面（`protocol`/`format`/`codec`/`ptype`/`dolby`/`panorama`/`web_location`） | 2026-11-11，S11a 第二批 / issue #61 | 无独立生成器，核对方向相反，见下 | `bili-api/tests/live_golden.rs::room_play_info_request_matches_the_frozen_snapshot` |
| 直播剩余三条签名接口的请求面（搜索的 APP 参数集；屏蔽设置与贡献榜的 WBI 参数集，各带一个 `web_location=444.8`） | 2026-11-11，S11a 第三批 / issue #61 | 同上 | `bili-api/tests/live_golden.rs::signed_requests_match_the_frozen_snapshot` |
| 图片上传的 multipart 请求面（两条接口的文件字段名不同：`file` / `file_up`；`category`/`biz` 可省时整条不发；csrf 进表单字段） | 2026-11-23，ADR-015 / issue #193 | 无独立生成器，核对方向相反，见下 | `bili-api/src/upload.rs` 的六条单测 |
| 专栏计数的 WBI 参数集（`mobi_app=pc`、`from=web`、`gaia_source=main_web` 三个固定参数一并进签名） | 2026-11-23，S5 续单第一批 / issue #150 | 无独立生成器，核对方向相反，见下 | `bili-api/src/dynamic.rs` 的 `article_info_request_signs_the_three_fixed_params` |
| 登录请求面：设备号（16 随机字节 + 7 字节 BCD 本地时间 + 8 随机字节 + 和校验）、`login_session_id`（md5(buvid+毫秒)）、密码与 `dt` 的 RSA PKCS#1 v1.5 加密及 `dt` 多出的一层百分号编码 | 2026-11-16，S14 / issue #65 | 无独立生成器，核对方向相反，见下 | `bili-protocol/src/login_ids.rs`、`login_crypto.rs` 的单测，`bili-api/tests/login_golden.rs`，`v0.1.0:test/services/rust/login_parity_test.dart` |
| Slint 搜索结果请求头（搜索域名 origin / referer、浏览器 UA，覆盖默认匿名头） | 2026-11-29，issue #364 | 对照 Flutter `RustSearch._searchHeaders`；搜索词用脱敏样例 | `bili-api/src/search.rs::result_headers_replace_default_identity` |
| 投屏取流 `/x/tv/playurl` 的 APP 参数集（`access_key` 与 `mobile_access_key` 同值成对出现、`is_proj=1`、`fourk=1`、`protocol=0`、`qn` 缺省 80、UGC/PGC 的 `object_id`/`playurl_type` 二选一） | 2026-11-30，issue #390 | 独立 Python 算签名期望（`tests/fixtures/tv_play_url/request.json`） | `bili-api/tests/tv_play_url_golden.rs`、`030ec0ca1:test/services/rust/tv_play_url_parity_test.dart`（已随 #454 删除） |
| 直播观看心跳 `x25Kn` E/X（`live-trace.bilibili.com`）：`id` / `device` 的紧凑 JSON、`X` 的 `s`（固定键序明文按 `secret_rule` 滚动 HMAC-MD5/SHA1/SHA256/SHA224/SHA512/SHA384，每步输入是上一步的小写十六进制）、两条的 WBI 参数集（全在 POST 查询串上、csrf 在签名里；`E` 的 `heart_beat=[]` 签进 `w_rid` 但不上线，同上游 dio 行为） | 2026-12-17，issue #1005 | 独立 Python（标准库 `hmac` / `hashlib`），`tool/fixture-gen/live_trace_fixture.py` | `bili-protocol/tests/live_trace_golden.rs`、`bili-api/tests/live_trace_golden.rs` |

APP 签名与 WBI 是两套，差异（盐、时间字段、签名字段、值的编码口径）列在
`bili-protocol/src/app_sign.rs` 的模块文档里。两者在当前参数集上碰巧同
结果，正因为是碰巧，没有合并。

直播取流那一行的**核对方向与其余相反**：不是先由 Dart 生成器产出期望值
再喂给 Rust 测试，而是 Rust 侧先冻结参数集与 `w_rid`，由
`test/services/rust/live_playurl_parity_test.dart` 用基线 `WbiSign.encWbi`
的逐字拷贝独立算一遍核对。两种方向都满足 ADR-008 决策三要的那件事——
期望值由两个独立实现分别产出。这里选后者，是因为被复刻的不只是签名算法
（那条已有 `wbi_golden.rs`），还有**参数集本身**：`web_location` 在基线
里是 double 字面量 `444.8`，`ptype`/`dolby`/`panorama` 是 int，而
`encWbi` 取值用的是 `toString()`。参数表连同类型一起拷进 Dart 测试，才
能钉住「Rust 的字符串 `"444.8"` 等于 Dart 的 `444.8.toString()`」——写成
`444` 或 `444.80` 都会让 `w_rid` 变成另一个值，而服务端回的是业务错误码，
从现象完全反推不出是参数类型错了。

## 2026-11-11：取流请求面的核对变成单侧（issue #79）

取流的请求组装（WBI 参数集与签名）**没有改**，但**基线那一侧删除了**：
`VideoHttp.videoUrl` 随 typed 直连一并消失，发请求的只剩
`bili_api::request::play_url`。

因此 `tool/fixture-gen/playurl_fixture.dart` 的性质变了——它原本逐字复制
基线的参数组装，上游改了就会与 Rust 产生差异、测试变红；现在它是一份
**冻结的基线快照**，不再跟着上游走。

**同步上游时要手动比对取流参数**：上游若增删了 `fnval` / `fourk` /
`gaia_source` 之类，CI 不会红，只有服务端的风控画像会变。比对位置是上游 PiliPlus 的
`lib/http/video.dart::videoUrl` 与 `rust/crates/bili-api/src/request.rs` 的
`play_url`。

## 2026-11-13：修正搜索发现的迁移请求面（issue #120）

搜索发现原接口是 App 主机的 `/x/v2/search/recommend`，S9 却将它写成
Web 主机的 `/x/web-interface/wbi/search/square`，并遗漏原来由
`AccountManager` 注入的 App 签名和推荐账号 `access_key`。真实匿名请求
对照：同一组参数发往 square 返回业务 `code=-400`，发往 recommend
返回 `code=0` 与 `data.list`；这不是搜索结果页或 HTTP 400。

本次恢复原 App 路径、主机与 `appkey` / `ts` / `sign`，登录态沿用
`AccountType.recommend` 的 `access_key`，不发送 Web Cookie。这是修正
迁移遗漏，未改变上游协议或签名算法，因此协议版本仍为 1。
`bili-api::search::tests::recommend_uses_app_endpoint` 覆盖实际取数 URL、
匿名 / 空凭据 / 登录凭据及独立计算的签名快照。

## 2026-11-13：视频页写操作的请求面（issue #54）

S4 把 `lib/http/video.dart` 的十四条写操作搬进 `bili-api::video_write`。
**没有新的签名算法**——APP 端那四条（点赞、点踩、投币、不感兴趣）复用
既有的 `bili-protocol::app_sign`，web 端那十条不签名。因此不记版本号，
按「新增覆盖面不计入版本号」处理。

新增的是一份协议**编码**：BV 号与 av 号的互转（上表最后一行）。它此前
只存在于 Dart 的 `IdUtils`，而写操作的参数是 `aid`、调用点只有 `bvid`，
于是它第一次成为 Rust 侧的必需品。

这一面值得单独一行，是因为错的表现特别隐蔽：算错一位不会报错，只会让
请求指向**另一个稿件**——点赞点到别人头上。golden 覆盖往返、边界值
（接近 51 位上限）与**字母表的每一位**，最后一项是必须的：样本未必用上
全部 58 个字符，改一个没被命中的位置，往返测试照样全绿。

**基线那一份还活着**：`IdUtils.bv2av` 仍被几十处未迁的 Dart 路径使用。
两份实现并存期间由上面那份 golden 对照同一组样本钉住；Dart 那份随最后
一个调用点删除。同步上游时若 `IdUtils` 的字母表或掩码变了，golden 会红
——这正是它存在的意义。

写操作的请求面本身不靠 golden 冻结，靠的是 ADR-013 决策六的请求快照：
Rust 单测钉住构造出来的 `PreparedWrite`，`test/bridge/video_write_bridge_test.dart`
起桩服务端钉住**真的发出去的**那一个。

## 2026-11-13：短信极验预检覆盖 WebView（#140）

既有 iOS 原生 SDK 预检继续使用 `client_type=ios&pt=20`；Android 等
WebView 路径现在也检查 `gettype.php`，只发送 `gt`，与页面获取配置一致。
两者都使用 `NoAccount`，仅明确的 `error_34` 触发现有的一次整组注册刷新；
网络错误不当作注册失效。短信请求参数与签名未变，未修改 bili-protocol，
因此不调整其版本号或重建无关 fixture。登录请求仍随 #65 迁移。

## 2026-11-15：动态预约与投票请求面（issue #55）

预约创建/更新继续使用原有表单字段与 body csrf；动态预约按钮仍为 JSON body、
查询串 csrf。投票创建/编辑继续使用 JSON `vote_info` 与查询串 csrf；投票提交
保留 `csrf`、`csrf_token` 与查询串三处同值。新增 `CsrfIn::BodyAndQueryWithToken`
只表达这一条接口的既有请求形状，不改变签名算法，也不增加协议版本。请求字段、
内容类型、CSRF 位置和写操作不重试行为由 `bili-api::dynamic` 单测覆盖；真实登录态
响应样本尚缺，解析字段需要后续以脱敏样本复核。

## 2026-11-16：登录请求面加入，核对方向同样相反（issue #65）

登录的签名算法没有新东西（仍是 APP 签名），**新增的是参数集与两处编码**：

- `device_id` / `bili_local_id`：基线 `LoginUtils.genDeviceId` 里那句
  `Digest(bytes).toString()` **不是 md5**，`crypto` 包的 `Digest` 只是字节
  序列的包装，`toString` 即十六进制化。当成哈希实现会得到长度只有一半的
  设备号，而服务端不会因此报参数错误，只会给一个风控分支。
- `dt` 字段：基线写的是
  `Uri.encodeComponent(Encrypter(RSA(...)).encrypt(...).base64)`，于是表单
  序列化时 `%` 会被**再编码一次**（`%2F` → `%252F`），签名覆盖的也是编码
  后的值。看起来像 bug，但它是服务端实际收到的形状，去掉这一层等于改请求面。
  `password` 字段**没有**这一层，两者的差异原样保留。

核对方向与直播取流那条相同（Rust 先冻结、Dart 侧独立算一遍），原因也相同：
被复刻的不只是算法，还有参数集本身，而基线那一侧随本切片删除了。

fixture 里的 token 一律是 `fake-*` 字面量，快照只记形状不记值——登录响应
就是凭据本身，详见 `rust/crates/bili-api/tests/login_golden.rs` 的模块文档。

## 2026-11-17：用户与空间请求迁入 Rust（#56、#57）

关注分组、用户资料、历史/稍后再看与空间各列表的请求构造改由 Rust 负责，
不调整签名算法或协议版本。后续 #260 审计发现空间 APP 请求曾遗漏旧拦截器
隐式补充的签名与 access_key，修复见 2026-11-27 条目。空间专栏保留
App 主机及 `bili-http-engine` / UA；小店保留 mall 主机、APP 签名查询串、
JSON 请求体及不带 csrf 的形状。小店虽用 POST，操作仍是幂等只读。
空间 gRPC 投稿搜索与图文流保持原服务方法和分页字段；未设置的可选参数
保持省略。请求形状由 Rust 单测约束，真实账号与网关行为仍需 Phase 2 验证。

## 2026-11-18：收藏夹请求迁入 Rust（#58）

`lib/http/fav.dart` 那 34 条接口的请求构造改由 Rust 负责，参数集、主机与
固定常量沿用基线，不调整签名算法或协议版本。几处容易被当成 bug 而「顺手
修正」的形状，原样保留并有测试钉住：

- **`sortFav` / `sortFavFolder` 的 csrf 参与 APP 签名**。基线是把 csrf 放进
  同一个 map 再 `AppSign.appSign(data)`，于是 `sign` 覆盖了它。注入点因此
  从 `send_write` 前移到请求构造处（ADR-013 补充十三）。签名算法本身没改。
- **笔记列表那两条 GET 带 csrf**，放在查询串里（ADR-013 补充十四）。
- **图文收藏（`simple_action`）是 JSON 体、csrf 在查询串上**，而同一片其余
  21 条写操作都是表单体、csrf 在体里。统一成表单会让 CI 全绿而真机上回一个
  无从反推的业务错误码。
- **个人空间收藏页伪装成移动端客户端**：`build` / `version` / `mobi_app`
  / `statistics` 那一组参数，以及 `bili-http-engine: cronet` 与移动端 UA
  两条头。少一个服务端会换一套分组回来，不报错。
- **收藏夹封面用 `Uri.encodeFull` 而不是 `encodeComponent`**：它保留 `:/`
  等 URL 结构字符，换成后者会把整条地址编成不可用的串。

请求形状由 `bili-api::fav::write_tests` 与 `test/bridge/fav_bridge_test.dart`
两头约束，真实账号与网关行为仍需 Phase 2 验证。

## 2026-11-22：消息中心与私信设置的请求迁入 Rust（#63）

`lib/http/msg.dart` 里属于消息域的 19 条接口（十条只读 + 九条写）改由 Rust
构造请求，参数集、主机与固定常量沿用基线，不调整签名算法或协议版本。几处容易被当成 bug 而
「顺手修正」的形状，原样保留并有测试钉住：

- **一片横跨三个主机**：`api.bilibili.com`（三条 feed、赞的明细、消息中心
  未读数、删条目、通知开关）、`api.vc.bilibili.com`（私信未读数、已读位点、
  删会话、IM 资料、会话设置、免打扰、推送开关、举报）、
  `message.bilibili.com`（系统通知列表、已读游标、删系统通知）。基线把主机
  拼进了 `Api.*` 常量，迁移后按接口传 `base_url`；**Cookie 也按主机取**，
  取错的表现是「未登录」而不是 404。
- **三条 feed 的游标时间字段各不同名**：`reply_time` / `at_time` /
  `like_time`，而 id 字段都叫 `id`。发错的表现是服务端照样回 200，但永远
  给第一页。
- **两个 `web_location`**：三条 feed 与明细页是 `333.40164`，两处未读数是
  `333.1365`。它标识「请求从哪个页面发出」，首页红点与消息中心页不是同一处。
- **`csrf` 与 `csrf_token` 在表单体里要给两份**，同一个值、不同字段名
  （ADR-013 补充十六）。
- **删系统通知是 JSON 体 + 查询串里再带一份 csrf**，且 `mobi_app` 在体与
  查询串里都是 `android` 而不是 `web`——这条接口只认 APP 端标识。
- **删会话与私信已读位点带 WBI 签名，且签名覆盖 csrf**，注入点因此前移到
  请求构造处（ADR-013 补充十七）。`remove_session` 是仓库里第一条签名的
  **表单体**写请求，此前 WBI 签名全在查询串上。签名算法本身没改。
- **两条「写操作却用 GET」**：系统通知已读游标与私信已读位点，照搬基线
  （ADR-013 补充十八）。
- **系统通知的 `content` 是一段可能是 JSON 的字符串**，有 `web` 键时取它、
  否则原样显示。基线把解析异常吞掉，迁移后同样不报错——纯文本通知本来就
  解不成 JSON。

请求形状由 `bili-api::msg` 的单测与 `rust/crates/bili-api/tests/msg_golden.rs`
两头约束，真实账号与网关行为仍需 Phase 2 验证。

私信的**收发**走 gRPC，不在本次范围；`MsgHttp.sendMsg` 那段早已被注释掉的
REST 实现随本片删除。

## 2026-11-22：私信（IM）的 gRPC 迁入 Rust（#63）

`lib/grpc/im.dart` 那 17 个方法改由 Rust 构造请求、解帧与解码，方法路径、
请求字段与固定常量沿用基线，不调整帧格式或协议版本。几处容易写错的形状，
原样保留并有测试钉住：

- **服务名与消息 package 对不上**，两组都有：`ImInterface` 这组的服务名是
  `bilibili.im.interface.v1`（**单数**）而消息 package 是
  `bilibili.im.interfaces.v1`（复数）；`im` 这组的服务名末段是**小写**的
  `im`。service 定义不在描述符里（ADR-012 决策四），拼错的表现是 gRPC
  状态 12，看着像「接口下线了」。十七条路径在
  `test/bridge/im_bridge_test.dart` 里逐条钉住。
- **拉会话消息的 `dev_id` 写死 `'1'`**，而发私信的 `dev_id` 是**每次一个
  UUID**。前者只是占位，后者是服务端的去重键——两者同名不同义。
- **私聊的 `session_type` 固定 1**，在五处出现；`receiver_type` 固定 1
  （发给人不是群）；`new_face_version` 固定 1。
- **首屏不发空的 `pagination_params`**。给一个 offsets 为空的分页参数与
  「从头开始」不是一回事，所以没有游标时整个字段不发。
- **会话时间戳是微秒**（`Session.timestamp`），而消息时间戳是**秒**
  （`Msg.timestamp`）。同一片里两个单位，协议如此。
- **`vip_info` 是一段 JSON 字符串**而不是子消息，昵称染色要先把它解开。
- **三条投影规则下沉到 Rust**（AGENTS.md §2）：头像三件套按**图层位置**取
  （第 0 层主图、第 1 层挂件、最后一层认证标，服务端没有任何字段标注）、
  认证标的 `LocalRes` 3/4 映射成 0/1、折叠入口的会话类型映射成二级页
  类型。**第三条的两个枚举数字几乎每行都不同**，拿会话类型直接当页面
  类型用会打开另一个列表且不报错。

写操作定级（gRPC 无 csrf，ADR-013 决策七）：`SendMsg` 是唯一的
`Unsafe`，`KeywordBlockingAdd` 是 `Verifiable`，其余七条 `Idempotent`。

请求形状由 `bili-api::grpc_im` 的单测、
`rust/crates/bili-api/tests/grpc_im_golden.rs` 与
`test/bridge/im_bridge_test.dart` 三头约束，真实账号与网关行为仍需
Phase 2 验证。

## 2026-11-27：恢复空间与话题 APP 请求的隐式鉴权与签名（#260 / #288）

旧 `AccountManager.onRequest` 会给 `app.bilibili.com` 的非空查询串先补入
所选账号的非空 `access_key`，再补 `appkey` / `ts` / `sign`，并跳过
Web Cookie。此前只迁移各调用点的显式参数，遗漏了这一层拦截器行为；
不是「基线从未签名」，也不能以当前匿名网关仍接受未签名请求代替迁移一致性。

本次在 Rust 请求构造中恢复以下 12 条接口的 APP 签名与 token：
空间主页、投稿视频游标、充电专属、合集、列表、追番、漫画、专栏、投币列表、
点赞列表、话题顶部、发布页话题搜索。`access_key` 为 null 或空串时整条省略；
有值时在签名前加入，分页游标、排序和可选来源稿件一起纳入签名。
签名算法与公开客户端标识不变，时间由宿主按次注入。

账号选择沿用 `ApiType`：空间相关走主账号，话题顶部走推荐账号，话题发布
搜索走主账号。Dart APP 上下文不加载 Cookie，Rust 发送边界同时移除 Cookie
字段和同名请求头，Web 路径保持原有 Cookie 行为。

同参数匿名对照：空间主页与投稿游标未签名为 `-400`，加签后为 `0`。
其余十条没有在本次样本中出现因签名而改变的返回码（七条为 `0`，三条为
资源类错误），仍按旧拦截器补齐签名与身份。独立构造的签名期望和传输桩
验证匿名/空 token/假登录 token；真实登录态和设备表现留到 Phase 2。

## 2026-11-28：音频 listener 五条 gRPC 迁入 Rust（#203）

`PlayURL`、`Playlist`、`ThumbUp`、`TripleLike`、`CoinAdd` 仍走
`/bilibili.app.listener.v1.Listener/`，请求字段与旧 `lib/grpc/audio.dart`
一致：`PlayerArgs` 的 qn=80、fnval=4048、force_host=2、voice_balance=1，
列表分页 page_size=20。gRPC 身份仍为 main 账号，不注入 Cookie/csrf。
点赞按置为语义只在确定未发出时重发；三连和投币定级为可判定，
当前未接发前查询，故一次也不重发。匿名
`PlayURL` 实测返回 -101，登录态回归列于 QA M37。

## 2026-11-28：动态富文本按需图片迁入 Rust（#150）

`/x/polymer/web-dynamic/v1/detail/pic` 保留 `id` 与
`web_location=333.1368` 两个查询参数；Rust 接管请求和响应解析，
`data: null` 仍按成功且无图处理。缺少 `src` 的图片不进入预览列表。

## 2026-11-30：投屏取流迁入 Rust（#390）

`/x/tv/playurl` 的请求构造从 `VideoHttp.tvPlayUrl` 搬到
`bili_api::tv_play_url`，参数与基线逐个一致。仍走 `api.bilibili.com`、
仍按 video 账号带 Cookie 与账号头（基线由拦截器补），APP 签名照旧由
调用点自己做而非拦截器。`object_id` / `playurl_type` 的 UGC/PGC 二选一
从 `VideoDetailController.onCast` 收进 Rust。匿名请求实测 `code 0`，给到
720P 整段流。DLNA（局域网协议，非 B 站协议）不在本表范围。

## 2026-12-01：编辑资料三条接口迁入 Rust（#458）

取资料、改资料、上传头像从 `lib/pages/member_profile/view.dart` 搬到
`bili_api::profile`，参数与基线逐个一致（HD 客户端那组 `android_hd` /
`2001100` 固定参数与 HD appkey，APP 签名）。取资料走 app 域、不带 Cookie；
改资料在 api 域，Cookie 与 `access_key` + APP 签名两样都带；上传头像
csrf 在查询串。与基线不同的一处：multipart 的文件名是固定的 `upload`
（基线是本地文件名），服务端是否按扩展名判类型未验证。都没有登录态真机
验证。


## 2026-12-02：发布 / 转发 / 编辑 / 删除动态与评论区开关迁入 Rust（#489）

`/x/dynamic/feed/create/dyn`、`/x/dynamic/feed/edit/dyn`、
`/x/dynamic/feed/operate/remove`、`/x/v2/reply/subject/modify` 从
`DynamicsHttp` / `MsgHttp` / `ReplyHttp` 搬到 `bili_api::dyn_publish`，
`dyn_req`（`scene` / `option` / `upload_id` / `contents` / `topic` /
`attach_card`）与 `web_repost_src` 的形状与基线逐键一致，正文节点与
`scene` 等规则在 `bili_domain::dyn_publish`。全部落主账号；发布、删除的 csrf
在查询串，评论区开关在表单体，编辑接口的 csrf 与 `w_dyn_req.*` 一起在 WBI
签名覆盖的查询串里（与基线 `WbiSign.makSign` 同）。与基线不同的两处：删除
不再带从没有调用点传过的 `dyn_type` / `rid_str`；`biz_id`、`raw_text` 缺值时
发空串而不是 `null`。都没有登录态真机验证。


## 2026-12-04：直播写操作迁入 Rust（#563）

`LiveHttp` 剩下的写接口（`/msg/send`、`likeReportV3`、`AddShieldKeyword` /
`DelShieldKeyword`、`/liveact/shield_user`、`dMReport/Report`、
`/av/v1/SuperChat/report`、`set_fav_tag`、`index/feedback`）搬到
`bili_api::live_write`，字段与基线逐键一致；举报理由表在 `bili_domain::live`。
账号按接口表：点赞上报落 `heartbeat`（csrf 也取它的，并且在 WBI 签名覆盖的
表单里），不感兴趣落 `recommend`，其余落主账号。与基线不同的两处：发弹幕的
体从 dio `FormData`（multipart）改成 urlencoded 表单，字段不变；无调用点的
`/liveact/user_silent` 删掉没迁。都没有登录态真机验证。


## 2026-12-09：视频发弹幕迁入 Rust（#766）

`/x/v2/dm/post`（基线 `DanmakuHttp.shootDanmaku`）搬到
`bili_api::danmaku_send`，urlencoded 表单、Cookie 鉴权、`csrf` 在表单末尾，
落主账号（接口表里没有这条）。字段与顺序同基线：`type oid msg mode bvid
progress color fontsize rnd colorful checkbox_type csrf`，值为空的键不出现；
渐变彩色时 `color=16777215`、`colorful=60001` 等取值规则在
`bili_domain::danmaku_send`。与基线不同的一处：UP 主在自己的视频里勾了「带
UP 身份标识」时多带 `checkbox_type=4`（基线有参数、没有调用点），不勾时与
基线逐字段一致；`data` 为 `null` 时按成功处理（基线会抛）。没有登录态真机
验证。


## 2026-12-15：番剧本集点赞 / 投币 / 收藏状态迁入 Rust（#905）

`/pgc/season/episode/community?ep_id=`（基线 `VideoHttp.pgcLikeCoinFav`）加到
`bili_api::pgc::fetch_episode_community`，载荷在 `data`，字段 `like` /
`coin_number` / `favorite` / `is_original` 原样收数（数字容浮点，解析在
`parse_episode_community`），怎么点亮按钮在 `bili_domain::video_action::pgc_actions`。
不在账号表里，落主账号。fixture 是手写的形状样例（`tests/fixtures/pgc/episode_community.*`），
没有登录态真机验证。番剧页的三连同时补上基线的 origin / `bangumi/play/ss…` referer /
桌面 UA 三个头（`bili_api::video_write::pgc_triple_request` 本身不变）。


## 2026-12-17：粉丝勋章管理与直播间自动佩戴（#1006）

上游 PiliPlus `6a1090102` 新增的七条直播域接口加到 `bili_api::fans_medal`：
`fansMedal/panel`（`page` / `page_size`，`room_id` / `target_id` 给了才带）、
`fansMedal/user_medal_info`（`uid` / `up_uid`）、`labs/ConfigPlugs` 三条 GET，
`fansMedal/wear`（`medal_id`、`target_id=0`、`room_id=0`）、`fansMedal/take_off`、
`fansMedal/web_room/del_medal`（`medal_id`）、`labs/EditPlugs`（`key` / `status`）四条表单写，
都带 `csrf_token` + `csrf`（`CsrfIn::BodyWithToken`）。删除定为 `Unsafe`、其余写为
`Idempotent`。都不在账号表里，落主账号。fixture 是按上游模型手写的形状样例
（`tests/fixtures/fans_medal/`），请求面由 `tests/fans_medal_golden.rs` 的记录传输桩钉住；
没有登录态真机验证。与上游的一处差别：进直播间判断自动佩戴取的是主账号的
`user_medal_info`，不是「记录观看」槽位的 `getInfoByUser`（理由见
`app-slint/src/live_room/medal.rs`）。
