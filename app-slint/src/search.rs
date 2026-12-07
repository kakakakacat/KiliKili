//! 搜索页（#362，模块 2）：首页搜索框的默认词、热搜、搜索发现、联想词、
//! 搜索历史。对应 Flutter 的 `SSearchController` / `BaseSearchController`。
//!
//! 接口与规则都是现成的 Rust（Flutter 也在用）：`bili_api::search` 的
//! `fetch_default_word` / `fetch_trending` / `fetch_recommend` / `fetch_suggest`，
//! 历史的去重与置顶在 `bili_domain::search`（#361）。这里只有宿主的活：何时发
//! 请求、停顿多久再取联想词、历史存到哪（[`crate::store`]）。
//!
//! 线程模型同 `feeds.rs`：状态只在 UI 线程上动。

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use bili_api::search;
use bili_api::transport_reqwest::ReqwestTransport;
use bili_core::image_url;
use bili_domain::search::{SearchTrendingItem, record_search_history, remove_search_history};
use slint::{ComponentHandle, Image, Model, ModelRc, SharedString, VecModel, Weak};
use tokio::runtime::Handle;

use crate::covers::Covers;
use crate::session::{Session, api};
use crate::store::Store;
use crate::{AppWindow, FeedPhase, HotWord, SearchFeed, Span, SuggestRow};

/// 停顿多久再取联想词。与 Flutter `DebounceStreamMixin` 的 200 ms 一致。
const SUGGEST_DEBOUNCE: Duration = Duration::from_millis(200);

/// 大家都在搜取几条。与 Flutter `queryTrendingList` 的 `limit: 10` 一致。
const TRENDING_LIMIT: i64 = 10;

/// 搜索历史是用户数据，不进设置项表，留在宿主存储的顶层键（见 `store.rs`）。
pub(crate) const KEY_HISTORY: &str = "search.history";
/// 「记录搜索」开关，默认开（Flutter `Pref.recordSearchHistory` 默认 true）。
const KEY_RECORD: &str = bili_domain::settings::keys::RECORD_SEARCH_HISTORY;
/// 其它设置里的搜索开关（#624）：联想词、大家都在搜、搜索发现、首页搜索框默认词。
const KEY_SUGGEST: &str = "searchSuggestion";
const KEY_TRENDING: &str = "enableHotKey";
const KEY_DISCOVER: &str = "enableSearchRcmd";
const KEY_DEFAULT_WORD: &str = "enableSearchWord";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Board {
    Trending,
    Discover,
}

struct State {
    window: Weak<AppWindow>,
    rt: Handle,
    covers: Arc<Covers>,
    session: Arc<Session>,
    store: Rc<Store>,
    history: Vec<String>,
    trending: Rc<VecModel<HotWord>>,
    discover: Rc<VecModel<HotWord>>,
    trending_busy: bool,
    discover_busy: bool,
    /// 输入框里最新的字。联想词回来时对不上就丢掉。
    typed: String,
    /// 取不取联想词（设置「搜索建议」，打开搜索页时读，同基线
    /// `SSearchController` 建出来时读一次）。
    suggest: bool,
    debounce: slint::Timer,
}

impl State {
    fn board(&self, b: Board) -> &Rc<VecModel<HotWord>> {
        match b {
            Board::Trending => &self.trending,
            Board::Discover => &self.discover,
        }
    }
}

crate::ui_local::ui_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with_borrow_mut(|s| s.as_mut().map(f))
}

/// 接到窗口上，并取首页搜索框的默认词。热搜与搜索发现等第一次打开搜索页
/// 再取。必须在 UI 线程调。
pub fn install(
    app: &AppWindow,
    rt: Handle,
    covers: Arc<Covers>,
    session: Arc<Session>,
    store: Rc<Store>,
) {
    let ui = app.global::<SearchFeed>();
    let history: Vec<String> = store.get(KEY_HISTORY).unwrap_or_default();
    ui.set_history(strings(&history));
    ui.set_record_history(store.settings().bool(KEY_RECORD));
    let trending = Rc::new(VecModel::<HotWord>::default());
    let discover = Rc::new(VecModel::<HotWord>::default());
    ui.set_trending(trending.clone().into());
    ui.set_discover(discover.clone().into());
    ui.on_open(open);
    ui.on_edited(|t| edited(t.as_str()));
    ui.on_submit(|t| submit(t.as_str()).into());
    ui.on_refresh_trending(|| load_board(Board::Trending));
    ui.on_refresh_discover(|| load_board(Board::Discover));
    ui.on_remove_history(|w| remove_history(w.as_str()));
    ui.on_clear_history(clear_history);
    ui.on_set_record(set_record);

    STATE.set(Some(State {
        window: app.as_weak(),
        rt,
        covers,
        session,
        store,
        history,
        trending,
        discover,
        trending_busy: false,
        discover_busy: false,
        typed: String::new(),
        suggest: true,
        debounce: slint::Timer::default(),
    }));
    // 基线首页只在开了「搜索默认词」时取（`HomeController.enableSearchWord`）。
    if store_bool(KEY_DEFAULT_WORD) {
        load_default_word();
    }
}

