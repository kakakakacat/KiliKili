//! 返回栈（RFC §7.2 模块 0「导航框架与返回栈」，随 #369 落地）。
//!
//! 栈里记的是首页之上叠了哪些页：二级页只记页号（它们的状态在各自的
//! global 里，一直留着）；详情页记 BV 号，返回时按 BV 号让 [`crate::detail`]
//! 把那一条重新摆出来（它缓存了最近看过的几条，不重新请求）。
//!
//! 页号与 `app.slint` 的 `page` 一致：1 每周必看、2 入站必刷、3 搜索、
//! 4 搜索结果、5 视频详情、6 扫码登录（#408）、7 账号管理（#409）、8 登录设备、9 日志表格（#412）、
//! 10 我的（#421）、11 观看记录、12 搜索观看记录（#422）、13 稍后再看、
//! 14 搜索稍后再看（#423）、15 收藏、16 收藏夹详情、17 收藏夹内搜索（#424）、
//! 29 UP 主空间（#459）、30 最近投币 / 点赞全量页（#461）、39 动态（#490）、40 动态详情（#494）、
//! 41 图文 / 专栏详情、42 文集（#495）、43 话题、44 话题推荐（#496）、50 直播间（#566）、51 直播弹幕屏蔽（#571）、52 消息、53 二级会话列表（#553）、54 回复我的、55 @我（#554）、56 收到的赞、57 点赞详情、58 系统通知（#555）、61 私信详情（#556）、62 私信会话设置（#558）、63 消息设置、65 消息屏蔽词（#559）、64 直播全部标签（#572）、67 通讯录（#560）、80 设置首页、81 设置分类二级页（#615）、85 错误日志（#628）、131 问题反馈（#794）、87 设置搜索（#629）、90 离线缓存、91 正在缓存、92 离线缓存搜索（#650）、96 离线缓存合集分 P、97 离线缓存条目页（#651）、100 音频页（#653）、
//! 102 比赛详情、103 部落（#656）、110 音乐详情、111 使用该 BGM 的视频（#655）、116 番剧点评（#658）、
//! 120 番剧 / 影视索引（#657）、130 内置网页（#661）、132 粉丝勋章（#1006）。
//! 栈空 = 首页（`page == 0`）。
//!
//! UP 主空间同详情页，栈里记 mid：空间里点粉丝、再点进另一个人的空间，返回时
//! 按 mid 让 [`crate::space`] 把上一个人重新摆出来。动态详情记动态 id，返回时按 id
//! 让 [`crate::dyn_detail`] 重摆（它缓存了最近几张卡）；图文 / 专栏记（种类, id），
//! 同样由 [`crate::article`] 从缓存重摆。
//!
//! 线程模型：只在 UI 线程上动，所以用 `thread_local`。

use std::cell::RefCell;

use slint::{ComponentHandle, Weak};

use crate::{AppWindow, DynUp, Nav};

/// 详情页的页号。
pub const VIDEO_PAGE: i32 = 5;

/// 栈的深度上限。一路点相关推荐可以无限深；最早的那些丢掉，返回到头就是
/// 首页。基线的 Navigator 不设上限，但每层都留着一整个播放器页面，
/// 这里只留一条 BV 号，深度只是个兜底。
const MAX_DEPTH: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq)]
enum Entry {
    Page(i32),
    Video(String),
    /// UP 主空间（#459），记 mid。
    Space(i64),
    /// 动态详情（#494），记动态 id。
    Dyn(String),
    /// 图文 / 专栏详情（#495），记（种类, id）。
    Article(bili_domain::article::ArticleKind, String),
    /// 话题页（#496），记（话题 id, 进来时带的名字）。
    Topic(String, String),
    /// 直播间（#566），记房间号。
    Live(i64),
    /// 私信详情（#556），记对方 mid（talker id）。
    Chat(i64),
    /// 私信会话设置（#558），记对方 mid。
    ChatSetting(i64),
    /// 消息设置（#559），记 `ImSettingType`（子设置页同一个组件）。
    MsgSetting(i32),
    /// 离线播放（#652），记条目目录。用的是详情页。
    Offline(std::path::PathBuf),
    /// 番剧 / 影视详情播放页（#903），记（季 id, 分集 id）。用的是详情页。
    /// 摆出来之后改记成（季 id, 无），返回时停在这一季最后播的那一集。
    Pgc(Option<i64>, Option<i64>),
    /// 课堂（课程）详情播放页（#919），同上；同一个页面换一种模式。
    Pugv(Option<i64>, Option<i64>),
    /// 比赛详情（#656），记比赛 id。
    Match(i64),
    /// 部落（#656），记部落 id。
    Bubble(String),
    /// 音乐（BGM）详情（#655），记 `music_id`。
    Music(String),
    /// 使用该 BGM 的视频（#655），记 `music_id`。
    MusicVideos(String),
    /// 内置网页（#661），记 [`crate::web_page`] 给的实例号。
    // 退回系统浏览器的平台不建网页页（`web_page.rs` 的兜底实现）。
    #[cfg_attr(
        not(all(any(windows, target_os = "macos"), feature = "webview")),
        allow(dead_code)
    )]
    Web(u64),
}

