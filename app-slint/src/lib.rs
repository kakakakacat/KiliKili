//! KiliKili 的 Slint 宿主（RFC-0001 §4、§7.2，issue #334 / #335）。
//!
//! 调试用的环境变量（都不设时就是普通启动）：
//!
//! - `KK_WINDOW_POS=x,y`：窗口开在这个物理像素位置，并且**不激活**。开发机
//!   上常有人在主屏用着，默认开窗会抢走焦点（AGENTS.md 外的本机约定，见
//!   `spikes/slint-glass/shot.ps1`）。
//! - `KK_SNAPSHOT=路径`：启动 `KK_SNAPSHOT_MS` 毫秒（默认 6000）后用
//!   `take_snapshot` 自己出一张 PNG 然后退出。截屏在多屏、全屏游戏、DPI
//!   缩放下都不可靠，让程序自己出图最稳。
//! - `KK_SCROLL=n`：出图前把当前标签的列表滚下去 n 屏，用来验到底加载。
//!   详情页开着时滚详情页（验评论区，#385）。
//! - `KK_TAB=n`：启动时打开第 n 个标签（0 起，默认 1「推荐」；4 番剧、
//!   5 影视）。
//! - `KK_ZONE=n`：分区页启动时选中第 n 个分区（0 起，默认 0「全站」），
//!   配合 `KK_TAB=3` 验 PGC 分区。
//! - `KK_LIVE_AREA=n`：直播页的顶部入口回来后选中第 n 个（0 是「推荐」），
//!   配合 `KK_TAB=0` 验分区列表与排序标签。
//! - `KK_TOUCH=1`：按触屏设备出界面（#346 的卡片档位），在桌面上验 Android /
//!   iOS 的外观；`KK_TOUCH=0` 反过来。
//! - `KK_PAGE=n`：启动后打开第 n 个二级页（1 每周必看、2 入站必刷，#359）。
//! - `KK_SERIES_PICKER=1`：配合 `KK_PAGE=1`，出图前打开期号弹窗。
//!   `KK_PAGE` 另有 3 搜索页、4 搜索结果页（#364）。
//! - `KK_SEARCH=词`：配合 `KK_PAGE=3` 填搜索框（验联想词），配合
//!   `KK_PAGE=4` 直接打开结果页（验标签与筛选）。
//! - `KK_SEARCH_FILTERS=1`：配合 `KK_PAGE=4`，出图前展开筛选浮层。
//! - `KK_STORE=路径`：本地存储用这个文件，出图时别碰真实的搜索历史（`store.rs`）。
//!   错误日志（#614）也跟着放到同目录；`KK_NAV=…:error-log-demo|error-log-read|error-log-clear`
//!   记一条 / 读出 / 清空（`error_log.rs`）。
//! - `KK_PLAY=<bvid>`：启动后直接打开全窗口播放页（#370），`KK_PLAY_CID`
//!   指定分 P；`KK_PLAYER_LOG=1` 每秒打印一行后端报告的播放位置；
//!   `KK_PLAY_PAUSE_MS=n` 播到 n 毫秒暂停一次（出图时露出控制层）；
//!   `KK_MPV_LOG=路径` 把 mpv 自己的日志写进这个文件（着色器编译错误等）；
//!   `KK_PLAY_SWITCH=n` 播到 4 秒时切到清晰度菜单第 n 项一次；
//!   `KK_PLAY_STEPS=毫秒:动作,…` 按时间点依次切超分档 / 清晰度 / 分 P、进出全屏、
//!   暂停、读回窗口出图（动作见 `player/steps.rs`）；
//!   `KK_PLAYER_PROBE=路径`（配 `KK_PLAYER_PROBE_MS`，默认 8000）把**窗口
//!   framebuffer 里真正呈现的那一帧**读回存图——`take_snapshot` 可能走另一条
//!   渲染路径，不能证明窗口上看得到视频。
//! - `KK_WEB=<url>`：启动后直接打开一页内置网页（#661）。
//! - `KK_VIDEO=BV号`：启动后直接打开这条视频的详情页（#369）。
//!   `KK_DETAIL_TAB=1` 进详情页直接停在评论标签；`KK_REPLY_THREAD=n` 评论
//!   首屏回来后打开第 n 楼的楼中楼（#382）。
//! - `KK_NAV=毫秒:动作,…`：按时间执行导航，验换片与停播（#373）。动作：
//!   `video=BV号`（压栈打开）、`replace=BV号`（原地换，合集）、`part=n`（选第
//!   n 个分 P，0 起）、`fullscreen`（切全屏）、`back`、`submit=文本`（当作在搜索框
//!   回车，验视频链接 / BV 号直跳，#378；文本里不能有逗号）。例：`KK_NAV=6000:video=BV1xx,14000:back`。
//!   `speed-step=±1`（倍速换档，同 `,` / `.`）、`long-press=1|0|demo`（长按倍速按下 / 松开 / 摆样子出图，#399）。
//!   `pan=x0/y0/x1/y1`（触屏手势，#401：在播放区内从 (x0,y0) 分十步滑到 (x1,y1)，
//!   不松手，留着提示出图）、`pan-end`（松手）、`double-tap`（触屏双击，#862 起只暂停 / 继续）；坐标是
//!   播放区内的逻辑像素，播放区尺寸按窗口算（全窗口播放页 `KK_PLAY`）。
//!   `sponsor-post` 打开空降助手的提交面板（#388）；`sponsor-toggle` 切空降助手开关
//!   （会写进存储，出完图再切回来）；`desc-link=网址` 当作点了简介里的这条链接（#531）；`cast` 打开投屏页（#391，
//!   播放器拿到流之后才有效，会真的在局域网里搜设备）。`share=动作` 分享菜单（#389）：
//!   `menu` 弹出菜单，`copy` / `copy-precise` / `open-external` / `system` 直接执行。
//!   `login` 打开扫码登录页（#408），`login-cookie` 再切到 Cookie 标签，
//!   `login-tab=n` 切到第 n 个标签（0 扫码、1 Cookie、2 密码、3 短信，#410），
//!   `cookie=文本` 用这段 cookie 登录，`login-save=路径` 把二维码存成 PNG（#536）；
//!   `accounts` 打开账号管理页（#409），`account=动作` 操作它（见
//!   `accounts::debug_run`，`assign=槽位:第几个` 的冒号与 `KK_NAV` 的分隔不冲突，
//!   只按第一个冒号切）。
//!   `settings` 打开设置首页，`settings-…` 见 `settings::debug_run`（#615）。
//!   `devices` 打开登录设备页，`log=n` 打开
//!   第 n 种日志（0 登录记录、1 硬币记录、2 经验记录，#412）。
//!   `mine` 打开「我的」页，`incognito` 点一下它的无痕按钮（#421；横条用
//!   `KK_MINE_TABS=favorite,history,later,sub` 选）。
//!   `history` 打开观看记录页，`history-menu` 弹出它右上角的菜单，
//!   `history-tab=n` 切到第 n 个分类，`history-select=n` 右键第 n 张卡进多选，
//!   `history-search=关键字` 打开搜索观看记录页并搜索（#422）。
//!   `later` 打开稍后再看页，`later-tab=n` 切标签，`later-select=n` 右键第 n
//!   张卡进多选，`later-sort=asc|desc` 换排序，`later-sort-menu` /
//!   `later-clear-menu` 弹出顶栏的下拉菜单，`later-clear=n` 弹清空确认框
//!   （0 全部、1 失效、2 看完），`later-remove=n` 弹第 n 张的移除确认框，
//!   `later-copy` / `later-move` 多选后弹选收藏夹框，`fav-pick=n` 在框里选第
//!   n 个，`later-search=关键字` 打开稍后再看搜索页并搜索（#423）。
//!   `fav` 打开收藏页，`fav-open=n` 点开第 n 个收藏夹，`fav-detail=<id>`
//!   直接打开一个收藏夹，`fav-menu=order|page|more` 弹出详情页顶栏的菜单，
//!   `fav-select=n` / `fav-order=n` / `fav-desc=0|1` / `fav-remove=n` /
//!   `fav-copy` / `fav-move` / `fav-delete` / `fav-search=关键字`（#424）。
//!   `fav-create` 打开新建收藏夹页，`fav-edit=<id>` 编辑一个收藏夹，
//!   `fav-cover=<本地图片>` 跳过文件对话框直接上传封面，`fav-cover-menu` 弹出
//!   封面的替换 / 移除框，`fav-folder-sort` / `fav-item-sort` 打开两种排序页，
//!   `fav-move=from-to` 在排序页里挪一项（#425）。`fav-tab=n` 切收藏页标签、
//!   `fav-sub=n` 切子标签、`fav-tab-select=n` 长按、`fav-tab-action=n` 点「⋮ / ×」（#426）。
//!   `sub` 打开我的订阅，`sub-open=n` / `sub-cancel=n` 点开 / 取消订阅第 n 项，
//!   `sub-detail=<season_id>` 打开一个合集，`sub-desc=0|1`、`sub-page-menu`（#428）。
//!   `follow` 打开自己的关注、`follow=<mid>` 看别人的，`follow-tab=n` 切分组，
//!   `follow-button=n` 点第 n 行的关注按钮，`follow-order` 切排序，`follow-more`
//!   弹右上角菜单，`follow-search=关键字` 打开关注搜索并搜；`fans` / `fans=<mid>`
//!   打开粉丝页，`fans-remove=n` 长按第 n 个（#429）。
//!   分组管理与设置分组面板（#430）：`follow-tag-create`、`follow-tag-menu=n`、
//!   `follow-tag-rename` / `follow-tag-delete`、`follow-tag-text=文字`、
//!   `follow-tag-ok`、`follow-tag-sort`、`follow-tag-move=a-b`、
//!   `follow-tag-sort-done`；`follow-group=<mid>` 开面板、`follow-group-toggle=n`、
//!   `follow-group-create`、`follow-group-save`。
//!   `blacklist` 打开黑名单页，`blacklist-tab=n` 切标签，`blacklist-remove=n`
//!   点在线第 n 行的「移除」，`blacklist-local-remove=n` 长按本地第 n 个，
//!   `blacklist-ok` 点确认框的「确定」，`blacklist-add` 弹输入框、
//!   `blacklist-add=<mid>` 直接添加（#431）。
//!   `fansmedal` 打开粉丝勋章页，`fansmedal-wear=n` / `-takeoff=n` / `-del=n` 点第 n 行的按钮，
//!   `fansmedal-del-check` / `-del-ok` 删除须知，`fansmedal-setting[=k]` 展示设置，
//!   `fansmedal-picker` / `-pick=n` 直播间勋章选择框，`fansmedal-close` 关最上面的框（#1006）。
//!   `my-reply` 打开我的评论，`my-reply-export=clip|<文件>`、
//!   `my-reply-import=clip|<文件>`（给路径时跳过文件对话框）、`my-reply-open=n`、
//!   `my-reply-more=n`、`my-reply-menu=export|import`、`my-reply-choose=n`、
//!   `my-reply-delete=n`、`my-reply-ok`（#432）。
//!   `favpanel` 点详情页的「收藏」、`favpanel-long` 长按、`favpanel-toggle=n`
//!   勾 / 取消第 n 个收藏夹、`favpanel-done` / `favpanel-cancel`、
//!   `favpanel-quick=0|1` 改快速收藏开关（#427）。
//!   `reply=动作` 评论写操作的面板（#386）：`compose`、`emote`（连表情面板）、
//!   `menu=n` / `report=n` / `delete=n`（根列表第 n 条的菜单 / 举报 / 删除确认）。
//!   `space=<mid>` 打开 UP 主空间，`space-tab=n` 切标签（#459）；写操作与菜单
//!   `space-follow|space-menu[=n]|space-report…|space-reserve[=n]…`（#460，见
//!   `space_action`）。主页标签（#461）：`space-home-more=n` 点第 n 块的「查看更多」、
//!   `space-home-open=n-m` 点第 n 块第 m 张卡；`space-arc=coin|like` 打开投币 / 点赞
//!   全量页，`space-arc-open=n` 点第 n 张。投稿标签（#462）：`space-from=<mid>-<aid>` 当作从视频页
//!   进空间，`space-video-sub=n|space-video-sort|space-video-play|space-video-open=n|
//!   space-video-locate|space-video-prev|space-video-more`；合集 / 列表全量页（#463）
//!   `space-video-detail-sort|-detail-play|-detail-open=n|-detail-more`；网页投稿（#463，
//!   见 `space_web`）`space-web[-season=<id>|-series=<id>|-order=n|-tag=n|-jump=n|-next|…]`。
//!   专栏 / 图文 / 音频 / 漫画（#464，见 `space_posts`）`space-posts-open=n|-collection|
//!   -filter|-filter-pick=n|-play|-more`。
//!   头部三个榜（#467）：`space-upower[-tab=n|-open=n]` 充电排行、`space-guard[-open=n|-top=n|-more]`
//!   大航海舰队、`space-medal[-open=n|-avatar=n|-close]` 勋章墙。
//!   编辑资料（#469）：`profile` 打开、`profile-edit=uname|sign`、`profile-text=字`、
//!   `profile-ok`、`profile-sex[=n]`、`profile-birthday[=yyyy-MM-dd]`、
//!   `profile-face=<本地图片>`；空间隐私设置 `privacy`、`privacy-toggle=n`（见
//!   `profile_edit`）。
//!   空间搜索（#466）：`space-search[=关键字]` 打开（并搜），`space-search-tab=n`、
//!   `space-search-open=n`、`space-search-more`。
//!   收藏 / 追番 / 课堂 / 小店（#465，见
//!   `space_tabs`）`space-tabs-open=g-i|-toggle=g|-group-more=g|-click=n|-more|-shop-more`。
//!   音频页（#653）：`audio=<oid>[-<itemType>[-<cid>[-<来源>]]]` 打开，`audio-list|-pick=n|-order=n|-settings|
//!   -repeat=n|-speed=x|-volume=x|-next|-prev|-toggle|-seek=比例|-end`，见 `audio::debug_run`。
//!   视频发弹幕（#766）：`dm-send`、`dm-send-show`、`dm-send-style`、`dm-send-text=文本`、
//!   `dm-send-picker`、`dm-send-close`，见 `danmaku_send`。
//!   另有 `key=组合键`：模拟按键，验快捷键（#347），例 `key=ctrl+f`、`key=f11`、
//!   `key=alt+left`、`key=right`、`key=/`。
//! - `KK_WINDOW_SIZE=w,h`：窗口的逻辑尺寸，验窄屏布局用（例：手机竖屏
//!   `KK_WINDOW_SIZE=400,800 KK_TOUCH=1` 出卡片档）。
//!   设了它或 `KK_WINDOW_POS` / `KK_SNAPSHOT` 时，不读也不写记住的窗口位置（#347）。
//! - `KK_LOG_ACCOUNT=1`：每个请求选到哪个账号打一行（mid 与凭据指纹，#408）。
//!   `KK_CREDENTIALS=文件` 换一份凭据文件（见 `credentials.rs`）。
//! - `KK_CACHE_DIR=目录`：封面磁盘缓存放这里（`disk_cache.rs`），验冷启动或别碰
//!   真实缓存时用。
//!   `KK_NAV=…:upkeep-cache|upkeep-clear|upkeep-update|upkeep-cdn` 跑缓存大小 /
//!   清除、检查更新与 CDN 测速（#611，`upkeep.rs`）。
//! - `KK_DYN_FIXTURE=文件`：动态页（#490）不发请求、当作已登录，摆这份
//!   `feed/all` 响应（出图用），配合 `KK_NAV=…:dyn`、`dyn-tab=n`。
//! - `KK_VOTE_FIXTURE=文件`：投票面板（#491）不发请求，摆这份 `vote_info` 响应，
//!   配合 `KK_NAV=…:dyn-vote=<id>`。
//! - `KK_DYN_UP_FIXTURE=文件`：动态页 UP 主横条（#492）不发请求，摆这份 `portal`
//!   响应，配合 `KK_NAV=…:dyn-up=n`、`dyn-up-all`、`dyn-up-me`、`dyn-up-live`。
//! - 动态卡片点赞与菜单（#493）：`dyn-like=n`、`dyn-menu=n`、`dyn-menu-all=n`、
//!   `dyn-menu-pick=k`、`dyn-confirm=0|1`、`dyn-choice-demo`、`dyn-choice=k`。
//! - 动态详情（#494）：`dyn-detail=n`（当前标签第 n 条）、`dyn-detail-id=<动态 id>`、
//!   `dyn-detail-tab=k`（0 转发、1 评论、2 赞）；详情页上 `dyn-like=0`、`dyn-menu=0`
//!   作用于顶部那张卡。
//! - 图文 / 专栏（#495）：`article=opus:<id>`、`article=read:<cv>`、`article-tap=n`、
//!   `article-action=k`（0 转发、1 收藏、2 评论、3 点赞）、`article-collection`；
//!   文集 `article-list=<id>`、`article-list-open=n`。
//! - 空间动态 / 我的动态 / 空间搜索的动态（#499）：`space=<mid>,space-tab=n` 切到
//!   「动态」标签、`space-dyn-more`、`my-dyn`、`space-search=词,space-search-tab=1`；
//!   `KK_SPACE_DYN_FIXTURE=文件` 让这三处不发请求，摆这份 `feed/space` 响应。
//! - 离线缓存（#643，`download.rs`）：`download-scan` 扫下载目录并打印分组、
//!   `download-path=<目录>` 设缓存路径后重扫、`download-path-reset` 回默认后重扫。
//!   详情页缓存面板（#649）：`download-panel`、`download-panel-tap=n` 等，见
//!   `download/panel.rs`。离线缓存页（#650）：`offline`、`offline-tap=n`、
//!   `downloading`、`offline-search=关键字` 等，见 `download/pages.rs`。
//! - 话题（#496）：`topic=<话题 id>`、`topic-sort=k`、`topic-unfold`、
//!   `topic-action=k`（0 点赞、1 收藏、2 分享、3 举报、4 参与话题、5 发起人）；
//!   话题推荐 `topic-rcmd`、`topic-rcmd-open=n`；`dyn-topic=n` 点第 n 条卡片的
//!   话题标签；话题页上 `dyn-open=n`、`dyn-like=n`、`dyn-menu=n` 作用于话题页的卡片。
//! - 比赛详情与部落（#656）：`match=<比赛 id>`、`match-button=k`；`bubble=<部落 id>`、
//!   `bubble-tab=k`、`bubble-sort=k`、`bubble-open=n`。
//! - 音乐详情（#655）：`music=<MA…>`、`music-videos`、`music-wish`、`music-artist=n`。
//! - 番剧 / 影视索引（#657）：`pgc-index=0|1`、`pgc-index-tab=k`、
//!   `pgc-index-pick=r-k`、`pgc-index-expand`。
//! - 番剧点评（#658）：`pgc-review=<media_id>[-名字]`、`pgc-review-tab=k`、`pgc-review-sort`、
//!   `pgc-review-like=n`、`pgc-review-dislike=n`、`pgc-review-menu=n`、`pgc-review-write`、
//!   `pgc-review-score=k`、`pgc-review-text=字`、`pgc-review-send`。
//! - 直播间（#566）：`live=<房间号>`、`live-menu`、`live-menu-pick=k`（0 复制链接、
//!   1 分享、2 浏览器、3 分享至消息）、`live-routes`、`live-route=n`、`live-qn=n`。
//! - 发布 / 编辑动态与转发（#497）：`dyn-publish`、`dyn-publish-edit`、
//!   `dyn-publish-text=字`、`dyn-publish-pic=<图>`、`dyn-publish-emote`、
//!   `dyn-publish-menu=1|2`、`dyn-publish-timer=y-m-d-H-M`、`dyn-publish-go`；
//!   `dyn-repost=n`、`dyn-repost-video=<aid>`、`dyn-repost-reply`、`dyn-repost-go`。
//! - 发布页的 @、话题、投票、直播预约（#498）：`dyn-publish-at[-q=词|-pick=n|-check=n|-done]`、
//!   `dyn-publish-topic[-q=词|-pick=n]`、`dyn-publish-vote[-edit=id|-title=字|-opt=i-字|-add|-del=i|-image|-choice=n|-go|-put=id-标题]`、
//!   `dyn-publish-reserve[-title=字|-type=1|-go|-put=id-标题]`、`dyn-publish-extra-close`。

