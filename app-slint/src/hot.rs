//! 首页「热门」标签：取数、分页、把结果搬上 UI 线程（#335）。
//!
//! 接口、解析、过滤都是现成的 `bili_api::video_feed::fetch_hot`（S3 / #53，
//! Flutter 走的也是它）。这里只有宿主的活：何时发请求、结果怎么变成卡片。
//!
//! 线程模型：请求与封面解码在 tokio 运行时上跑；状态（分页、列表模型）只在
//! UI 线程上动，放在 thread_local 里。跨线程只传 `Send` 的数据（条目、像素），
//! 由 `slint::invoke_from_event_loop` 投递回来。

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use bili_api::transport_reqwest::ReqwestTransport;
use bili_api::video_feed;
use bili_core::{display_format, image_url};
use bili_domain::video_feed::{FeedFilter, FeedFilterSettings, FeedVideoItem};
use slint::{ComponentHandle, Image, Model, SharedString, VecModel, Weak};
use tokio::runtime::Handle;

use crate::covers::Covers;
use crate::pager::{Outcome, Pager, Ticket};
use crate::{AppWindow, FeedPhase, FooterPhase, HotFeed, VideoCard};

/// 每页条数。与 Flutter 的 `HotController`（`ps: 20`）一致。
const PAGE_SIZE: i64 = 20;

struct State {
    pager: Pager,
    model: Rc<VecModel<VideoCard>>,
    window: Weak<AppWindow>,
    rt: Handle,
    covers: Arc<Covers>,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

/// 把热门标签接到窗口上，并发出首屏请求。必须在 UI 线程调。
pub fn install(app: &AppWindow, rt: Handle, covers: Arc<Covers>) {
    let model = Rc::new(VecModel::<VideoCard>::default());
    let feed = app.global::<HotFeed>();
    feed.set_items(model.clone().into());
    feed.on_refresh(|| {
        with_state(|s| s.pager.refresh())
            .into_iter()
            .for_each(start)
    });
    feed.on_load_more(|| {
        with_state(|s| s.pager.more())
            .flatten()
            .into_iter()
            .for_each(start)
    });
    feed.on_retry(|| {
        with_state(|s| s.pager.retry())
            .flatten()
            .into_iter()
            .for_each(start)
    });

    STATE.with_borrow_mut(|s| {
        *s = Some(State {
            pager: Pager::default(),
            model,
            window: app.as_weak(),
            rt,
            covers,
        });
    });
    if let Some(t) = with_state(|s| s.pager.refresh()) {
        start(t);
    }
}

fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with_borrow_mut(|s| s.as_mut().map(f))
}