fn store_bool(key: &str) -> bool {
    with_state(|s| s.store.settings().bool(key)).unwrap_or(false)
}

/// 设置里切了「搜索默认词」（#624，基线 `onChanged`）：开了就取，关了就清。
pub fn search_word_changed() {
    if store_bool(KEY_DEFAULT_WORD) {
        load_default_word();
    } else if let Some(app) = window() {
        app.global::<SearchFeed>()
            .set_default_word(SharedString::new());
    }
}

fn strings(list: &[String]) -> ModelRc<SharedString> {
    ModelRc::new(VecModel::from(
        list.iter().map(SharedString::from).collect::<Vec<_>>(),
    ))
}

fn window() -> Option<AppWindow> {
    with_state(|s| s.window.upgrade()).flatten()
}

fn clock() -> i64 {
    chrono::Local::now().timestamp()
}

fn load_default_word() {
    let Some((rt, session)) = with_state(|s| (s.rt.clone(), s.session.clone())) else {
        return;
    };
    rt.spawn(async move {
        let anon = session.get().await;
        let Some(key) = anon.mixin_key.clone() else {
            return;
        };
        let transport = ReqwestTransport::new(bili_api::http::TransportConfig::default());
        let ctx = session.context(&anon, api::SEARCH_DEFAULT);
        // 取不到就算了，搜索框照旧显示「搜索」——Flutter 对这条也是吞掉失败。
        if let Ok(Some(word)) = search::fetch_default_word(&transport, &ctx, &key, clock()).await {
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(app) = window() {
                    app.global::<SearchFeed>().set_default_word(word.into());
                }
            });
        }
    });
}

/// 打开搜索页：先按设置定哪几块显示（#624），显示的榜单没有数据、也没有请求
/// 在飞时才取。
fn open() {
    let Some(shown) = with_state(|s| {
        let settings = s.store.settings();
        s.suggest = settings.bool(KEY_SUGGEST);
        let trending = settings.bool(KEY_TRENDING);
        let discover = settings.bool(KEY_DISCOVER);
        if let Some(app) = s.window.upgrade() {
            let ui = app.global::<SearchFeed>();
            ui.set_record_history(settings.bool(KEY_RECORD));
            ui.set_show_trending(trending);
            ui.set_show_discover(discover);
            if !s.suggest {
                ui.set_suggestions(ModelRc::new(VecModel::<SuggestRow>::default()));
            }
        }
        [(Board::Trending, trending), (Board::Discover, discover)]
    }) else {
        return;
    };
    for b in shown.into_iter().filter(|(_, on)| *on).map(|(b, _)| b) {
        let need = with_state(|s| {
            let app = s.window.upgrade()?;
            let ui = app.global::<SearchFeed>();
            let (phase, busy) = match b {
                Board::Trending => (ui.get_trending_phase(), s.trending_busy),
                Board::Discover => (ui.get_discover_phase(), s.discover_busy),
            };
            Some(phase != FeedPhase::Ready && !busy)
        })
        .flatten()
        .unwrap_or(false);
        if need {
            load_board(b);
        }
    }
}

fn load_board(board: Board) {
    let Some((rt, session)) = with_state(|s| {
        match board {
            Board::Trending => s.trending_busy = true,
            Board::Discover => s.discover_busy = true,
        }
        if let Some(app) = s.window.upgrade()
            && s.board(board).row_count() == 0
        {
            let ui = app.global::<SearchFeed>();
            match board {
                Board::Trending => ui.set_trending_phase(FeedPhase::Loading),
                Board::Discover => ui.set_discover_phase(FeedPhase::Loading),
            }
        }
        (s.rt.clone(), s.session.clone())
    }) else {
        return;
    };
    rt.spawn(async move {
        let result = fetch_board(&session, board).await;
        let _ = slint::invoke_from_event_loop(move || finish_board(board, result));
    });
}