mod accounts;
mod antifraud;
mod article;
mod audio;
mod blacklist;
mod bubble;
mod cast;
mod covers;
mod credentials;
mod danmaku;
mod danmaku_overlay;
mod danmaku_send;
mod detail;
mod disk_cache;
mod download;
mod dyn_detail;
mod dyn_feed;
mod dyn_menu;
mod dyn_pub_extra;
mod dyn_publish;
mod dyn_up;
mod dyn_vote;
mod episodes;
mod error_log;
mod fans_medal;
mod fav;
mod fav_detail;
mod fav_edit;
mod fav_panel;
mod fav_pick;
mod fav_tabs;
mod feed_slots;
mod feeds;
mod file_dialog;
mod follow;
mod follow_tags;
mod follow_type;
mod fonts;
mod geetest;
#[cfg(all(
    any(windows, target_os = "macos", target_os = "android"),
    feature = "webview"
))]
mod geetest_page;
mod history;
mod image_viewer;
mod later;
mod link;
mod live_room;
mod login;
mod login_forms;
mod match_info;
mod medal_wall;
mod media_animation;
mod mine;
mod msg_feed;
mod msg_like;
mod music;
mod my_reply;
mod nav;
mod pager;
mod pgc;
mod pgc_detail;
mod pgc_index;
mod pgc_review;
mod play_all;
mod player;
mod popular;
mod profile_edit;
// 用 Slint 测试后端跑真实控件的测试（原 `qa/` 下的两个集成测试，#739）。放进
// 库的单元测试，`cargo test` 就不必为集成测试另编一遍不带 `cfg(test)` 的整个库。
#[cfg(test)]
mod qa;
mod reply;
mod reply_text;
mod reply_tree;
mod reply_write;
mod retry;
mod save_card;
mod search;
mod search_result;
mod session;
mod settings;
mod share;
mod slots;
mod soft_keyboard;
mod space;
mod space_action;
mod space_arc;
mod space_dyn;
mod space_home;
mod space_posts;
mod space_rank;
mod space_search;
mod space_tabs;
mod space_video;
mod space_web;
mod sponsor;
mod store;
mod sub;
mod subtitle_overlay;
mod swap_slots;
mod system_ui;
mod text_copy;
mod theme;
mod toast;
mod topic;
mod ui_local;
mod update_dialog;
mod upkeep;
mod user_logs;
mod video_actions;
mod web_page;
mod whisper;
// 窗口位置与尺寸的记忆（#347）只对桌面有意义；Android / iOS 的窗口归系统管。
#[cfg(not(any(target_os = "android", target_os = "ios")))]
mod window;
#[cfg(all(any(windows, target_os = "macos"), feature = "wry-probe"))]
mod wry_probe;