impl Entry {
    fn page(&self) -> i32 {
        match self {
            Self::Page(p) => *p,
            Self::Video(_) | Self::Offline(_) | Self::Pgc(..) | Self::Pugv(..) => VIDEO_PAGE,
            Self::Space(_) => crate::space::SPACE_PAGE,
            Self::Dyn(_) => crate::dyn_detail::DYN_DETAIL_PAGE,
            Self::Article(..) => crate::article::ARTICLE_PAGE,
            Self::Topic(..) => crate::topic::TOPIC_PAGE,
            Self::Live(_) => crate::live_room::LIVE_ROOM_PAGE,
            Self::Chat(_) => crate::whisper::detail::PAGE,
            Self::ChatSetting(_) => crate::whisper::setting::PAGE,
            Self::MsgSetting(_) => crate::whisper::msg_setting::PAGE,
            Self::Match(_) => crate::match_info::PAGE,
            Self::Bubble(_) => crate::bubble::PAGE,
            Self::Music(_) => crate::music::PAGE,
            Self::MusicVideos(_) => crate::music::VIDEOS_PAGE,
            Self::Web(_) => crate::web_page::PAGE,
        }
    }
}

struct State {
    window: Weak<AppWindow>,
    stack: Vec<Entry>,
}

crate::ui_local::ui_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
    /// 下一次 `set_page` 的转场方向（#769）：1 打开、-1 返回、0 不滑。用过即复位成 1。
    static NEXT_DIR: std::cell::Cell<i32> = const { std::cell::Cell::new(1) };
}

/// 接到窗口上。必须在 UI 线程调。
pub fn install(app: &AppWindow) {
    let settings = crate::store::current_settings();
    app.set_use_side_nav(settings.bool("useSideBar"));
    app.set_hide_side_nav_labels(settings.bool("hideSideBarLabel"));
    app.set_optimize_tablet_nav(settings.bool("optTabletNav"));
    let ui = app.global::<Nav>();
    ui.on_open_video(|bvid| open_video(bvid.as_str()));
    ui.on_open_page(open_page);
    ui.on_back(back);
    ui.on_switch_root(switch_root);
    ui.on_replace_video(|bvid| replace_video(bvid.as_str()));
    ui.on_open_space(|mid| {
        if let Ok(mid) = mid.trim().parse::<i64>() {
            open_space(mid);
        }
    });
    STATE.set(Some(State {
        window: app.as_weak(),
        stack: Vec::new(),
    }));
}

fn push(entry: Entry) {
    STATE.with_borrow_mut(|s| {
        let Some(s) = s.as_mut() else { return };
        // 同一页连点两次（双击卡片、合集里点当前这条）不重复压栈。
        if s.stack.last() == Some(&entry) {
            return;
        }
        s.stack.push(entry);
        if s.stack.len() > MAX_DEPTH {
            s.stack.remove(0);
        }
    });
}

// 只有从消息中心进入的聊天才有可用的左栏。连续切换会话时仍沿用同一列表；
// 从个人空间直接进私信或从折叠列表进来，都不能把上一次的主列表带进来。
fn inbox_peer(stack: &[Entry]) -> Option<i64> {
    let (Entry::Chat(peer), previous) = stack.split_last()? else {
        return None;
    };
    let source = previous.iter().rev().find(|e| !matches!(e, Entry::Chat(_)));
    matches!(source, Some(Entry::Page(crate::whisper::PAGE))).then_some(*peer)
}

