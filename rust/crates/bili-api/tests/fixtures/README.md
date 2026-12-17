# golden fixture 的来源约定

**默认假设：这里的样本是手工构造的，没有真实响应作依据。** 只有下表显式
列出的几份取自真机/匿名抓取再脱敏；没列到的一律按「没有真实样本」对待。

## 为什么要把这件事写下来

手工构造的 fixture 会把**作者当时的类型假设一起冻进测试**，而那正是它该
拦住的东西。#161 的第三条 bug 就是这么漏到真机的：满级账号的
`level_info.next_exp` 服务端实际发的是字符串 `"--"`，当初那份
`user/user_info_max_level.raw.json` 里按「它当然是个数字」填的是 `0`，
于是真机上会炸的那一种形状正好被挡在测试之外，CI 全绿。

所以读 fixture 时要分清两件事：

- **它能证明的**：给定这份字节，解析结果是这样，重构不许改变它。
- **它不能证明的**：线上真的会发这种字节。构造样本对**字段类型**的断言
  只是作者的假设，不是证据。

发现某个字段的真实形状与假设不符时，改 fixture 并补一条回归用例，不要只改
DTO——否则下一个人照着同一份 fixture 又会猜回去。宽松解析的判据见
`crates/bili-api/src/lenient.rs` 的模块文档。

#271 是这条的第二个例子，而且比 #161 更难发现：`ogv_watch_progress.pgc`
里的片头片尾按「它当然和降级接口放在同一个地方」构造，放进了
`video_info.clip_info_list`。真实的 playview 把它放在外层
`video_extra.clip_info` 且类型是整数，`video_info.clip_info_list` 恒为
null——于是「番剧从来不跳片头」这个必现的线上故障，被一份自洽的构造样本
挡在了测试之外，CI 全绿。**构造样本连字段的「位置」都是假设**，不只是
类型。

## 有真实来源的那几份

| 位置 | 哪些是真的 | 其余 |
|---|---|---|
| `play_url/` | UGC 样本取自真机真实响应并脱敏；`clip_segments.pgc-fallback` 取自 2026-11-26 匿名抓的 `/pgc/player/web/v2/playurl` 并脱敏（地址、时长外的业务 id 已替换，`durl` 只留一条、`support_formats` 只留三档）；`ogv_watch_progress.pgc` 的 `video_extra.clip_info` **形状**（整数 `clip_type`、位置在外层）取自同日的真实 playview 响应 | PGC / PUGV 的其余部分为构造样本；`clip_segments.pgc-fallback` 里的 `current_watch_progress` 是构造值（匿名抓到的是 0，那样覆盖不到降级接口的进度路径） |
| `reply/` | `reply_list_paged`、`reply_reply` 取自**匿名**抓的真实响应并脱敏（rpid/oid/mid 等已替换） | 其余构造 |
| `video_page/` | `play_info`、`note_list` 取自真实响应并脱敏 | `ai_conclusion`、`play_info_rich` 手工构造——那两段要登录态才拿得到，匿名是 `code -101` |
| `space/` | 合集与列表取自真实响应再脱敏 | 投稿搜索那条手工构造 |
| `search_default/` | 2026-11-29 **匿名**抓的真实响应（首页默认搜索词，WBI 签名），脱敏：`seid`、`id` 换假值，词本身（是一位 UP 主的昵称）换成「某个搜索词」 | 只有一份；`data: null` 与空串由 `search` 模块的单测覆盖（#361） |
| `video_rcmd/` | 三份都是 2026-11-29 **匿名**抓的真实响应（Web、桌面、App 三种推荐来源），脱敏：稿件 id、cid、mid、昵称、标题、简介、封面 / 头像 / 首帧地址、uri 全部替换，删掉 `track_id` / `report_flow_data` / `av_feature` 等追踪字段；推荐理由与分区名保留 | 匿名态下没有「已关注」样本，那条分支由 `video_rcmd` 的单测覆盖 |
| `tv_play_url/` | `ugc.raw.json` 是 2026-11-30 **匿名**抓的 `/x/tv/playurl` 真实响应（#390），脱敏：CDN 地址整条换成文档地址段；裁掉 `qn_extras` / `support_formats` / `telecom_ext` | `backup`、`empty_url` 手工构造；`request.json` 是独立 Python 算的签名期望，非响应 |
| `grpc/` | `dm_segment.frame.bin` / `.payload.pb` 是 2026-11-13 匿名请求 app 网关的真实响应，投影后重建单帧（详见该目录 README） | `metadata.baseline.json` 是人工占位值 |

明确记录为**全部手工构造**的：`fav/`、`history/`、`msg/`、`pgc/`、`user/`、`profile/`、
`login/`、`grpc_im/`、`fans_medal/`。其余目录没有留下来源说明，按默认假设处理。

## 怎么抓一份真实样本

匿名也能抓到的接口比想象中多，构造之前先试一次。两个容易卡住的地方：

- **先取 `buvid3`。** `https://api.bilibili.com/x/frontend/finger/spi` 返回
  `b_3`/`b_4`，当 cookie 发出去。少了它 `/ogv/player/playview` 一律
  `code -400`——#271 第一次探查就卡在这里，误以为这条接口非登录不可。
- **WBI 签名按 `crates/bili-protocol/src/wbi.rs` 那套来**，`img_key`/`sub_key`
  取自 `/x/web-interface/nav`（匿名可取）。请求头带上 `User-Agent` 与对应
  页面的 `Referer`。

拿到之后按下面脱敏，再按本文件的表登记它「哪些是真的」。

## 脱敏

取自真实响应的样本一律脱敏后入库：CDN 地址、稿件 id、昵称、mid、评论 id
全部替换，仓库不保留未脱敏原件。响应体本身不含凭据（凭据在请求头）。

## 还没做完的

逐字段核对真实形状目前只做到了 `user.rs` / `login.rs`（issue #166）。其余
模块的 `Option<i64>` 仍然只有构造样本背书，新增字段时请按上面的判据自己
判一次，别照抄邻居。

## APP 只读鉴权回归（#260 / #288）

`app_read_auth.json` 是手工构造参数的签名期望，不是线上响应：12 条接口加
话题搜索第三页，分别记录匿名与假 token `test-access-key` 的完整参数串。
签名由独立 Python `urllib.parse.quote`（保留 `-_.!~*'()`）与 `hashlib.md5`
计算：补 token（若非空）、公开 appkey 和固定 ts，按键排序、编码后拼接，
追加公开 appsec 后取 MD5。没有真实用户凭据、昵称、CDN 或稿件样本。
测试同时验证空 token 等价匿名，且 token 本身参与签名。