use std::time::Duration;

use slint::ComponentHandle;

/// Slint 生成的代码。单独包一层是为了只对它放宽 lint：生成代码里满是
/// `unwrap()`，那是 Slint 自己的不变式，不是我们写的错误处理。
#[allow(
    clippy::all,
    clippy::pedantic,
    clippy::unwrap_used,
    clippy::expect_used
)]
mod ui {
    slint::include_modules!();
}
pub(crate) use ui::*;

/// Android 入口：`NativeActivity` 加载 `libkilikili_slint.so` 后调这里（#448）。
/// 先把平台交给 Slint 的 android-activity 后端，再走与桌面相同的启动流程。
#[cfg(target_os = "android")]
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
fn android_main(android: slint::android::AndroidApp) {
    use slint::android::android_activity::PollEvent;
    android_host::init(&android);
    // 前后台与画中画（#448）：`Pause` 比销毁表面的 `TerminateWindow` 先到，播放器
    // 要在那之前关掉视频轨（ADR-004）。监听器在 UI 线程上、事件交给 Slint 之前调。
    let on_event = |event: &PollEvent<'_>| {
        if let PollEvent::Main(event) = event {
            android_host::on_lifecycle(event);
        }
    };
    if let Err(e) = slint::android::init_with_event_listener(android, on_event) {
        eprintln!("Slint Android 后端初始化失败：{e}");
        return;
    }
    if let Err(e) = run() {
        eprintln!("KiliKili 退出：{e}");
    }
}