fn set_page(p: i32) {
    // 离开详情页就停播，不留声音（#373）。
    if p != VIDEO_PAGE {
        crate::danmaku_send::leave();
        crate::detail::leave();
    }
    // 离开直播间同样停播（#566）。
    if p != crate::live_room::LIVE_ROOM_PAGE {
        crate::live_room::leave();
    }
    // 离开直播弹幕屏蔽页：把规则交回直播间（#571）。要在直播间 `restore` 前。
    if p != crate::live_room::dm_block::PAGE {
        crate::live_room::dm_block::leave();
    }
    // 离开登录页就停止轮询二维码（#408）。
    if p != crate::login::LOGIN_PAGE {
        crate::login::leave();
    }
    // 回到首页时看看有没有新动态（#490，五分钟内只取一次）。
    if p == 0 {
        crate::dyn_feed::check_unread();
    }
    // 进「我的」页查消息红点（入口在那里，#700）、回到消息列表按需刷新（#553）。
    crate::whisper::page_shown(p);
    // 回到设置首页重看有没有账号（#615）。
    crate::settings::page_shown(p);
    // 音频页（#653）：开视频 / 直播间时暂停它，回到音频页时重查空降片段。
    crate::audio::page_shown(p);
    // 内置网页（#661）：原生 WebView 只在网页页露出来时显示。
    crate::web_page::page_shown(p);
    STATE.with_borrow(|s| {
        if let Some(app) = s.as_ref().and_then(|s| s.window.upgrade()) {
            let selected = s.as_ref().and_then(|state| inbox_peer(&state.stack));
            app.global::<crate::Whisper>()
                .set_selected_peer(selected.map(|id| id.to_string()).unwrap_or_default().into());
            app.set_nav_dir(NEXT_DIR.with(|d| d.replace(1)));
            if app.get_page() == p {
                // 同一页换内容（详情页里点推荐、再返回，#969）：`page` 不变就不会
                // 触发转场，改为踢一下 `page-kick`。
                app.set_page_kick(app.get_page_kick().wrapping_add(1));
            } else {
                app.set_page(p);
            }
        }
    });
}

/// 打开二级页：压栈并露出那一页。各页打开时要做的事（取数、聚焦输入框）
/// 在 `app.slint` 的 `open-page` 里，那里先调到这儿。
pub fn open_page(p: i32) {
    push(Entry::Page(p));
    set_page(p);
}

/// 从别的页面（不是详情页）打开视频：不再是播放全部（#433）。从详情页里点
/// 相关推荐不清——返回到列表里那条时还要显示播放列表。
fn leave_play_all_unless_on_detail() {
    let on_detail = STATE.with_borrow(|s| {
        s.as_ref()
            .and_then(|s| s.window.upgrade())
            .is_some_and(|app| app.get_page() == VIDEO_PAGE)
    });
    if !on_detail {
        crate::play_all::clear();
    }
}

/// 打开一条视频的详情页。
pub fn open_video(bvid: &str) {
    if bvid.is_empty() {
        return;
    }
    leave_play_all_unless_on_detail();
    push(Entry::Video(bvid.to_owned()));
    set_page(VIDEO_PAGE);
    crate::detail::open(bvid);
}

/// 评论入口只在这次打开时定位，返回旧视频不会重复消费锚点。
pub fn open_video_comment(
    bvid: &str,
    resume: Option<crate::detail::Resume>,
    jump: bili_domain::reply_jump::ReplyJump,
) {
    if bvid.is_empty() {
        return;
    }
    leave_play_all_unless_on_detail();
    push(Entry::Video(bvid.to_owned()));
    set_page(VIDEO_PAGE);
    crate::detail::open_comment(bvid, resume, jump);
}

/// 打开一条视频并从观看记录的位置续播（#422）。返回栈里只记 BV 号：
/// 返回到这一条时按普通打开处理。
pub fn open_video_at(bvid: &str, resume: crate::detail::Resume) {
    if bvid.is_empty() {
        return;
    }
    leave_play_all_unless_on_detail();
    push(Entry::Video(bvid.to_owned()));
    set_page(VIDEO_PAGE);
    crate::detail::open_at(bvid, resume);
}

/// 打开 UP 主空间（#459，基线 `/member?mid=`）。`mid` 不是正数时不响应。
pub fn open_space(mid: i64) {
    open_space_with(mid, None);
}

/// 从视频页的 UP 主进空间（基线 `/member?mid=&from_view_aid=`）：投稿列表能
/// 定位到这条稿件（#462）。
pub fn open_space_from(mid: i64, aid: i64) {
    open_space_with(mid, (aid > 0).then_some(aid));
}

fn open_space_with(mid: i64, from_view_aid: Option<i64>) {
    if mid <= 0 {
        return;
    }
    push(Entry::Space(mid));
    set_page(crate::space::SPACE_PAGE);
    crate::space::open(mid, from_view_aid);
}

/// 打开动态详情（#494）：压栈并露出那一页。摆什么由 [`crate::dyn_detail`] 管。
pub fn open_dyn(id: &str) {
    if id.is_empty() {
        return;
    }
    push(Entry::Dyn(id.to_owned()));
    set_page(crate::dyn_detail::DYN_DETAIL_PAGE);
}