async fn fetch_board(session: &Session, board: Board) -> Result<Vec<SearchTrendingItem>, String> {
    let anon = session.get().await;
    let transport = ReqwestTransport::new(bili_api::http::TransportConfig::default());
    match board {
        Board::Trending => {
            let ctx = session.context(&anon, api::SEARCH_TRENDING);
            search::fetch_trending(&transport, &ctx, TRENDING_LIMIT, false)
                .await
                .map(|t| t.list)
        }
        Board::Discover => {
            // 搜索发现走 App 主机与 App 签名，不带 Web cookie、凭 access_key
            // 认人（与 Flutter `RustSearch.searchRecommend` 一致）。
            let mut ctx = session.context(&anon, api::SEARCH_RECOMMEND);
            ctx.cookie = None;
            ctx.csrf = None;
            bili_api::video_rcmd::APP_BASE_URL.clone_into(&mut ctx.base_url);
            let (access_key, _) = session.app_identity(&anon, api::SEARCH_RECOMMEND);
            search::fetch_recommend(
                &transport,
                &ctx,
                bili_api::defaults::APP_KEY,
                bili_api::defaults::APP_SEC,
                access_key.as_deref(),
                clock(),
            )
            .await
        }
    }
    .map_err(|e| e.detail().to_owned())
}

fn finish_board(board: Board, result: Result<Vec<SearchTrendingItem>, String>) {
    STATE.with_borrow_mut(|s| {
        let Some(s) = s.as_mut() else { return };
        match board {
            Board::Trending => s.trending_busy = false,
            Board::Discover => s.discover_busy = false,
        }
        let Some(app) = s.window.upgrade() else {
            return;
        };
        let ui = app.global::<SearchFeed>();
        let (phase, error) = match result {
            Ok(items) => {
                let model = s.board(board).clone();
                model.set_vec(items.iter().map(hot_word).collect::<Vec<_>>());
                load_icons(&s.rt, &s.covers, board, &model);
                (FeedPhase::Ready, String::new())
            }
            // 已经有一份时刷新失败：留着旧的，不把整块换成错误。
            Err(_) if s.board(board).row_count() > 0 => (FeedPhase::Ready, String::new()),
            Err(e) => (FeedPhase::Error, e),
        };
        match board {
            Board::Trending => {
                ui.set_trending_phase(phase);
                ui.set_trending_error(error.into());
            }
            Board::Discover => {
                ui.set_discover_phase(phase);
                ui.set_discover_error(error.into());
            }
        }
    });
}

fn hot_word(item: &SearchTrendingItem) -> HotWord {
    HotWord {
        text: item.show_name.clone().into(),
        keyword: item.keyword.clone().into(),
        icon: Image::default(),
        icon_url: item
            .icon
            .as_deref()
            .filter(|i| !i.is_empty())
            .map(|i| image_url::thumbnail(i, image_url::DEFAULT_QUALITY))
            .unwrap_or_default()
            .into(),
        live: item.show_live_icon == Some(true),
    }
}

fn load_icons(rt: &Handle, covers: &Arc<Covers>, board: Board, model: &VecModel<HotWord>) {
    for row in 0..model.row_count() {
        let Some(w) = model.row_data(row) else {
            continue;
        };
        let url = w.icon_url.to_string();
        if url.is_empty() {
            continue;
        }
        let covers = covers.clone();
        rt.spawn(async move {
            if let Some(px) = covers.load(&url).await {
                let _ = slint::invoke_from_event_loop(move || {
                    with_state(|s| {
                        let model = s.board(board);
                        if let Some(mut w) = model.row_data(row)
                            && w.icon_url.as_str() == url
                        {
                            w.icon = Image::from_rgba8(px);
                            model.set_row_data(row, w);
                        }
                    });
                });
            }
        });
    }
}

/// 输入框变了：空了就收起联想词；否则停顿 [`SUGGEST_DEBOUNCE`] 后再取。
fn edited(text: &str) {
    let empty = text.is_empty();
    with_state(|s| {
        text.clone_into(&mut s.typed);
        if empty || !s.suggest {
            s.debounce.stop();
        } else {
            s.debounce.start(
                slint::TimerMode::SingleShot,
                SUGGEST_DEBOUNCE,
                fetch_suggest,
            );
        }
    });
    if empty && let Some(app) = window() {
        app.global::<SearchFeed>()
            .set_suggestions(ModelRc::new(VecModel::<SuggestRow>::default()));
    }
}