#[cfg(target_os = "android")]
mod android_host;
#[cfg(target_os = "linux")]
mod cheipos_host;

/// iOS 入口：`ios/main.c` 的 `main()` 调这里（#449）。Slint 的 winit 后端在
/// `run()` 里调 `UIApplicationMain`，不会返回；返回了就是没起来。
#[cfg(target_os = "ios")]
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn kilikili_ios_main() {
    ios_host::init();
    if let Err(e) = run() {
        eprintln!("KiliKili 退出：{e}");
    }
}

#[cfg(target_os = "ios")]
mod ios_host;

/// 桌面与移动共用的启动流程；桌面由 `src/main.rs` 调用。
pub fn run() -> Result<(), Box<dyn std::error::Error>> {
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    select_backend()?;

    // 两个工作线程足够：首页同时在飞的只有两个列表请求和至多六个封面下载，
    // 都是等网络；解码另走 spawn_blocking。
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()?;
    let covers = covers::Covers::new()?;

    let app = AppWindow::new()?;
    // 首次建 Metal 表面前就选带 alpha 的合成模式，切换视频图层时只改底色几何。
    app.set_video_layer_alpha(cfg!(any(target_os = "ios", target_os = "macos")));
    media_animation::install(&app, rt.handle().clone(), covers.clone());
    image_viewer::install(&app, rt.handle().clone(), covers.clone());
    // 平台已初始化，可以改 Slint 的共享字体集合了（#532）。
    fonts::install();
    app.global::<CardText>().on_indent(feeds::indent);
    app.global::<Theme>().set_touch(is_touch());
    // 播放器单击 / 双击的判定窗口（#723），手机档短一些。
    let double_tap_ms = bili_domain::player_gesture::double_tap_timeout_ms(is_touch());
    app.global::<Player>()
        .set_double_tap_ms(i32::try_from(double_tap_ms).unwrap_or(i32::MAX));
    // 列表底边让给系统手势的高度（#724），桌面为 0。
    #[allow(clippy::cast_possible_truncation)] // 30 或 0
    let edge_guard = bili_domain::scroll_gesture::bottom_edge_guard(is_touch()) as f32;
    app.global::<ScrollGesture>().set_bottom_guard(edge_guard);
    if let Some((w, h)) = std::env::var("KK_WINDOW_SIZE")
        .ok()
        .and_then(|v| parse_pair::<f32>(&v))
    {
        app.window().set_size(slint::LogicalSize::new(w, h));
    }
    if let Some(tab) = std::env::var("KK_TAB").ok().and_then(|v| v.parse().ok()) {
        app.set_current_tab(tab);
    }
    if let Some(zone) = std::env::var("KK_ZONE").ok().and_then(|v| v.parse().ok()) {
        app.global::<RankFeed>().set_current(zone);
    }
    if let Some(n) = std::env::var("KK_LIVE_AREA")
        .ok()
        .and_then(|v| v.parse().ok())
    {
        feeds::debug_select_live_area(n);
    }
    let store = std::rc::Rc::new(store::Store::open());
    let credentials = std::sync::Arc::new(credentials::CredentialStore::open());
    // 重试、代理、证书、HTTP/2 按设置定一次（#624，基线重启生效）。
    bili_api::http::TransportConfig::install_default(
        bili_api::http::TransportConfig::from_settings(&store.settings()),
    );
    // 错误日志（#614）：开关重启生效，越早装 panic hook 越好。
    error_log::install(&store);
    theme::install(&app, store.clone());
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    window::install(&app, store.clone());
    download::install(store.clone());
    let session = std::sync::Arc::new(session::Session::new(credentials));
    // 离线缓存任务引擎（#644）。
    download::install_engine(&app, rt.handle().clone(), session.clone(), covers.clone());
    // 本地屏蔽集合要在首页取数之前读出来（#431）。
    blacklist::install(
        &app,
        rt.handle().clone(),
        covers.clone(),
        session.clone(),
        store.clone(),
    );
    feeds::install(&app, rt.handle().clone(), covers.clone(), session.clone());
    pgc::install(&app, rt.handle().clone(), covers.clone(), session.clone());
    popular::install(&app, rt.handle().clone(), covers.clone(), session.clone());
    search::install(
        &app,
        rt.handle().clone(),
        covers.clone(),
        session.clone(),
        store.clone(),
    );
    search_result::install(&app, rt.handle().clone(), covers.clone(), session.clone());
    player::install(&app, rt.handle().clone(), session.clone(), store.clone());
    cast::install(&app, rt.handle().clone(), session.clone());
    danmaku::install(&app, rt.handle().clone(), session.clone());
    danmaku_send::install(&app, rt.handle().clone(), session.clone());
    sponsor::install(&app, rt.handle().clone(), store.clone());
    reply_text::install(&app);
    reply::install(&app, rt.handle().clone(), covers.clone(), session.clone());
    reply_write::install(&app);
    soft_keyboard::install(&app);
    save_card::install(&app);
    text_copy::install(&app);
    antifraud::install(&app, rt.handle().clone(), session.clone(), store.clone());
    login::install(&app, rt.handle().clone(), covers.clone(), session.clone());
    accounts::install(&app, rt.handle().clone(), session.clone());
    settings::install(&app, rt.handle().clone(), session.clone(), store.clone());
    user_logs::install(&app, rt.handle().clone(), session.clone());
    // 「我的」页要知道评论记录开没开（入口按钮），先装（#432）。
    my_reply::install(
        &app,
        rt.handle().clone(),
        covers.clone(),
        session.clone(),
        &store,
    );
    mine::install(
        &app,
        rt.handle().clone(),
        covers.clone(),
        session.clone(),
        store.clone(),
    );
    history::install(
        &app,
        rt.handle().clone(),
        covers.clone(),
        session.clone(),
        store.clone(),
    );
    fav_panel::install(&app, rt.handle().clone(), session.clone(), store.clone());
    later::install(&app, rt.handle().clone(), covers.clone(), session.clone());
    fav_pick::install(&app, rt.handle().clone(), session.clone());
    fav::install(&app, rt.handle().clone(), covers.clone(), session.clone());
    fav_detail::install(&app, rt.handle().clone(), covers.clone(), session.clone());
    sub::install(&app, rt.handle().clone(), covers.clone(), session.clone());
    follow::install(
        &app,
        rt.handle().clone(),
        covers.clone(),
        session.clone(),
        store.clone(),
    );
    follow_tags::install(&app, rt.handle().clone(), session.clone());
    fav_edit::install(&app, rt.handle().clone(), covers.clone(), session.clone());
    fav_tabs::install(&app, rt.handle().clone(), covers.clone(), session.clone());
    play_all::install(&app, rt.handle().clone(), session.clone(), store.clone());
    episodes::install(&app);
    space::install(&app, rt.handle().clone(), covers.clone(), session.clone());
    space_action::install(&app, rt.handle().clone(), session.clone());
    space_home::install(&app, rt.handle().clone(), covers.clone());
    space_arc::install(&app, rt.handle().clone(), covers.clone(), session.clone());
    space_video::install(&app, rt.handle().clone(), covers.clone(), session.clone());
    space_posts::install(&app, rt.handle().clone(), covers.clone(), session.clone());
    space_tabs::install(&app, rt.handle().clone(), covers.clone(), session.clone());
    space_web::install(&app, rt.handle().clone(), covers.clone(), session.clone());
    space_rank::install(&app, rt.handle().clone(), covers.clone(), session.clone());
    medal_wall::install(&app, rt.handle().clone(), covers.clone(), session.clone());
    // 粉丝勋章管理页与直播间勋章选择框（#1006）。
    fans_medal::install(&app, rt.handle().clone(), session.clone());
    follow_type::install(&app, rt.handle().clone(), covers.clone(), session.clone());
    profile_edit::install(&app, rt.handle().clone(), covers.clone(), session.clone());
    space_search::install(&app, rt.handle().clone(), covers.clone(), session.clone());
    dyn_feed::install(&app, rt.handle().clone(), covers.clone(), session.clone());
    dyn_up::install(&app, rt.handle().clone(), covers.clone(), session.clone());
    dyn_vote::install(&app, rt.handle().clone(), session.clone());
    dyn_menu::install(&app, rt.handle().clone(), session.clone());
    dyn_publish::install(&app, rt.handle().clone(), covers.clone(), session.clone());
    dyn_pub_extra::install(&app, rt.handle().clone(), covers.clone(), session.clone());
    dyn_detail::install(&app, rt.handle().clone(), covers.clone(), session.clone());
    topic::install(&app, rt.handle().clone(), covers.clone(), session.clone());
    match_info::install(&app, rt.handle().clone(), covers.clone(), session.clone());
    music::install(&app, rt.handle().clone(), covers.clone(), session.clone());
    pgc_review::install(&app, rt.handle().clone(), covers.clone(), session.clone());
    bubble::install(&app, rt.handle().clone(), session.clone());
    pgc_index::install(&app, rt.handle().clone(), covers.clone(), session.clone());
    space_dyn::install(&app, rt.handle().clone(), session.clone());
    share::install(&app, session.clone());
    whisper::install(&app, rt.handle().clone(), covers.clone(), session.clone());
    msg_feed::install(&app, rt.handle().clone(), covers.clone(), session.clone());
    msg_like::install(&app, rt.handle().clone(), covers.clone(), session.clone());
    article::install(
        &app,
        rt.handle().clone(),
        covers.clone(),
        session.clone(),
        store.clone(),
    );
    live_room::install(
        &app,
        rt.handle().clone(),
        covers.clone(),
        session.clone(),
        store.clone(),
    );
    audio::install(
        &app,
        rt.handle().clone(),
        covers.clone(),
        session.clone(),
        store.clone(),
    );
    upkeep::install(rt.handle().clone(), session.clone(), &store, &covers);
    // 新版本弹框，并按设置在启动时自动检查更新（#627）。要在 upkeep 之后。
    update_dialog::install(&app, store.clone());
    // 内置网页（#661）：注入 cookie 要读主账号。
    web_page::install(&app, session.clone());
    video_actions::install(&app, rt.handle().clone(), session.clone(), store.clone());
    pgc_detail::install(&app, rt.handle().clone(), covers.clone(), session.clone());
    detail::install(&app, rt.handle().clone(), covers, session);
    link::install(&app, rt.handle().clone());
    nav::install(&app);
    start_splash(&app);
    if let Some(p) = std::env::var("KK_PAGE").ok().and_then(|v| v.parse().ok()) {
        app.invoke_open_page(p);
    }
    if let Ok(url) = std::env::var("KK_WEB") {
        web_page::open(&url, web_page::Opts::default());
    }
    if let Ok(bvid) = std::env::var("KK_VIDEO") {
        nav::open_video(&bvid);
    }
    // 调试：`KK_PGC=ep123` / `ss123` 进番剧详情播放页（#903）。
    if let Ok(id) = std::env::var("KK_PGC") {
        link::push_from_url(&format!("https://www.bilibili.com/bangumi/play/{id}"));
    }
    if let Ok(text) = std::env::var("KK_SEARCH") {
        if app.get_page() == 4 {
            app.global::<SearchFeed>()
                .set_result_keyword(text.clone().into());
            app.global::<SearchResults>().invoke_open(text.into());
        } else {
            app.invoke_debug_search(text.into());
        }
    }
    if app.get_page() == 4 && std::env::var("KK_SEARCH_FILTERS").as_deref() == Ok("1") {
        app.global::<SearchResults>().set_show_filters(true);
    }

    player::debug_open_from_env(&app);
    #[cfg(target_os = "ios")]
    ios_host::install(&app);
    system_ui::started();
    system_ui::install_status_bar(&app);
    schedule_nav(&app);
    schedule_snapshot(&app);
    #[cfg(all(any(windows, target_os = "macos"), feature = "wry-probe"))]
    if std::env::var("KK_GEETEST").as_deref() == Ok("1") {
        slint::Timer::single_shot(Duration::from_secs(1), login::debug_geetest);
    }
    #[cfg(all(any(windows, target_os = "macos"), feature = "wry-probe"))]
    if std::env::var("KK_WRY_PROBE").as_deref() == Ok("1") {
        let weak = app.as_weak();
        slint::Timer::single_shot(Duration::from_secs(1), move || {
            if let Some(app) = weak.upgrade() {
                wry_probe::open(&app);
            }
        });
    }
    app.run()?;
    player::save_progress();
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    window::save();
    // 运行时里可能还有在飞的封面下载；不等它们，直接丢。
    rt.shutdown_background();
    Ok(())
}