/// 打开图文 / 专栏详情（#495）：压栈并露出那一页。摆什么由 [`crate::article`] 管。
pub fn open_article(kind: bili_domain::article::ArticleKind, id: &str) {
    push(Entry::Article(kind, id.to_owned()));
    set_page(crate::article::ARTICLE_PAGE);
}

/// 打开话题页（#496）：压栈并露出那一页。摆什么由 [`crate::topic`] 管。
pub fn open_topic(id: &str, name: &str) {
    push(Entry::Topic(id.to_owned(), name.to_owned()));
    set_page(crate::topic::TOPIC_PAGE);
}

/// 打开直播间（#566）：压栈并露出那一页。取流与摆放由 [`crate::live_room`] 管。
pub fn open_live_room(room_id: i64) {
    push(Entry::Live(room_id));
    set_page(crate::live_room::LIVE_ROOM_PAGE);
}

/// 打开私信详情（#556）：压栈并露出那一页。取数与摆放由
/// [`crate::whisper::detail`] 管。
pub fn open_chat(talker_id: i64) {
    push(Entry::Chat(talker_id));
    set_page(crate::whisper::detail::PAGE);
}

/// 打开私信会话设置（#558）：压栈并露出那一页。取数与摆放由
/// [`crate::whisper::setting`] 管。
pub fn open_chat_setting(talker_uid: i64) {
    push(Entry::ChatSetting(talker_uid));
    set_page(crate::whisper::setting::PAGE);
}

/// 打开消息设置（#559）：压栈并露出那一页。取数与摆放由
/// [`crate::whisper::msg_setting`] 管。
pub fn open_msg_setting(setting_type: i32) {
    push(Entry::MsgSetting(setting_type));
    set_page(crate::whisper::msg_setting::PAGE);
}

/// 打开比赛详情（#656）：压栈并露出那一页。取数与摆放由 [`crate::match_info`] 管。
pub fn open_match(cid: i64) {
    push(Entry::Match(cid));
    set_page(crate::match_info::PAGE);
}

/// 打开部落（#656）：压栈并露出那一页。取数与摆放由 [`crate::bubble`] 管。
pub fn open_bubble(id: &str) {
    push(Entry::Bubble(id.to_owned()));
    set_page(crate::bubble::PAGE);
}

/// 打开音乐详情（#655）：压栈并露出那一页。取数与摆放由 [`crate::music`] 管。
pub fn open_music(music_id: &str) {
    push(Entry::Music(music_id.to_owned()));
    set_page(crate::music::PAGE);
}

/// 打开内置网页（#661）：压栈并露出那一页。WebView 由 [`crate::web_page`] 管。
#[cfg_attr(
    not(all(any(windows, target_os = "macos"), feature = "webview")),
    allow(dead_code)
)]
pub fn open_web(id: u64) {
    push(Entry::Web(id));
    set_page(crate::web_page::PAGE);
}

/// 打开「使用该 BGM 的视频」（#655）。取数与摆放由 [`crate::music`] 管。
pub fn open_music_videos(music_id: &str) {
    push(Entry::MusicVideos(music_id.to_owned()));
    set_page(crate::music::VIDEOS_PAGE);
}

/// 栈顶的动态详情换成图文页（按 id 打开动态、取回来发现是图文，#495）。
pub fn replace_with_article(kind: bili_domain::article::ArticleKind, id: &str) {
    STATE.with_borrow_mut(|s| {
        let Some(s) = s.as_mut() else { return };
        if matches!(s.stack.last(), Some(Entry::Dyn(_))) {
            s.stack.pop();
        }
    });
    open_article(kind, id);
}

/// 离线播放一条缓存（#652）：用详情页，播条目目录里的本地文件。
pub fn open_offline(entry_dir: &std::path::Path) {
    leave_play_all_unless_on_detail();
    push(Entry::Offline(entry_dir.to_owned()));
    set_page(VIDEO_PAGE);
    crate::download::play::open(entry_dir);
}

/// 打开番剧 / 影视详情播放页（#903，基线 `PageUtils.viewPgc`）。季 id 与
/// 分集 id 至少给一个；`progress_ms` 是起播位置（链接里的 `progress`）。
pub fn open_pgc(season_id: Option<i64>, ep_id: Option<i64>, progress_ms: Option<i64>) {
    if season_id.is_none() && ep_id.is_none() {
        return;
    }
    leave_play_all_unless_on_detail();
    push(Entry::Pgc(season_id, ep_id));
    set_page(VIDEO_PAGE);
    crate::pgc_detail::open(season_id, ep_id, progress_ms);
}