fn feed_of(window: &Weak<AppWindow>, f: impl FnOnce(HotFeed<'_>)) {
    if let Some(app) = window.upgrade() {
        f(app.global::<HotFeed>());
    }
}

/// 发出一个请求，并先把界面切到「加载中」。
fn start(ticket: Ticket) {
    let Some((rt, window)) = with_state(|s| (s.rt.clone(), s.window.clone())) else {
        return;
    };
    feed_of(&window, |feed| {
        if ticket.first {
            // 已经有数据时刷新不清空列表：保持原样直到新数据回来，与下拉
            // 刷新的观感一致；只有从没成功过（或上次失败）才显示骨架。
            if feed.get_phase() != FeedPhase::Ready {
                feed.set_phase(FeedPhase::Loading);
            }
            feed.set_footer(FooterPhase::Idle);
        } else {
            feed.set_footer(FooterPhase::Loading);
        }
    });

    rt.spawn(async move {
        let result = fetch(ticket.page).await;
        let _ = slint::invoke_from_event_loop(move || finish(ticket, result));
    });
}

async fn fetch(page: i64) -> Result<Vec<FeedVideoItem>, String> {
    // 过滤设置用默认值（全部关闭）：设置的存储还没迁到 Rust（模块 0 的后续
    // 一刀），Flutter 那边的默认值也是全关。
    let filter =
        FeedFilter::compile(&FeedFilterSettings::default()).map_err(|e| e.detail().to_owned())?;
    let transport = ReqwestTransport::new(bili_api::http::TransportConfig::default());
    let ctx = bili_api::defaults::anonymous_context();
    video_feed::fetch_hot(&transport, &ctx, &filter, page, PAGE_SIZE)
        .await
        .map_err(|e| e.detail().to_owned())
}

fn finish(ticket: Ticket, result: Result<Vec<FeedVideoItem>, String>) {
    STATE.with_borrow_mut(|s| {
        let Some(s) = s.as_mut() else { return };
        let outcome = s
            .pager
            .finish(ticket, result.as_ref().map(Vec::len).map_err(|_| ()));
        let end = s.pager.is_end();
        let Some(app) = s.window.upgrade() else {
            return;
        };
        let feed = app.global::<HotFeed>();
        match (outcome, result) {
            (Outcome::Stale, _) => {}
            (Outcome::Replace, Ok(items)) => {
                let cards: Vec<VideoCard> = items.iter().map(to_card).collect();
                s.model.set_vec(cards);
                feed.set_phase(FeedPhase::Ready);
                feed.set_footer(if end {
                    FooterPhase::End
                } else {
                    FooterPhase::Idle
                });
                load_covers(s, 0);
            }
            (Outcome::Append, Ok(items)) => {
                let from = s.model.row_count();
                for item in &items {
                    s.model.push(to_card(item));
                }
                feed.set_footer(if end {
                    FooterPhase::End
                } else {
                    FooterPhase::Idle
                });
                load_covers(s, from);
            }
            (Outcome::FirstFailed, Err(e)) => {
                // 已经有旧数据时（刷新失败）不把整页换成错误态，留着旧列表，
                // 错误放到页脚——与 Flutter 下拉刷新失败只弹提示的观感一致。
                if s.model.row_count() > 0 {
                    feed.set_footer(FooterPhase::Error);
                    feed.set_footer_error(e.into());
                } else {
                    feed.set_phase(FeedPhase::Error);
                    feed.set_error(e.into());
                }
            }
            (Outcome::MoreFailed, Err(e)) => {
                feed.set_footer(FooterPhase::Error);
                feed.set_footer_error(e.into());
            }
            // Pager 的结论来自同一个 result，Ok/Err 不会对不上。
            _ => {}
        }
    });
}

/// 条目 → 卡片。显示什么由这里决定（宿主的事），每个字段怎么写成字由
/// `bili_core::display_format` 决定。
fn to_card(item: &FeedVideoItem) -> VideoCard {
    let now = chrono::Local::now();
    let offset = i64::from(now.offset().local_minus_utc());
    let cover_url = item
        .cover
        .as_deref()
        .filter(|c| !c.is_empty())
        .map(|c| image_url::thumbnail(c, image_url::DEFAULT_QUALITY))
        .unwrap_or_default();
    VideoCard {
        title: item.title.clone().unwrap_or_default().into(),
        up_name: item.owner.name.clone().unwrap_or_default().into(),
        // 不公开的计数（服务端给字符串）不显示，与 Flutter 的 CoverTopInfoBar
        // 跳过 null 一致。
        view: item
            .stat
            .view
            .map(display_format::count)
            .unwrap_or_default()
            .into(),
        danmaku: item
            .stat
            .danmaku
            .map(display_format::count)
            .unwrap_or_default()
            .into(),
        // 时长未知或为 0 时不显示（VideoCardH：`duration > 0`）。
        duration: item
            .duration
            .filter(|d| *d > 0)
            .map(display_format::duration)
            .unwrap_or_default()
            .into(),
        date: item
            .pubdate
            .map(|t| display_format::relative_date(t, now.timestamp(), offset))
            .unwrap_or_default()
            .into(),
        cover: Image::default(),
        cover_url: cover_url.into(),
    }
}

/// 给 `from` 之后的卡片取封面。缓存命中的当场贴上，其余异步取回再贴。
fn load_covers(s: &State, from: usize) {
    for row in from..s.model.row_count() {
        let Some(card) = s.model.row_data(row) else {
            continue;
        };
        let url = card.cover_url.to_string();
        if url.is_empty() {
            continue;
        }
        if let Some(px) = s.covers.cached(&url) {
            set_cover(&s.model, row, &url, &px);
            continue;
        }
        let covers = s.covers.clone();
        s.rt.spawn(async move {
            if let Some(px) = covers.load(&url).await {
                let _ = slint::invoke_from_event_loop(move || {
                    STATE.with_borrow(|s| {
                        if let Some(s) = s.as_ref() {
                            set_cover(&s.model, row, &url, &px);
                        }
                    });
                });
            }
        });
    }
}

/// 只有那一行的封面地址仍是这张图时才贴：刷新后同一行可能已经换了视频。
fn set_cover(model: &VecModel<VideoCard>, row: usize, url: &str, px: &crate::covers::Pixels) {
    if let Some(mut card) = model.row_data(row)
        && card.cover_url.as_str() == url
    {
        card.cover = Image::from_rgba8(px.clone());
        model.set_row_data(row, card);
    }
}

/// 给 `CardText.indent` 用：返回能顶开 `width`（逻辑像素）的全角空格。
///
/// 全角空格的宽度等于字号（14 px），个数取 `round(width / 14)`：向上取整时
/// 胶囊后面会空出将近一个字，比 Flutter 版松得多。
pub fn indent(width: f32) -> SharedString {
    const EM: f32 = 14.0;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // 胶囊宽度为正且很小
    let n = (width / EM).round().max(0.0) as usize;
    "\u{3000}".repeat(n).into()
}