/// 打开启动动画（#960）：两种退场每次冷启动随机用一种。取不到随机数就用第一种。
/// `KK_SPLASH=0|1` 指定某一种，`KK_SPLASH=off` 不播（出图用）。
fn start_splash(app: &AppWindow) {
    let variant = match std::env::var("KK_SPLASH").as_deref() {
        Ok("off") => return,
        Ok("0") => 0,
        Ok("1") => 1,
        _ => {
            let mut byte = [0u8; 1];
            match getrandom::fill(&mut byte) {
                Ok(()) => i32::from(byte[0] & 1),
                Err(_) => 0,
            }
        }
    };
    app.set_splash_variant(variant);
    app.set_splash_shown(true);
}

/// 是不是触屏设备，决定封面卡片用哪一档外观（#346，判档在 `Theme.flat`）。
///
/// 按目标平台判，不探测有没有触摸屏：带触摸屏的 Windows 笔记本主要还是用
/// 鼠标，按无卡片档出更合适；真有需要时再进设置模块（10）做成开关。
fn is_touch() -> bool {
    match std::env::var("KK_TOUCH").as_deref() {
        Ok("1") => true,
        Ok("0") => false,
        _ => cfg!(any(target_os = "android", target_os = "ios")),
    }
}

/// 解析调试环境变量里的 `a,b`。
fn parse_pair<T: std::str::FromStr>(spec: &str) -> Option<(T, T)> {
    let (a, b) = spec.split_once(',')?;
    Some((a.trim().parse().ok()?, b.trim().parse().ok()?))
}