/// 打开课堂（课程）详情播放页（#919，基线 `PageUtils.viewPugv`）。季 id、分集 id
/// 至少给一个，或给那一讲的 `aid`（观看记录、稍后再看、投稿列表里的课程）。
pub fn open_pugv(
    season_id: Option<i64>,
    ep_id: Option<i64>,
    aid: Option<i64>,
    progress_ms: Option<i64>,
) {
    if season_id.is_none() && ep_id.is_none() {
        return;
    }
    leave_play_all_unless_on_detail();
    push(Entry::Pugv(season_id, ep_id));
    set_page(VIDEO_PAGE);
    crate::pgc_detail::open_pugv(season_id, ep_id, aid, progress_ms);
}

/// 按链接里第一个 `ep{id}` / `ss{id}` 进课程页（基线 `viewPgcFromUri(isPgc:
/// false)`）。认不出返回假。
pub fn open_pugv_uri(uri: &str, aid: Option<i64>, progress_ms: Option<i64>) -> bool {
    match bili_domain::link_route::pugv_from_uri(uri) {
        Some(bili_domain::link_route::LinkTarget::Pugv { season_id, ep_id }) => {
            open_pugv(
                season_id.and_then(|s| s.parse().ok()),
                ep_id,
                aid,
                progress_ms,
            );
            true
        }
        _ => false,
    }
}

/// 按链接里第一个 `ep{id}` / `ss{id}` 进番剧页（#904，基线 `viewPgcFromUri`，
/// `isPgc` 取默认真）。认不出返回假，调用方按基线退回别的去处。
pub fn open_pgc_uri(uri: &str, progress_ms: Option<i64>) -> bool {
    match pgc_ids(uri) {
        Some((season_id, ep_id)) => {
            open_pgc(season_id, ep_id, progress_ms);
            true
        }
        None => false,
    }
}

fn pgc_ids(uri: &str) -> Option<(Option<i64>, Option<i64>)> {
    match bili_domain::link_route::pgc_from_uri(uri)? {
        bili_domain::link_route::LinkTarget::Pgc {
            season_id, ep_id, ..
        } => Some((season_id.and_then(|s| s.parse().ok()), ep_id)),
        _ => None,
    }
}

/// 普通视频详情其实是番剧的一集（`redirect_url`，#904）：原地换成番剧页，
/// 替换栈顶的这条视频（基线 `viewPgcFromUri(redirectUrl, off: true)`）。认不出
/// 返回假。
pub fn replace_video_with_pgc(uri: &str) -> bool {
    let Some((season_id, ep_id)) = pgc_ids(uri) else {
        return false;
    };
    STATE.with_borrow_mut(|s| {
        let Some(s) = s.as_mut() else { return };
        if matches!(s.stack.last(), Some(Entry::Video(_))) {
            s.stack.pop();
        }
        s.stack.push(Entry::Pgc(season_id, ep_id));
    });
    set_page(VIDEO_PAGE);
    crate::pgc_detail::open(season_id, ep_id, None);
    true
}

/// 番剧页原地换季（基线 `changeSeason`）：替换栈顶而不是压栈。
pub fn replace_pgc(season_id: i64) {
    note_pgc(season_id);
    crate::pgc_detail::open(Some(season_id), None, None);
}

/// 番剧页摆出了哪一季：栈顶的番剧记录改记成这一季（链接进来时只知道分集
/// id），返回时按季重摆、停在最后播的那一集。
pub fn note_pgc(season_id: i64) {
    STATE.with_borrow_mut(|s| {
        let Some(s) = s.as_mut() else { return };
        match s.stack.last_mut() {
            Some(top @ Entry::Pgc(..)) => *top = Entry::Pgc(Some(season_id), None),
            Some(top @ Entry::Pugv(..)) => *top = Entry::Pugv(Some(season_id), None),
            _ => {}
        }
    });
}

/// 在当前详情页原地换一条视频（合集条目，#373）：替换栈顶而不是压栈，
/// 返回时直接回到进详情页之前的那一页。对齐基线：合集是在播放页里切换。
pub fn replace_video(bvid: &str) {
    if bvid.is_empty() {
        return;
    }
    STATE.with_borrow_mut(|s| {
        let Some(s) = s.as_mut() else { return };
        if matches!(s.stack.last(), Some(Entry::Video(_))) {
            s.stack.pop();
        }
        s.stack.push(Entry::Video(bvid.to_owned()));
    });
    set_page(VIDEO_PAGE);
    crate::detail::open(bvid);
}

