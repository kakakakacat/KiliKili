# 直播 HLS 官方字幕提取可行性（#849）

日期：2026-12-14。关联 [#842](https://github.com/kakakakacat/KiliKili/issues/842)、
[#843](https://github.com/kakakakacat/KiliKili/issues/843)、
[#849](https://github.com/kakakakacat/KiliKili/issues/849)。
仓库基线 `9e52ca904`。本文只记录调研证据和建议，不改变播放器支持范围；
当前产品仍只旁读 HTTP(S) FLV，HLS 不显示官方字幕。

## 结论

公开赛事直播的 **TS AVC / HEVC 和 fMP4 AVC / HEVC / AV1 都含官方字幕**。
前次 TS 空响应属于未取得有效样本，不能判定 TS 没有字幕。
字幕位于视频码流中，不是独立字幕轨，也不是清单上的字幕 rendition。

**现有 libmpv stream callback 不能直接旁读 HTTP HLS 子分片。**
本机 0.42.0 回放和 0.41.0 / 0.42.0 源码都支持这一结论。
推荐后续另开实现切片，评估 Rust 内的环回 HTTP 转发：重写清单引用，
每个实际下载的分片同时交给播放器和字幕解析器，沿用 HLS 解复用器。
这能避免独立拉第二路视频，但本次只验证了本地分片回放，未实现线上代理。
若不接受本地服务，首版继续只支持 FLV；把 HLS 拼成单个连续字节流或维护
mpv / FFmpeg 补丁均需额外承担时间轴与平台维护成本，不建议直接扩大支持声明。

## 取样与脱敏

macOS arm64；Homebrew mpv / libmpv 0.42.0，FFmpeg / ffprobe 9.0.2。
未登录，通过公开赛事直播短号 `6` 的 `getRoomPlayInfo` 取流；
声明 protocol=0,1、format=0,1,2、codec=0,1,2、platform=web、ptype=8、qn=10000，
服务端实际给出 qn=250。实验不使用账号 Cookie。
这是调研样本请求，不替代应用内带 WBI 的取流协议。

首轮各路线取清单末尾最多四个分片，非同步起止，不能用计数比较编码间覆盖率。
全部 HTTP 200，ffprobe 成功解复用音视频。下表字节数包含 fMP4 初始化段。

| 路线 | 分片数 | 字节数 | 标识数 / 解析更新数 | 不同 sub_id 数 | type=1 / type=0 |
|---|---:|---:|---:|---:|---:|
| TS AVC | 3 | 738276 | 18 / 18 | 4 | 15 / 3 |
| TS HEVC | 3 | 500268 | 18 / 18 | 4 | 15 / 3 |
| fMP4 AVC | 4 | 351680 | 5 / 5 | 2 | 4 / 1 |
| fMP4 HEVC | 4 | 223319 | 5 / 5 | 2 | 4 / 1 |
| fMP4 AV1 | 4 | 158895 | 4 / 4 | 2 | 3 / 1 |

TS 清单有 PROGRAM-DATE-TIME、MEDIA-SEQUENCE，每段约 3 秒；fMP4 有 EXT-X-MAP、
MEDIA-SEQUENCE、EXT-X-START、EXT-BILI-AUX，每段约 1 秒。
后续复跑中 fMP4 AVC 还曾返回 master playlist；探针限深跟随首个 variant，
不模拟自适应切流。本次未出现 KEY、BYTERANGE 或 DISCONTINUITY。不能据此断言其他房间没有这些形态。
单个有效分片也可能没有字幕：例如 fMP4 AVC / HEVC 各有一个分片标识数为零，
但前后分片都有。必须区分请求失败、空响应、解复用失败、有效媒体的观察窗口内无更新，
不能把任何一种直接等同“房间永久无字幕”。

只提交结构计数和算法，不提交 CDN / 签名 URL、原流、字幕正文或原始 sub_id。
实验原流和详细探针日志只用于本机临时分析。

## 封装与修订

解析采用“容器解复用 → 视频包 → 有边界的码流单元 → 载荷 → UTF-8 JSON 数组”，
不是在整个网络块上搜索字符串。首轮原始标识计数与解析数一致。

- TS：188 字节传输包，经 FFmpeg 解成视频 PES / AVPacket，视频包为 Annex B。
  AVC 字幕在 NAL type 6 的 SEI payload type 5；HEVC 在 prefix SEI NAL type 39、
  payload type 5。先移除 emulation-prevention 字节，再按 SEI 长度取载荷。
- fMP4：EXT-X-MAP 初始化段提供轨道和 sample entry；媒体为 moof + mdat，
  由 sample table / trun 确定样本边界与时间。AVC / HEVC 样本均为四字节长度前缀 NAL，
  字幕 SEI 与 TS 相同。不能直接拿 FLV tag 解析器读分片。
- 上述 SEI type 5 的 16 字节 user-data 标识恰为 ASCII `BILILIVESUBTITLE`，
  后面紧跟 JSON 数组，包含 type、sub_id、sub、ot_ms、dt_ms。
- AV1：OBU type 5（metadata），metadata_type=7；其后观察到一个 LEB128 长度，
  值等于后续标识与 JSON 的字节数，末尾另有 0x80 trailing bits。
  首轮该长度为 108、140 或 152。这里是观察到的厂商封装，不能当作标准字幕元数据。
  [AV1 规范](https://aomediacodec.github.io/av1-spec/)只定义 metadata 框架，
  未规定这份 JSON。探针用于核实边界，生产解析还需严格校验内层长度与尾部位。

TS 两条路线都看到了同 ID 的 `1,1,…,0` 修订序列：两句完整序列分别 8 和 5 次更新；
采样边界还有仅定稿或仅初稿的 ID。fMP4 AVC / HEVC 的窗口更短，含上句定稿及下句修订；
AV1 看到了 `1,1,0`。这与 #843 按 ID 更新、type=0 定稿的策略一致，
但不是官方协议保证；不能按每条更新追加新句，也不能因定稿未在窗口出现而丢弃初稿。

## 时间戳映射

五路视频轨 time_base 都是 1/90000。TS 来自 PES PTS / DTS，fMP4 需要
`tfdt + sample duration + composition offset`，不能只读分片序号或累加 EXTINF。
首轮字幕包 PTS−DTS：AVC 最高约 166.7ms，HEVC 最高约 333.3ms，AV1 为零。
因此字幕携带时间必须取 PTS，而非 DTS。

全部更新 `ot_ms` 在 −4090 至 −654ms、`dt_ms` 在 300 至 3440ms；
`ot_ms + dt_ms` 全小于零（TS：−1434 至 −231ms；fMP4：−650 至 −260ms，
AV1 上界 −354ms）。同 ID 的 `PTS + ot_ms` 并不固定：
首轮 TS 最大漂移 223ms，fMP4 AVC / HEVC 约 0.667ms，AV1 约 160.333ms。
不能把第一次修订算出的起点永久锁死，也不能在携带帧到达时按该公式立即清空字幕。
建议沿用 #843 / #848 的携带帧发布、定稿优先、迟到阅读时间与积压淘汰策略，
但这仍须映射到同一条播放时钟后再判断。

本地原样分片回放（vo=null、ao=null、软解）中：

| 路线 | demuxer-start-time（秒） | 初次取到 time-pos（秒） |
|---|---:|---:|
| fMP4 AVC | 2556918.970667 | 0.121 |
| TS AVC | 75379.302089 | 0.096 |

这些数值是说明原点差异的结构数据，不是可跨会话复用的偏移。
**把原始媒体 PTS 毫秒直接喂给只比较 time-pos 的 Timeline 会永远等不到。**
连续区间内可先以 `media_pts − demuxer_start_time` 建立候选映射；
本次只验证原点差异与播放时钟推进，未逐帧证明线上音画字幕同步。
TS 33 位 PTS 回绕、mpv 时间戳修正、重连或 DISCONTINUITY 后应新建 epoch 并重新标定，
不能用 PROGRAM-DATE-TIME 直接替代媒体 PTS，也不能跨路线共享 sub_id 水位。

## libmpv 能否复用同一路数据

临时 ctypes 探针注册 `probe://`，将清单交给 libmpv；清单引用改为本机环回 HTTP，
响应体为下载分片的原始字节。fMP4 AVC 播放时钟推进约 4 秒，TS AVC 推进超过 7 秒。
HTTP 子请求分别为 init + 4 个 m4s、3 个 ts；自定义协议只收到顶层清单的一次 open。
子请求均保留指定 UA 与 Referer，并带 `Range: bytes=0-`。
这证明可通过环回 HTTP 给 mpv 供给分片，不证明线上转发、取消或重连已完成。

反例：把 EXT-X-MAP 和分片改为 `probe://child/...`，初始化段无法打开、HLS 解复用失败，
没有 time-pos。随后 open 回调出现各个 m4s，是 mpv 把失败清单按普通播放列表逐项打开，
各项又因缺初始化段失败。**不能只数回调次数，就把这种回退误报为 HLS 接管成功。**

上游源码路径解释了实验结果：

- [mpv stream_cb API](https://github.com/mpv-player/mpv/blob/v0.42.0/include/mpv/stream_cb.h)
  注册的是 mpv 自己的流协议，未提供视频包或 FFmpeg 全局 HTTP 旁读接口；回调中不能
  调用同实例 libmpv API，cancel 从另一线程调用且不可阻塞。
- [mpv 0.41 demux_lavf](https://github.com/mpv-player/mpv/blob/v0.41.0/demux/demux_lavf.c)
  的 nested_io_open 最终交给默认 FFmpeg I/O。
- [mpv 0.42 demux_lavf](https://github.com/mpv-player/mpv/blob/v0.42.0/demux/demux_lavf.c)
  增加 libcurl 子请求路径，仍不转到应用注册的 stream callback。
- [FFmpeg 9 HLS](https://github.com/FFmpeg/FFmpeg/blob/n9.0/libavformat/hls.c)
  自己打开清单、初始化段和媒体分片。应用无权通过当前 libmpv 公共 API 替换它的 io_open。

0.39 移动端包、其他桌面发布包及不同 FFmpeg 构建未实测；不能把本机版本当成五端统一环境。
抽样 ffprobe 只有音视频轨。没有证据说明现有 sid / 普通字幕轨能直接暴露该载荷。

## 接入建议与故障边界

后续实现应把容器与码流解析、去重、修订、时钟映射、epoch 和候选流规则放进
`rust/crates/`；Slint 胶水只绑定播放器、平台网络与渲染。已有 FLV Timeline 可复用，
但必须提供映射后的 PTS，不能只放宽 supports 的后缀判断。

| 场景 | 必须处理的行为 | 本次证据 / 限制 |
|---|---|---|
| 同路数据 | Rust 代理对一个分片只发一次上游请求，原样转发并旁读；重试 / Range 按资源与范围去重 | 本地 HTTP 回放成功；未实现生产代理 |
| 清单引用 | 重写 variant、MAP、segment、KEY 等 URI，按最终响应 URL 解析相对路径；保留签名查询，不擅自给每个子 URI 追加主清单查询 | 取样有相对引用与 MAP；观察到 master；自适应变体选择、加密、字节范围未测 |
| 请求头 | 沿用媒体 UA、Referer；需要 Cookie / Range 时按上游来源约束转发，不能把环回 Host 当成 CDN Host | 本地证实 UA、Referer、Range 传递；Cookie、重定向未测 |
| 取消与背压 | 换流、退出、断网时取消清单轮询、下载、队列与客户端响应；使用有界缓存，关闭连接唤醒等待读者 | API 约束已查；本次无活跃网络取消实测 |
| 重连 | 刷新签名取流与重新选择 CDN；失败通知携带流身份；切换后的旧请求不能写入新 Timeline | 设计建议；线上长播和过期签名未测 |
| 切画质 / 换房 | 每次选流建新 generation，清空旧字幕与 ID 水位、解析器、init、偏移；迟到请求按旧身份丢弃 | 设计建议，未改播放器 |
| 时间不连续 | DISCONTINUITY / SEQUENCE、init 或轨道时间基变化、PTS 回绕分别识别；重建映射，暂停时按播放时钟冻结 | 实际样本未遇到不连续；不能宣称支持 |
| 异常输入 | 限制清单、box / PES / NAL / OBU / JSON 与缓存大小；旁读失败不破坏转发字节；不记录文本或签名 | 探针是有限样本分析器，不是生产级防御解析器 |
| 本地服务 | 仅环回绑定、每会话不可猜路径、资源白名单，不提供任意 URL 转发；平台网络策略需分别验证 | 探针只回放固定本地资源，未实现上游代理 |

替代方案：自管 HLS 下载并将 init + 媒体拼成连续 fMP4 / TS 交给 stream callback，
能避开子请求，但需要自行维护滑窗、重试、Range、init 切换与 discontinuity；
本次未验证持续播放。另一种是在 mpv / FFmpeg 内部加 I/O 或包旁读接口，
代价是五端构建与补丁维护；独立下载第二路字幕视频则增加请求量且更难同步，不推荐。

潜在性能风险：高码率分片复制、解析与代理背压可能增加延迟或卡顿。
按仓库约定，本次没有测帧耗时、内存、功耗或温度；后续性能专项需在 Android 低端机、
iOS 实机和桌面大码率场景验证。

## 复现

仓库根目录运行（Python 3、ffprobe；可选与本机架构匹配的 libmpv）：

```sh
python3 tool/live-hls-research.py > /tmp/hls-summary.json
python3 tool/live-hls-research.py --mpv-lib /opt/homebrew/lib/libmpv.2.dylib > /tmp/hls-mpv-summary.json
```

`--room-id` 可指定公开房间。默认匿名请求，无字幕正文输出；网络和详细播放器日志仅在
自动清理的临时目录内。输出 samples 区分 HTTP / 空体，analysis 区分无完整样本、
解复用失败和有效窗口内无更新。直播内容在变化，计数不会与本文恒等；
必须在有官方字幕的直播时段运行。探针只覆盖本次观察的普通媒体清单、未加密分片、
四字节 NAL 长度；master 最多跟随三层首个 variant，不测试自适应选择，
不支持加密、byte-range 或 LL-HLS parts。
第二轮独立取样五路更新数为 23、23、10、10、8，再次解析成功；
最终在线复跑五路均为有效音视频但窗口内零更新；最终解析器回放首轮临时样本仍得
18、18、5、5、4，说明空窗口与解析失败能分开报告。可选回放只检验 AVC fMP4 / TS 与自定义协议反例；只按正常音视频播放时钟推进判断成功，
不把回调出现本身当作成功。本次不新增 CI 门禁，也不做 UI 或人工五端回归。