/// 窗口创建前要定的属性：自绘标题栏（#816，Windows / macOS）与调试出图的
/// `KK_WINDOW_POS`。两样都不要时不选后端，照旧走 Slint 默认的那条路。
#[cfg(not(any(target_os = "android", target_os = "ios")))]
fn select_backend() -> Result<(), slint::PlatformError> {
    let pos = std::env::var("KK_WINDOW_POS").ok().and_then(|spec| {
        let pos = parse_pair::<i32>(&spec);
        if pos.is_none() {
            eprintln!("KK_WINDOW_POS 应为 `x,y`（物理像素），收到 {spec:?}，忽略");
        }
        pos
    });
    if pos.is_none() && !window::CUSTOM_FRAME {
        return Ok(());
    }
    let selector = slint::BackendSelector::new();
    #[cfg(target_os = "macos")]
    let selector = selector.renderer_name("femtovg-wgpu".into());
    selector
        .with_winit_window_attributes_hook(move |attrs| {
            let attrs = match pos {
                Some((x, y)) => attrs
                    .with_position(slint::winit_030::winit::dpi::PhysicalPosition::new(x, y))
                    // 位置和「不激活」必须在创建之前定，事后再挪焦点已经被抢了。
                    .with_active(false),
                None => attrs,
            };
            #[cfg(target_os = "macos")]
            let attrs = attrs.with_transparent(true);
            window::frame_attributes(attrs)
        })
        .select()
}