/// 返回上一页。
pub fn back() {
    // 看大图（#799），盖在所有页面和浮层上面（轻提示除外）。
    if crate::image_viewer::close_top() {
        return;
    }
    // 「保存为图片」的分享卡片（#659），叠在所有页面上面。
    if crate::save_card::close_top() {
        return;
    }
    // 新版本弹框（#627），叠在所有页面上面。
    if crate::update_dialog::close_top() {
        return;
    }
    // 视频发弹幕面板与它的取色框（#766）。
    if crate::danmaku_send::close_top() {
        return;
    }
    // 直播间的切换路线面板与「未开播」框（#566）。
    // 粉丝勋章的删除须知、展示设置、直播间勋章选择框（#1006）：叠在所有页面上面，
    // 选择框开在直播间发弹幕面板之上，所以排在直播间前面。
    if crate::fans_medal::close_top() {
        return;
    }
    if crate::live_room::close_top() {
        return;
    }
    // 直播弹幕屏蔽页的输入框与确认框（#571）。
    if crate::live_room::dm_block::close_top() {
        return;
    }
    // 「分享至消息」面板（#560），叠在所有页面上面。
    if crate::whisper::pm_share::close_top() {
        return;
    }
    // 部落的排序框（#656）。
    if crate::bubble::close_top() {
        return;
    }
    // 番剧点评的确认框、菜单、写短评面板（#658）。
    if crate::pgc_review::close_top() {
        return;
    }
    // 直播分区详情的「显示菜单」（#573）。
    if crate::feeds::live_area_detail::close_menu() {
        return;
    }
    if crate::play_all::confirm_open() {
        crate::play_all::confirm_cancel();
        return;
    }
    // 叠在页面上的框先关（#423：选收藏夹、稍后再看的确认框）。
    if crate::fav_pick::is_open() {
        crate::fav_pick::close();
        return;
    }
    // 设置页的对话框（#615）。
    if crate::settings::close_top() {
        return;
    }
    // 消息设置的弹窗选择、消息屏蔽词的确认框与输入面板（#559）。
    if crate::whisper::msg_setting::close_top() || crate::whisper::keyword_block::close_top() {
        return;
    }
    // 私信会话设置的确认框（#558）。
    if crate::whisper::setting::close_confirm() {
        return;
    }
    // 消息页的长按菜单与确认框（#553）。
    if crate::whisper::overlay_open() {
        crate::whisper::close_overlay();
        return;
    }
    // 回复我的 / @我 的删除确认框（#554）。
    if crate::msg_feed::overlay_open() {
        crate::msg_feed::close_overlay();
        return;
    }
    // 收到的赞的长按菜单与确认框、系统通知的删除确认框（#555）。
    if crate::msg_like::overlay_open() {
        crate::msg_like::close_overlay();
        return;
    }
    if crate::later::confirm_open() {
        crate::later::confirm_cancel();
        return;
    }
    // 收藏夹详情 / 搜索（#424）：先关确认框，多选中先退出多选（基线 popScope）。
    if crate::fav_detail::confirm_open() {
        crate::fav_detail::confirm_cancel();
        return;
    }
    // 取消订阅的确认框（#428）。
    if crate::sub::confirm_open() {
        crate::sub::confirm_cancel();
        return;
    }
    // 关注分组的输入框 / 删除确认 / 管理菜单 / 设置分组面板（#430），叠在
    // 所有页面上面，先关。
    if crate::follow_tags::close_top() {
        return;
    }
    // 楼中楼（#769）：详情页的楼中楼面板 / 侧栏，动态详情里原地展开的楼。
    if crate::reply::close_top() {
        return;
    }
    // 关注页「已关注」的菜单、移除粉丝的确认框（#429）。
    if crate::follow::sheet_open() {
        crate::follow::close_sheet();
        return;
    }
    if crate::follow::confirm_open() {
        crate::follow::confirm_cancel();
        return;
    }
    // 黑名单的输入框与确认框（#431）。
    if crate::blacklist::prompt_open() {
        crate::blacklist::close_prompt();
        return;
    }
    if crate::blacklist::confirm_open() {
        crate::blacklist::confirm_cancel();
        return;
    }
    // 空间页头部的勋章墙（#467）。
    if crate::medal_wall::is_open() {
        crate::medal_wall::close();
        return;
    }
    // 发布页的辅助页：@、话题、投票、直播预约（#498），叠在发布页上面。
    if crate::dyn_pub_extra::close_top() {
        return;
    }
    // 发布 / 编辑动态页与转发面板（#497），叠在所有页面上面。
    if crate::dyn_publish::close_top() {
        return;
    }
    // 动态卡片的菜单、删除确认与选择框（#493）。
    if crate::dyn_menu::close_top() {
        return;
    }
    // 空间页的菜单与各个框（#460），叠在所有页面上面。
    if crate::space_action::close_top() {
        return;
    }
    // 编辑资料页的输入框与性别框（#469）。
    if crate::profile_edit::close_top() {
        return;
    }
    // 音频页的播放列表、播放设置与排序菜单（#653）。
    if crate::audio::close_top() {
        return;
    }
    // 内置网页的菜单与确认框（#661）。
    if crate::web_page::close_top() {
        return;
    }
    // 编辑收藏夹的封面框（#425）。
    if crate::fav_edit::cover_menu_open() {
        crate::fav_edit::close_cover_menu();
        return;
    }
    // 动态 UP 主抽屉叠在根页导航之上；返回先合拢抽屉再换页。
    if STATE.with_borrow(|s| {
        let Some(app) = s.as_ref().and_then(|s| s.window.upgrade()) else {
            return false;
        };
        let up = app.global::<DynUp>();
        if !up.get_drawer_open() {
            return false;
        }
        up.set_drawer_open(false);
        true
    }) {
        return;
    }
    let page = STATE.with_borrow(|s| {
        s.as_ref()
            .and_then(|s| s.window.upgrade())
            .map_or(0, |app| app.get_page())
    });
    // 从选人模式的通讯录返回：告诉分享面板什么都没选（#560）。
    if page == crate::follow::CONTACT_PAGE {
        crate::follow::contact_left();
    }
    // 离开编辑页：上传还在跑就取消（#425）。
    if page == crate::fav_edit::EDIT_PAGE {
        crate::fav_edit::leave_edit();
    }
    // 详情页的收藏面板（#427）。面板挂在详情页上，别的页（新建收藏夹页）
    // 返回时不该先关它。
    if page == VIDEO_PAGE && crate::fav_panel::is_open() {
        crate::fav_panel::close();
        return;
    }
    // 详情页的投币框（#757）。
    if page == VIDEO_PAGE && crate::video_actions::close_top() {
        return;
    }
    // 详情页的缓存面板（#649）。
    if page == VIDEO_PAGE && crate::download::panel::is_open() {
        crate::download::panel::close();
        return;
    }
    if page == VIDEO_PAGE && crate::episodes::close_panel() {
        return;
    }
    // 离线缓存各页的选项框、确认框与多选（#650）。
    if crate::download::pages::close_top(page) {
        return;
    }
    if crate::fav_detail::selecting(page) {
        crate::fav_detail::leave_select(page);
        return;
    }
    let top = STATE.with_borrow_mut(|s| {
        let s = s.as_mut()?;
        s.stack.pop()?;
        Some(s.stack.last().cloned())
    });
    // 栈本来就空：已经在首页。
    let Some(top) = top else { return };
    // 从音频页返回：停播、销毁播放器（基线 `onClose`，#653）。
    if page == crate::audio::AUDIO_PAGE {
        crate::audio::close();
    }
    // 从内置网页返回：销毁这一页的 WebView（#661）。
    if page == crate::web_page::PAGE {
        crate::web_page::popped();
    }
    NEXT_DIR.set(-1);
    set_page(top.as_ref().map_or(0, Entry::page));
    match top {
        Some(Entry::Video(bvid)) => crate::detail::open(&bvid),
        Some(Entry::Offline(dir)) => crate::download::play::open(&dir),
        Some(Entry::Pgc(season_id, ep_id)) => crate::pgc_detail::open(season_id, ep_id, None),
        Some(Entry::Pugv(season_id, ep_id)) => {
            crate::pgc_detail::open_pugv(season_id, ep_id, None, None);
        }
        Some(Entry::Space(mid)) => crate::space::restore(mid),
        Some(Entry::Dyn(id)) => crate::dyn_detail::restore(&id),
        Some(Entry::Article(kind, id)) => crate::article::restore(kind, &id),
        Some(Entry::Topic(id, name)) => crate::topic::restore(&id, &name),
        Some(Entry::Live(room_id)) => crate::live_room::restore(room_id),
        Some(Entry::Chat(talker_id)) => crate::whisper::detail::restore(talker_id),
        Some(Entry::ChatSetting(talker)) => crate::whisper::setting::restore(talker),
        Some(Entry::MsgSetting(t)) => crate::whisper::msg_setting::restore(t),
        Some(Entry::Match(cid)) => crate::match_info::restore(cid),
        Some(Entry::Bubble(id)) => crate::bubble::restore(&id),
        Some(Entry::Music(id)) => crate::music::restore(&id),
        Some(Entry::MusicVideos(id)) => crate::music::restore_videos(&id),
        Some(Entry::Web(id)) => crate::web_page::restore(id),
        _ => {}
    }
}