fn fetch_suggest() {
    let Some((rt, session, term)) =
        with_state(|s| (s.rt.clone(), s.session.clone(), s.typed.clone()))
    else {
        return;
    };
    if term.is_empty() {
        return;
    }
    rt.spawn(async move {
        let anon = session.get().await;
        let Some(key) = anon.mixin_key.clone() else {
            return;
        };
        let transport = ReqwestTransport::new(bili_api::http::TransportConfig::default());
        let ctx = session.context(&anon, api::SEARCH_SUGGEST);
        let Ok(found) = search::fetch_suggest(&transport, &ctx, &term, &key, clock()).await else {
            return;
        };
        let rows: Vec<(String, Vec<(String, bool)>)> = found
            .tag
            .unwrap_or_default()
            .into_iter()
            .map(|t| {
                let spans = bili_api::search_text::parse_title_spans(&t.text_rich)
                    .into_iter()
                    .map(|s| (s.text, s.is_em))
                    .collect();
                (t.term.unwrap_or_default(), spans)
            })
            .collect();
        let _ = slint::invoke_from_event_loop(move || apply_suggest(&term, rows));
    });
}

fn apply_suggest(term: &str, rows: Vec<(String, Vec<(String, bool)>)>) {
    let current = with_state(|s| s.typed.clone()).unwrap_or_default();
    // 回来晚了（又打了字或清空了），或这次没有联想词：保留上一组，与
    // Flutter 一致（`tag` 为空时不替换），打字途中列表不至于闪空。
    // Flutter 遇到第一条没有 `term` 时整组不显示，这里同样丢掉。
    if current != term || rows.first().is_none_or(|(t, _)| t.is_empty()) {
        return;
    }
    let Some(app) = window() else { return };
    let rows: Vec<SuggestRow> = rows
        .into_iter()
        .map(|(term, spans)| SuggestRow {
            term: term.into(),
            spans: ModelRc::new(VecModel::from(
                spans
                    .into_iter()
                    .map(|(text, em)| Span {
                        text: text.into(),
                        em,
                    })
                    .collect::<Vec<_>>(),
            )),
        })
        .collect();
    app.global::<SearchFeed>()
        .set_suggestions(ModelRc::new(VecModel::from(rows)));
}

/// 提交搜索，返回真正要搜的词；空串表示没有可搜的（或已经直接打开了视频）。输入为空时搜默认词
/// （Flutter `submit` 用 `hintText` 补）。开着「记录搜索」时记进历史。
fn submit(text: &str) -> String {
    let word = if text.is_empty() {
        window()
            .map(|app| app.global::<SearchFeed>().get_default_word().to_string())
            .unwrap_or_default()
    } else {
        text.to_owned()
    };
    if word.is_empty() {
        return word;
    }
    // 输入的是视频链接或 BV / av 号：直接进详情页，不搜、不记历史（#378；
    // Flutter `submit` 里 `routePushFromUrl` 命中时也是直接 return）。
    if let Some(bvid) = bili_protocol::bvid::video_bvid_from_input(&word) {
        crate::nav::open_video(&bvid);
        return String::new();
    }
    let Some(app) = window() else { return word };
    let ui = app.global::<SearchFeed>();
    if ui.get_record_history() {
        with_state(|s| {
            if record_search_history(&mut s.history, &word) {
                s.store.set(KEY_HISTORY, &s.history);
                ui.set_history(strings(&s.history));
            }
        });
    }
    ui.set_result_keyword(word.clone().into());
    word
}

fn remove_history(word: &str) {
    let Some(app) = window() else { return };
    with_state(|s| {
        if remove_search_history(&mut s.history, word) {
            s.store.set(KEY_HISTORY, &s.history);
            app.global::<SearchFeed>().set_history(strings(&s.history));
        }
    });
}

fn clear_history() {
    let Some(app) = window() else { return };
    with_state(|s| {
        s.history.clear();
        s.store.set(KEY_HISTORY, &s.history);
    });
    app.global::<SearchFeed>().set_history(strings(&[]));
}

/// 当前的搜索历史（关于页「导出所有数据」，#627）。
pub fn history() -> Vec<String> {
    with_state(|s| s.history.clone()).unwrap_or_default()
}

/// 整份换掉搜索历史并落盘（关于页的数据包导入与「重置所有数据」，#627）。
pub fn replace_history(next: Vec<String>) {
    let Some(app) = window() else { return };
    with_state(|s| {
        s.history = next;
        s.store.set(KEY_HISTORY, &s.history);
        app.global::<SearchFeed>().set_history(strings(&s.history));
    });
}

fn set_record(on: bool) {
    let Some(app) = window() else { return };
    app.global::<SearchFeed>().set_record_history(on);
    with_state(|s| s.store.set_setting(KEY_RECORD, on));
}