fn schedule_nav(app: &AppWindow) {
    let Ok(spec) = std::env::var("KK_NAV") else {
        return;
    };
    for step in spec.split(',') {
        let Some((ms, action)) = step.split_once(':') else {
            continue;
        };
        let Ok(ms) = ms.trim().parse::<u64>() else {
            continue;
        };
        let action = action.trim().to_owned();
        let weak = app.as_weak();
        slint::Timer::single_shot(Duration::from_millis(ms), move || {
            eprintln!("[nav] {action}");
            if let Some(b) = action.strip_prefix("video=") {
                nav::open_video(b);
            } else if let Some(b) = action.strip_prefix("replace=") {
                nav::replace_video(b);
            } else if let Some(n) = action.strip_prefix("part=") {
                if let (Some(app), Ok(n)) = (weak.upgrade(), n.parse()) {
                    app.global::<DetailFeed>().invoke_select_part(n);
                }
            } else if let Some(t) = action.strip_prefix("submit=") {
                // 当作在搜索框里回车（#378 验视频链接 / BV 号直跳）。
                if let Some(app) = weak.upgrade() {
                    let word = app.global::<SearchFeed>().invoke_submit(t.into());
                    eprintln!("[nav] submit 返回「{word}」");
                }
            } else if let Some(k) = action.strip_prefix("key=") {
                if let Some(app) = weak.upgrade() {
                    debug_keys(&app, k);
                }
            } else if action.starts_with("download-") {
                // 离线缓存目录（#643）。
                download::debug_run(&action);
            } else if action.starts_with("offline") || action == "downloading" {
                // 离线缓存页、正在缓存页与搜索页（#650）。
                download::pages::debug_run(&action);
            } else if let Some(id) = action.strip_prefix("live=") {
                // 直播间（#566）。
                if let Ok(id) = id.parse() {
                    live_room::open_live_room(id);
                }
            } else if danmaku_send::debug_run(&action) {
                // 视频发弹幕面板（#766），见 `danmaku_send::debug_run`。
            } else if video_actions::debug_run(&action) {
                // 视频详情页的点赞 / 投币 / 三连（#757），见 `video_actions::debug_run`。
            } else if audio::debug_run(&action) {
                // 音频页（#653），见 `audio::debug_run`。
            } else if action.starts_with("error-log-") {
                // 错误日志（#614，见 `error_log.rs`）。
                error_log::debug_run(&action);
            } else if action.starts_with("live-") {
                if let Some(app) = weak.upgrade() {
                    live_room::debug_run(&app, &action);
                }
            } else if action.starts_with("update-dialog") {
                // 新版本弹框（#627，见 `update_dialog.rs`）。
                update_dialog::debug_run(&action);
            } else if action.starts_with("upkeep-") {
                // 缓存大小 / 清除、检查更新、CDN 测速（#611，见 `upkeep.rs`）。
                if let Some(app) = weak.upgrade() {
                    upkeep::debug_run(&app, &action);
                }
            } else if let Some(a) = action.strip_prefix("share=") {
                // 分享菜单（#389）：`menu` 弹出菜单出图，其余直接执行并读回剪贴板。
                if let Some(app) = weak.upgrade() {
                    share::debug_run(&app, a);
                }
            } else if let Some(a) = action.strip_prefix("antifraud=") {
                // 反诈检查结论框（#612）：`reply` / `ban` / `dyn`，不发请求。
                antifraud::debug_run(a);
            } else if let Some(a) = action.strip_prefix("reply=") {
                // 评论写操作的面板（#386）：`compose` / `emote` / `menu=n` /
                // `report=n` / `delete=n`，只开面板、不发请求。
                if let Some(app) = weak.upgrade() {
                    reply_write::debug_run(&app, a);
                }
            } else if action.starts_with("shutdown") {
                // 定时关闭（#648），见 `player::shutdown::debug_run`。
                if let Some(app) = weak.upgrade() {
                    player::shutdown::debug_run(&app, &action);
                }
            } else if action == "sponsor-post" {
                // 打开空降助手的提交面板（#388 出图用）。
                if let Some(app) = weak.upgrade() {
                    app.global::<Sponsor>().invoke_post_open();
                }
            } else if action == "sponsor-toggle" {
                // 切空降助手开关（设置项，#625 起不在播放器上），下一条视频生效。
                let on = store::current_settings()
                    .bool(bili_domain::settings::keys::ENABLE_SPONSOR_BLOCK);
                settings::set_setting(bili_domain::settings::keys::ENABLE_SPONSOR_BLOCK, !on);
            } else if let Some(url) = action.strip_prefix("desc-link=") {
                // 当作点了简介里的这条链接（#531「搬运视频同步」出图用）。
                if let Some(app) = weak.upgrade() {
                    app.global::<DetailFeed>().invoke_desc_link(url.into());
                }
            } else if action == "cast" {
                // 打开投屏页（#391 出图用）：要等播放器拿到流之后。
                if let Some(app) = weak.upgrade() {
                    app.global::<Cast>().invoke_open();
                }
            } else if action == "login" {
                // 打开扫码登录页（#408）。
                if let Some(app) = weak.upgrade() {
                    app.invoke_open_page(login::LOGIN_PAGE);
                }
            } else if let Some(c) = action.strip_prefix("cookie=") {
                // 当作在 Cookie 标签里填了 c 再点登录（#409；c 里不能有逗号）。
                if let Some(app) = weak.upgrade() {
                    app.global::<Login>().invoke_cookie_login(c.into());
                }
            } else if let Some(n) = action.strip_prefix("login-tab=") {
                if let (Some(app), Ok(n)) = (weak.upgrade(), n.parse::<i32>()) {
                    app.global::<Login>().invoke_select_tab(n);
                }
            } else if let Some(p) = action.strip_prefix("login-save=") {
                // 当作点了「保存至相册」并在对话框里选了路径 p（#536）。
                login::save_qr(Some(p.into()));
            } else if action == "login-cookie" {
                if let Some(app) = weak.upgrade() {
                    app.global::<Login>().invoke_select_tab(1);
                }
            } else if let Some(a) = action.strip_prefix("account=") {
                accounts::debug_run(a);
            } else if action == "accounts" {
                // 账号管理页（#409）。
                if let Some(app) = weak.upgrade() {
                    app.invoke_open_page(accounts::ACCOUNTS_PAGE);
                }
            } else if action == "mine" {
                // 「我的」页（#421）。
                if let Some(app) = weak.upgrade() {
                    app.invoke_open_page(mine::MINE_PAGE);
                }
            } else if action == "incognito" {
                // 点一下「我的」页的无痕按钮（#421）。
                mine::debug_toggle_incognito();
            } else if action == "devices" {
                // 登录设备页（#412）。
                if let Some(app) = weak.upgrade() {
                    app.invoke_open_page(user_logs::DEVICES_PAGE);
                }
            } else if let Some(n) = action.strip_prefix("log=") {
                // 日志表格页（#412）。
                if let (Some(app), Ok(n)) = (weak.upgrade(), n.parse()) {
                    app.invoke_open_log(n);
                }
            } else if action == "history" {
                // 观看记录页（#422）。
                if let Some(app) = weak.upgrade() {
                    app.invoke_open_page(history::HISTORY_PAGE);
                }
            } else if action == "history-menu" {
                if let Some(app) = weak.upgrade() {
                    app.invoke_show_history_menu();
                }
            } else if let Some(n) = action.strip_prefix("history-tab=") {
                if let (Some(app), Ok(n)) = (weak.upgrade(), n.parse()) {
                    app.global::<History>().invoke_select_tab(n);
                }
            } else if let Some(n) = action.strip_prefix("history-select=") {
                if let (Some(app), Ok(n)) = (weak.upgrade(), n.parse()) {
                    app.global::<History>().invoke_long_pressed(n);
                }
            } else if let Some(k) = action.strip_prefix("history-search=") {
                history::debug_search(k);
            } else if let Some(rest) = action.strip_prefix("later") {
                // 稍后再看页（#423）。
                debug_later(&weak, rest);
            } else if let Some(n) = action.strip_prefix("fav-pick=") {
                if let Ok(n) = n.parse() {
                    fav_pick::debug_choose(n);
                }
            } else if action == "fav" {
                // 收藏页（#424）。
                if let Some(app) = weak.upgrade() {
                    app.invoke_open_page(fav::FAV_PAGE);
                }
            } else if let Some(n) = action.strip_prefix("fav-open=") {
                if let Ok(n) = n.parse() {
                    fav::debug_open(n);
                }
            } else if let Some(m) = action.strip_prefix("fav-menu=") {
                // 收藏夹详情顶栏的菜单：order 排序、page 页码顺序、more「⋮」。
                if let Some(app) = weak.upgrade() {
                    app.invoke_show_fav_menu(match m {
                        "order" => 0,
                        "page" => 1,
                        _ => 2,
                    });
                }
            } else if let Some(rest) = action.strip_prefix("favpanel") {
                fav_panel::debug_run(rest);
            } else if let Some(rest) = action.strip_prefix("fav-") {
                // 新建 / 编辑与两种排序（#425）先认，其余是收藏夹详情与搜索
                // （#424），见 `fav_detail::debug_run`。
                if !fav_edit::debug_run(rest)
                    && let Some(app) = weak.upgrade()
                    && !fav_tabs::debug_run(&app, rest)
                {
                    fav_detail::debug_run(&app, rest);
                }
            } else if let Some(rest) = action
                .strip_prefix("sub")
                .filter(|r| r.is_empty() || r.starts_with('-'))
            {
                // 我的订阅与合集详情（#428），见 `sub::debug_run`。
                if let Some(app) = weak.upgrade() {
                    sub::debug_run(&app, rest);
                }
            } else if let Some(rest) = action
                .strip_prefix("follow-same")
                .filter(|r| r.starts_with('='))
            {
                // 共同关注（#468），见 `follow_type::debug_run`。
                follow_type::debug_run(follow_type::Kind::Same, rest);
            } else if let Some(rest) = action
                .strip_prefix("followed")
                .filter(|r| r.starts_with(['-', '=']))
            {
                // 我关注的人也关注了TA（#468）。
                follow_type::debug_run(follow_type::Kind::Followed, rest);
            } else if let Some(rest) = action
                .strip_prefix("follow")
                .filter(|r| r.is_empty() || r.starts_with(['-', '=']))
            {
                // 关注页与关注搜索（#429），见 `follow::debug_run`。
                if let Some(app) = weak.upgrade() {
                    follow::debug_run(&app, rest);
                }
            } else if let Some(rest) = action
                .strip_prefix("fansmedal")
                .filter(|r| r.is_empty() || r.starts_with('-'))
            {
                // 粉丝勋章（#1006），见 `fans_medal::debug_run`。
                fans_medal::debug_run(rest);
            } else if let Some(rest) = action
                .strip_prefix("fans")
                .filter(|r| r.is_empty() || r.starts_with(['-', '=']))
            {
                // 粉丝页（#429）。
                follow::debug_run_fans(rest);
            } else if let Some(rest) = action
                .strip_prefix("blacklist")
                .filter(|r| r.is_empty() || r.starts_with('-'))
            {
                // 黑名单（#431），见 `blacklist::debug_run`。
                blacklist::debug_run(rest);
            } else if settings::debug_run(&action) {
                // 设置首页与通用控件（#615），见 `settings::debug_run`。
            } else if whisper::debug_run(&action) {
                // 消息页（#553），见 `whisper::debug_run`。
            } else if msg_feed::debug_run(&action) {
                // 回复我的 / @我（#554），见 `msg_feed::debug_run`。
            } else if msg_like::debug_run(&action) {
                // 收到的赞 / 点赞详情 / 系统通知（#555），见 `msg_like::debug_run`。
            } else if space_dyn::debug_run(&action) {
                // 空间动态 / 我的动态（#499），见 `space_dyn::debug_run`。
            } else if let Some(rest) = action
                .strip_prefix("my-reply")
                .filter(|r| r.is_empty() || r.starts_with('-'))
            {
                // 我的评论（#432），见 `my_reply::debug_run`。
                my_reply::debug_run(rest);
            } else if let Some(rest) = action
                .strip_prefix("play-all")
                .filter(|r| r.is_empty() || r.starts_with(['-', '=']))
            {
                // 播放全部（#433），见 `play_all::debug_run`。
                play_all::debug_run(rest);
            } else if let Some(rest) = action
                .strip_prefix("episode")
                .filter(|r| r.starts_with('-'))
            {
                // 上一集 / 下一集与选集面板（#400），见 `episodes::debug_run`。
                episodes::debug_run(rest);
            } else if let Some(rest) = action
                .strip_prefix("space")
                .filter(|r| r.starts_with(['-', '=']))
            {
                // UP 主空间（#459），见 `space::debug_run`。
                space::debug_run(rest);
            } else if let Some(rest) = action
                .strip_prefix("profile")
                .filter(|r| r.is_empty() || r.starts_with('-'))
            {
                // 编辑资料（#469），见 `profile_edit::debug_run`。
                profile_edit::debug_run(rest);
            } else if let Some(rest) = action
                .strip_prefix("privacy")
                .filter(|r| r.is_empty() || r.starts_with('-'))
            {
                // 空间隐私设置（#469）。
                profile_edit::debug_run_privacy(rest);
            } else if let Some(rest) = action
                .strip_prefix("article")
                .filter(|r| r.starts_with(['-', '=']))
            {
                // 图文 / 专栏与文集（#495），见 `article::debug_run`。
                article::debug_run(rest);
            } else if let Some(rest) = action
                .strip_prefix("topic")
                .filter(|r| r.starts_with(['-', '=']))
            {
                // 话题页与话题推荐（#496），见 `topic::debug_run`。
                topic::debug_run(rest);
            } else if let Some(rest) = action
                .strip_prefix("match")
                .filter(|r| r.starts_with(['-', '=']))
            {
                // 比赛详情（#656），见 `match_info::debug_run`。
                match_info::debug_run(rest);
            } else if let Some(rest) = action
                .strip_prefix("bubble")
                .filter(|r| r.starts_with(['-', '=']))
            {
                // 部落（#656），见 `bubble::debug_run`。
                bubble::debug_run(rest);
            } else if let Some(rest) = action
                .strip_prefix("music")
                .filter(|r| r.starts_with(['-', '=']))
            {
                // 音乐详情（#655），见 `music::debug_run`。
                music::debug_run(rest);
            } else if let Some(rest) = action
                .strip_prefix("pgc-index")
                .filter(|r| r.starts_with(['-', '=']))
            {
                // 番剧 / 影视索引（#657），见 `pgc_index::debug_run`。
                pgc_index::debug_run(rest);
            } else if let Some(rest) = action
                .strip_prefix("pgc-review")
                .filter(|r| r.starts_with(['-', '=']))
            {
                // 番剧点评（#658），见 `pgc_review::debug_run`。
                pgc_review::debug_run(rest);
            } else if let Some(rest) = action
                .strip_prefix("dyn")
                .filter(|r| r.is_empty() || r.starts_with('-'))
            {
                // 动态页（#490），见 `dyn_feed::debug_run`。
                dyn_feed::debug_run(rest);
            } else if action == "back" {
                nav::back();
            } else if action == "fullscreen"
                && let Some(app) = weak.upgrade()
            {
                app.global::<Player>().invoke_toggle_fullscreen();
            } else if let Some(n) = action
                .strip_prefix("speed-step=")
                .and_then(|n| n.parse().ok())
                && let Some(app) = weak.upgrade()
            {
                // 倍速（#399）：等同 `,`（-1）/ `.`（1）。
                app.global::<Player>().invoke_step_speed(n);
            } else if let Some(spec) = action.strip_prefix("pan=")
                && let Some(app) = weak.upgrade()
            {
                debug_pan(&app, spec);
            } else if action == "pan-end"
                && let Some(app) = weak.upgrade()
            {
                app.global::<Player>().invoke_pan_end();
            } else if action == "double-tap"
                && let Some(app) = weak.upgrade()
            {
                app.global::<Player>().invoke_double_tap();
            } else if let Some(on) = action.strip_prefix("long-press=")
                && let Some(app) = weak.upgrade()
            {
                // 长按倍速（#399）：1 按下、0 松开；`demo` 不播放也摆出底栏与
                // 「x倍速中」（锁屏时 mpv 不出帧、进不了就绪态，出图用）。
                let p = app.global::<Player>();
                if on == "demo" {
                    p.set_phase(crate::PlayerPhase::Ready);
                    p.set_paused(true);
                    p.set_long_pressing(true);
                } else {
                    p.invoke_long_press(on == "1");
                }
            }
        });
    }
}