/// 清空返回栈、回到首页（#615：设置页登出主账号后，基线 `Get.until(isFirst)`
/// ——设置页之上可能还叠着二级页，逐级返回会把登出前的页面再露一遍）。
pub fn go_home() {
    crate::audio::close();
    crate::web_page::close_all();
    STATE.with_borrow_mut(|s| {
        if let Some(s) = s.as_mut() {
            s.stack.clear();
        }
    });
    NEXT_DIR.set(0);
    set_page(0);
}

/// 底栏切「首页 / 动态 / 我的」（#448，基线 `NavigationBarType`）：它们是
/// 并列的根页，切换时清空返回栈；非首页单独压一层，返回键回到首页（基线
/// 「返回时直接退出」关着时先回到第一个 tab）。
pub fn switch_root(p: i32) {
    crate::web_page::close_all();
    STATE.with_borrow_mut(|s| {
        if let Some(s) = s.as_mut() {
            s.stack.clear();
        }
    });
    if p != 0 {
        push(Entry::Page(p));
    }
    NEXT_DIR.set(0);
    set_page(p);
}

/// 返回栈里还有没有直播间 `room_id`（#1005：压了别的页时直播观看心跳不停，
/// 直播间出栈才停）。
pub fn has_live(room_id: i64) -> bool {
    STATE.with_borrow(|s| {
        s.as_ref()
            .is_some_and(|s| s.stack.contains(&Entry::Live(room_id)))
    })
}