/// `KK_NAV` 的 `pan=x0/y0/x1/y1`（#401）：按全窗口播放页的尺寸送一次滑动，不松手。
fn debug_pan(app: &AppWindow, spec: &str) {
    let v: Vec<f32> = spec.split('/').filter_map(|n| n.parse().ok()).collect();
    let [x0, y0, x1, y1] = v[..] else {
        eprintln!("KK_NAV pan 应为 x0/y0/x1/y1，收到 {spec:?}");
        return;
    };
    let size = app.window().size().to_logical(app.window().scale_factor());
    let p = app.global::<Player>();
    p.invoke_pan_start(x0, y0, size.width, size.height);
    for i in 1..=10 {
        let t = i as f32 / 10.0;
        p.invoke_pan_move(x0 + (x1 - x0) * t, y0 + (y1 - y0) * t);
    }
}

/// `KK_NAV` 里 `later…` 那几个动作（#423），`rest` 是去掉 `later` 之后的部分。
fn debug_later(weak: &slint::Weak<AppWindow>, rest: &str) {
    let Some(app) = weak.upgrade() else { return };
    let ui = app.global::<Later>();
    if rest.is_empty() {
        app.invoke_open_page(later::LATER_PAGE);
    } else if let Some(n) = rest.strip_prefix("-tab=").and_then(|n| n.parse().ok()) {
        ui.invoke_select_tab(n);
    } else if let Some(n) = rest.strip_prefix("-select=").and_then(|n| n.parse().ok()) {
        ui.invoke_long_pressed(n);
    } else if let Some(order) = rest.strip_prefix("-sort=") {
        ui.invoke_set_sort(order == "asc");
    } else if rest == "-sort-menu" {
        app.invoke_show_later_menu(false);
    } else if rest == "-clear-menu" {
        app.invoke_show_later_menu(true);
    } else if let Some(n) = rest.strip_prefix("-clear=").and_then(|n| n.parse().ok()) {
        ui.invoke_clear(n);
    } else if let Some(n) = rest.strip_prefix("-remove=").and_then(|n| n.parse().ok()) {
        ui.invoke_remove(n);
    } else if rest == "-copy" {
        ui.invoke_copy_selected(true);
    } else if rest == "-move" {
        ui.invoke_copy_selected(false);
    } else if let Some(k) = rest.strip_prefix("-search=") {
        later::debug_search(k);
    }
}

/// 调试：按下再松开一个组合键（`KK_NAV` 的 `key=`）。修饰键先按后松，
/// Slint 据此算 `event.modifiers`。
fn debug_keys(app: &AppWindow, spec: &str) {
    use slint::platform::{Key, WindowEvent};
    let mut parts: Vec<&str> = spec.split('+').collect();
    let Some(last) = parts.pop() else { return };
    let modifier = |m: &str| -> Option<slint::SharedString> {
        Some(match m {
            "ctrl" => Key::Control.into(),
            "alt" => Key::Alt.into(),
            "shift" => Key::Shift.into(),
            _ => return None,
        })
    };
    let key: slint::SharedString = match last {
        "f5" => Key::F5.into(),
        "f11" => Key::F11.into(),
        "esc" => Key::Escape.into(),
        "left" => Key::LeftArrow.into(),
        "right" => Key::RightArrow.into(),
        "up" => Key::UpArrow.into(),
        "down" => Key::DownArrow.into(),
        "space" => " ".into(),
        other => other.into(),
    };
    let mods: Vec<_> = parts.into_iter().filter_map(modifier).collect();
    let w = app.window();
    for m in &mods {
        w.dispatch_event(WindowEvent::KeyPressed { text: m.clone() });
    }
    w.dispatch_event(WindowEvent::KeyPressed { text: key.clone() });
    w.dispatch_event(WindowEvent::KeyReleased { text: key });
    for m in mods.into_iter().rev() {
        w.dispatch_event(WindowEvent::KeyReleased { text: m });
    }
}

fn schedule_snapshot(app: &AppWindow) {
    let Ok(path) = std::env::var("KK_SNAPSHOT") else {
        return;
    };
    let ms = std::env::var("KK_SNAPSHOT_MS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(6000);
    let scrolls: u32 = std::env::var("KK_SCROLL")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let weak = app.as_weak();
    // 先滚，等新的一页回来，再出图。
    if scrolls > 0 {
        let weak = weak.clone();
        slint::Timer::single_shot(Duration::from_millis(ms / 2), move || {
            if let Some(app) = weak.upgrade() {
                app.invoke_debug_scroll(i32::try_from(scrolls).unwrap_or(i32::MAX));
            }
        });
    }
    if std::env::var("KK_SERIES_PICKER").is_ok_and(|v| v == "1") {
        let weak = weak.clone();
        slint::Timer::single_shot(Duration::from_millis(ms * 3 / 4), move || {
            if let Some(app) = weak.upgrade() {
                app.global::<PopularFeed>().set_debug_picker(true);
            }
        });
    }
    slint::Timer::single_shot(Duration::from_millis(ms), move || {
        let Some(app) = weak.upgrade() else { return };
        player::prepare_snapshot();
        match app.window().take_snapshot() {
            Ok(buf) => {
                let (w, h) = (buf.width(), buf.height());
                match image::RgbaImage::from_raw(w, h, buf.as_bytes().to_vec()) {
                    Some(img) => match img.save(&path) {
                        Ok(()) => println!("SNAPSHOT 已写 {path} ({w}x{h})"),
                        Err(e) => eprintln!("SNAPSHOT 写文件失败：{e}"),
                    },
                    None => eprintln!("SNAPSHOT 像素缓冲尺寸对不上：{w}x{h}"),
                }
            }
            Err(e) => eprintln!("SNAPSHOT take_snapshot 失败：{e}"),
        }
        let _ = slint::quit_event_loop();
    });
}