/// 当前栈顶是不是首页（鼠标侧键据此决定吃不吃这次按键）。
#[cfg(not(any(target_os = "android", target_os = "ios")))]
pub fn at_home() -> bool {
    STATE.with_borrow(|s| s.as_ref().is_none_or(|s| s.stack.is_empty()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inbox_rail_tracks_only_chats_from_the_main_list() {
        use Entry::{Chat, Page, Space};
        let inbox = Page(crate::whisper::PAGE);
        assert_eq!(inbox_peer(&[inbox.clone(), Chat(31), Chat(42)]), Some(42));
        assert_eq!(inbox_peer(&[inbox.clone(), Space(2), Chat(31)]), None);
        assert_eq!(
            inbox_peer(&[inbox, Page(crate::whisper::SEC_PAGE), Chat(31)]),
            None
        );
        assert_eq!(inbox_peer(&[Chat(31)]), None);
        assert_eq!(inbox_peer(&[]), None);
    }

    #[test]
    fn video_entries_map_to_the_detail_page() {
        assert_eq!(Entry::Video("BV1".to_owned()).page(), VIDEO_PAGE);
        assert_eq!(Entry::Page(3).page(), 3);
        assert_eq!(Entry::Space(1).page(), crate::space::SPACE_PAGE);
        assert_eq!(
            Entry::Dyn("1".to_owned()).page(),
            crate::dyn_detail::DYN_DETAIL_PAGE
        );
        assert_eq!(
            Entry::Article(bili_domain::article::ArticleKind::Read, "1".to_owned()).page(),
            crate::article::ARTICLE_PAGE
        );
        assert_eq!(
            Entry::Topic("1".to_owned(), String::new()).page(),
            crate::topic::TOPIC_PAGE
        );
        assert_eq!(Entry::Live(1).page(), crate::live_room::LIVE_ROOM_PAGE);
        assert_eq!(Entry::Chat(1).page(), crate::whisper::detail::PAGE);
        assert_eq!(Entry::ChatSetting(1).page(), crate::whisper::setting::PAGE);
        assert_eq!(
            Entry::MsgSetting(0).page(),
            crate::whisper::msg_setting::PAGE
        );
        assert_eq!(Entry::Match(1).page(), crate::match_info::PAGE);
        assert_eq!(Entry::Music("MA1".to_owned()).page(), crate::music::PAGE);
        assert_eq!(
            Entry::MusicVideos("MA1".to_owned()).page(),
            crate::music::VIDEOS_PAGE
        );
        assert_eq!(Entry::Bubble("1".to_owned()).page(), crate::bubble::PAGE);
        assert_eq!(Entry::Web(1).page(), crate::web_page::PAGE);
    }
}
