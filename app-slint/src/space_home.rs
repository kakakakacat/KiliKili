//! UP 主空间的「主页」标签（#461，EPIC #352 模块 6）。
//!
//! 对应基线 `MemberHome`。数据就是空间主页那一份（[`crate::space`] 取的
//! `SpacePage`），摆哪几块、顺序、数量、眼睛、「查看更多」去哪、点卡片去哪都在
//! `bili_domain::space_rules`（`space_home_sections` / `space_archive_open` /
//! `space_home_live_hint`）；这里把每块写成卡片、取封面、把点击分派出去。
//!
//! - **查看更多**：切到本空间的对应标签（投稿页的二级标签记进
//!   `space_video::preselect`，#462）；投币 / 点赞进
//!   [`crate::space_arc`] 的全量页；找不到标签时同基线提示 `view <param>`。
//! - **点卡片**：视频进详情页，收藏夹进收藏夹详情（#424）；番剧、图文、音频、
//!   漫画（网页）与站内跳转还没迁移，先提示。底部「去TA直播间」进直播间（#577）。
//!
//! 与基线不同：竖卡的角标都在左上、时长在右上（基线时长也在右上，角标在
//! 左上；「合作 / 互动」基线也在左上）；图文卡的阅读 / 评论数写成文字，
//! 不带图标；长按存封面没有做。
//!
//! 调试：`KK_NAV=…:space=<mid>,…:space-home-more=n|space-home-open=n-m|space-home-live`。

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use bili_core::{display_format, image_url};
use bili_domain::space::{SpaceArchiveItem, SpacePage, SpaceTab2};
use bili_domain::space_rules::{
    self, SpaceHomeBlock, SpaceHomeMore, SpaceHomeSection as Section, SpaceItemOpen,
};
use slint::{ComponentHandle, Image, Model, ModelRc, VecModel, Weak};
use tokio::runtime::Handle;

use crate::covers::{Covers, Pixels};
use crate::{AppWindow, SpaceHome, SpaceHomeCard, SpaceHomeSection};

/// 当前摆着的那一份。
struct State {
    window: Weak<AppWindow>,
    rt: Handle,
    covers: Arc<Covers>,
    sections: Vec<Section>,
    /// 摆出来时的空间主页（点卡片时按下标取条目）。
    page: Option<SpacePage>,
    cards: Vec<Rc<VecModel<SpaceHomeCard>>>,
    /// 每摆一次加一：图回来时核对还是不是这一次。
    token: u64,
}

crate::ui_local::ui_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with_borrow_mut(|s| s.as_mut().map(f))
}

fn toast(text: &str) {
    if let Some(app) = with_state(|s| s.window.upgrade()).flatten() {
        crate::toast::show(&app, text, false);
    }
}

fn not_migrated(what: &str) {
    toast(&format!("「{what}」还没迁移到这个版本"));
}

/// 接到窗口上。必须在 UI 线程调。
pub fn install(app: &AppWindow, rt: Handle, covers: Arc<Covers>) {
    let ui = app.global::<SpaceHome>();
    ui.on_more(more);
    ui.on_open(open);
    ui.on_live(live);
    STATE.set(Some(State {
        window: app.as_weak(),
        rt,
        covers,
        sections: Vec::new(),
        page: None,
        cards: Vec::new(),
        token: 0,
    }));
}

/// 摆一个人的主页（[`crate::space`] 每次摆资料时调）。`tabs` 是过滤后的
/// 一级标签，`page` 为 `None` 表示还没有资料；`owner` 为看自己的空间（才画眼睛）。
pub fn show(page: Option<&SpacePage>, tabs: &[SpaceTab2], owner: bool) {
    with_state(|s| {
        s.token = s.token.wrapping_add(1);
        s.sections = page
            .map(|p| space_rules::space_home_sections(p, tabs, owner))
            .unwrap_or_default();
        s.page = page.cloned();
        let Some(app) = s.window.upgrade() else {
            return;
        };
        let ui = app.global::<SpaceHome>();
        ui.set_live_hint(page.is_some_and(|p| space_rules::space_home_live_hint(p.live.as_ref())));
        let Some(page) = page else {
            s.cards.clear();
            ui.set_sections(ModelRc::default());
            return;
        };
        s.cards = s
            .sections
            .iter()
            .map(|sec| Rc::new(VecModel::from(cards(page, sec.block))))
            .collect();
        let views: Vec<SpaceHomeSection> = s
            .sections
            .iter()
            .zip(&s.cards)
            .map(|(sec, model)| section_view(sec, ModelRc::from(model.clone())))
            .collect();
        ui.set_sections(ModelRc::new(VecModel::from(views)));
        load_covers(s);
    });
}

// ------------------------------------------------------------------ 摆放

/// 标题（基线 `_buildXxx` 里写死的字）。
fn title(block: SpaceHomeBlock) -> &'static str {
    match block {
        SpaceHomeBlock::Archive => "视频",
        SpaceHomeBlock::Favourite => "收藏",
        SpaceHomeBlock::CoinArchive => "最近投币的视频",
        SpaceHomeBlock::LikeArchive => "最近点赞的视频",
        SpaceHomeBlock::Article => "图文",
        SpaceHomeBlock::Audio => "音频",
        SpaceHomeBlock::Comic => "漫画",
        SpaceHomeBlock::Season => "追番",
    }
}

fn section_view(sec: &Section, cards: ModelRc<SpaceHomeCard>) -> SpaceHomeSection {
    let (layout, ratio) = match sec.block {
        SpaceHomeBlock::Archive | SpaceHomeBlock::CoinArchive | SpaceHomeBlock::LikeArchive => {
            (0, 0.0)
        }
        SpaceHomeBlock::Season => (2, 0.0),
        // 横排卡的封面比例：收藏 160×100、图文 16:10、音频 1:1、漫画 3:4。
        SpaceHomeBlock::Favourite | SpaceHomeBlock::Article => (1, 1.6),
        SpaceHomeBlock::Audio => (1, 1.0),
        SpaceHomeBlock::Comic => (1, 0.75),
    };
    SpaceHomeSection {
        title: title(sec.block).into(),
        count: sec.count.to_string().into(),
        eye: match sec.visible {
            None => 0,
            Some(true) => 1,
            Some(false) => 2,
        },
        layout,
        two_rows: sec.block == SpaceHomeBlock::Archive,
        ratio,
        cards,
    }
}

fn thumb(url: Option<&str>) -> String {
    url.filter(|u| !u.is_empty())
        .map(|u| image_url::thumbnail(u, image_url::DEFAULT_QUALITY))
        .unwrap_or_default()
}

fn clock() -> (i64, i64) {
    let now = chrono::Local::now();
    (now.timestamp(), i64::from(now.offset().local_minus_utc()))
}

/// 视频竖卡（基线 `VideoCardVMemberHome`）：时长、角标（服务端角标优先，
/// 否则「合作」「互动」）。
fn video_card(v: &SpaceArchiveItem) -> SpaceHomeCard {
    let (badge, badge_error) = if let Some(first) = v.badges.first() {
        (v.badges.join("|"), first == "充电专属")
    } else if v.is_cooperation == Some(true) {
        ("合作".to_owned(), false)
    } else if v.is_steins == Some(true) {
        ("互动".to_owned(), false)
    } else {
        (String::new(), false)
    };
    SpaceHomeCard {
        title: v.title.clone().unwrap_or_default().into(),
        duration: if v.duration > 0 {
            display_format::duration(v.duration).into()
        } else {
            "".into()
        },
        badge: badge.into(),
        badge_error,
        cover_url: thumb(v.cover.as_deref()).into(),
        ..SpaceHomeCard::default()
    }
}

fn video_items(page: &SpacePage, block: SpaceHomeBlock) -> &[SpaceArchiveItem] {
    let b = match block {
        SpaceHomeBlock::Archive => &page.archive,
        SpaceHomeBlock::CoinArchive => &page.coin_archive,
        SpaceHomeBlock::LikeArchive => &page.like_archive,
        SpaceHomeBlock::Comic => &page.comic,
        SpaceHomeBlock::Season => &page.season,
        _ => return &[],
    };
    b.as_ref().map(|b| b.items.as_slice()).unwrap_or_default()
}

/// 一块里的卡片。
fn cards(page: &SpacePage, block: SpaceHomeBlock) -> Vec<SpaceHomeCard> {
    match block {
        SpaceHomeBlock::Archive | SpaceHomeBlock::CoinArchive | SpaceHomeBlock::LikeArchive => {
            video_items(page, block).iter().map(video_card).collect()
        }
        // 番剧竖封面（基线 `PgcCardVMemberPgc`）：只有封面与标题。
        SpaceHomeBlock::Season => video_items(page, block)
            .iter()
            .map(|v| SpaceHomeCard {
                title: v.title.clone().unwrap_or_default().into(),
                cover_url: thumb(v.cover.as_deref()).into(),
                ..SpaceHomeCard::default()
            })
            .collect(),
        // 漫画（基线 `MemberComicItem`）：题材、更新状态。
        SpaceHomeBlock::Comic => video_items(page, block)
            .iter()
            .map(|v| SpaceHomeCard {
                title: v.title.clone().unwrap_or_default().into(),
                line1: v.styles.clone().unwrap_or_default().into(),
                line2: v.label.clone().unwrap_or_default().into(),
                cover_url: thumb(v.cover.as_deref()).into(),
                ..SpaceHomeCard::default()
            })
            .collect(),
        // 收藏夹（基线 `MemberFavItem`）：「n个内容 · 私密 / 公开」压在底部。
        SpaceHomeBlock::Favourite => page
            .favourite
            .iter()
            .flat_map(|b| &b.items)
            .map(|f| SpaceHomeCard {
                title: f.title.clone().unwrap_or_default().into(),
                line2: format!(
                    "{}个内容 · {}",
                    f.count.unwrap_or(0),
                    if f.is_public == Some(1) {
                        "私密"
                    } else {
                        "公开"
                    }
                )
                .into(),
                cover_url: thumb(f.cover.as_deref()).into(),
                ..SpaceHomeCard::default()
            })
            .collect(),
        // 图文（基线 `MemberArticleItem`）：发布时间，阅读与评论数。
        SpaceHomeBlock::Article => page
            .article
            .iter()
            .flat_map(|b| &b.items)
            .map(|a| SpaceHomeCard {
                title: a.title.clone().unwrap_or_default().into(),
                line1: a.publish_time_text.clone().unwrap_or_default().into(),
                line2: format!(
                    "{}阅读  {}评论",
                    display_format::count(a.view.unwrap_or(0)),
                    display_format::count(a.reply.unwrap_or(0))
                )
                .into(),
                cover_url: thumb(a.cover.as_deref()).into(),
                ..SpaceHomeCard::default()
            })
            .collect(),
        // 音频（基线 `MemberAudioItem`）：发布日期；主页这块不给播放与评论数。
        SpaceHomeBlock::Audio => {
            let (now, offset) = clock();
            page.audio
                .iter()
                .flat_map(|b| &b.items)
                .map(|a| SpaceHomeCard {
                    title: a.title.clone().unwrap_or_default().into(),
                    line1: a
                        .ctime
                        .map(|t| display_format::relative_date(t, now, offset))
                        .unwrap_or_default()
                        .into(),
                    cover_url: thumb(a.cover.as_deref()).into(),
                    ..SpaceHomeCard::default()
                })
                .collect()
        }
    }
}

// ------------------------------------------------------------------ 封面

fn load_covers(s: &State) {
    for (si, model) in s.cards.iter().enumerate() {
        for row in 0..model.row_count() {
            let Some(url) = model
                .row_data(row)
                .map(|c| c.cover_url.to_string())
                .filter(|u| !u.is_empty())
            else {
                continue;
            };
            // 缓存命中时直接贴：调用方正借着 STATE。
            if let Some(px) = s.covers.cached(&url) {
                put(s, si, row, &url, px);
                continue;
            }
            let token = s.token;
            let covers = s.covers.clone();
            s.rt.spawn(async move {
                if let Some(px) = covers.load(&url).await {
                    let _ = slint::invoke_from_event_loop(move || {
                        with_state(|s| {
                            if s.token == token {
                                put(s, si, row, &url, px);
                            }
                        });
                    });
                }
            });
        }
    }
}

fn put(s: &State, section: usize, row: usize, url: &str, px: Pixels) {
    let Some(model) = s.cards.get(section) else {
        return;
    };
    if let Some(mut card) = model.row_data(row)
        && card.cover_url.as_str() == url
    {
        card.cover = Image::from_rgba8(px);
        model.set_row_data(row, card);
    }
}

// ------------------------------------------------------------------ 点击

/// 第 `i` 块的「查看更多」（基线 `_header` 的 `onTap`）。
fn more(i: i32) {
    let Some(sec) = usize::try_from(i)
        .ok()
        .and_then(|i| with_state(|s| s.sections.get(i).copied()).flatten())
    else {
        return;
    };
    match sec.more {
        SpaceHomeMore::Tab { index, sub_index } => {
            // 投稿页的二级标签（基线 `contributeInitialIndex`），切过去时用掉（#462）。
            if let Some(sub) = sub_index {
                crate::space_video::preselect(sub);
            }
            crate::space::select_tab(i32::try_from(index).unwrap_or(0));
        }
        SpaceHomeMore::CoinArchive | SpaceHomeMore::LikeArchive => {
            if let Some(snap) = crate::space::snapshot() {
                crate::space_arc::open(
                    snap.mid,
                    sec.more == SpaceHomeMore::CoinArchive,
                    snap.owner,
                    snap.name,
                );
            }
        }
        SpaceHomeMore::Unsupported => toast(&format!("view {}", sec.block.params().0)),
    }
}

/// 视频卡去哪（`space_rules::space_archive_open`）。
fn open_archive(v: &SpaceArchiveItem) {
    match space_rules::space_archive_open(v) {
        SpaceItemOpen::Video => {
            let bvid = v.bvid.clone().or_else(|| {
                v.param
                    .as_deref()
                    .and_then(|p| p.parse().ok())
                    .and_then(bili_protocol::bvid::av_to_bv)
            });
            if let Some(b) = bvid {
                crate::nav::open_video(&b);
            }
        }
        // 基线 `viewPgc(epId: param)` / `viewPgcFromUri(uri)`（#904）。
        SpaceItemOpen::PgcEp => {
            if let Some(ep) = v.param.as_deref().and_then(|p| p.parse().ok()) {
                crate::nav::open_pgc(None, Some(ep), None);
            }
        }
        SpaceItemOpen::PgcUri => {
            crate::nav::open_pgc_uri(v.uri.as_deref().unwrap_or_default(), None);
        }
        SpaceItemOpen::Uri => not_migrated("站内跳转"),
        SpaceItemOpen::None => {}
    }
}

/// 第 `si` 块的第 `row` 张卡。
fn open(si: i32, row: i32) {
    let (Ok(si), Ok(row)) = (usize::try_from(si), usize::try_from(row)) else {
        return;
    };
    let Some((block, page)) = with_state(|s| {
        let sec = s.sections.get(si)?;
        Some((sec.block, s.page.clone()?))
    })
    .flatten() else {
        return;
    };
    match block {
        SpaceHomeBlock::Archive | SpaceHomeBlock::CoinArchive | SpaceHomeBlock::LikeArchive => {
            if let Some(v) = video_items(&page, block).get(row) {
                open_archive(v);
            }
        }
        SpaceHomeBlock::Favourite => {
            if let Some(id) = page
                .favourite
                .as_ref()
                .and_then(|b| b.items.get(row))
                .and_then(|f| f.media_id)
            {
                crate::fav_detail::open(id);
            }
        }
        SpaceHomeBlock::Article => not_migrated("图文"),
        SpaceHomeBlock::Audio => not_migrated("音频播放"),
        SpaceHomeBlock::Comic => not_migrated("网页"),
        // 基线 `PgcCardVMemberPgc`：`viewPgc(seasonId: item.param)`（#904）。
        SpaceHomeBlock::Season => {
            let season = video_items(&page, block)
                .get(row)
                .and_then(|v| v.param.as_deref())
                .and_then(|p| p.parse().ok());
            if season.is_some() {
                crate::nav::open_pgc(season, None, None);
            }
        }
    }
}

// ------------------------------------------------------------------ 调试

/// 「去TA直播间」（基线 `PageUtils.toLiveRoom(live?.roomId)`）：房间号缺失
/// 不响应。
fn live() {
    let room = with_state(|s| s.page.as_ref()?.live.as_ref()?.room_id).flatten();
    if let Some(room) = room {
        crate::live_room::open_live_room(room);
    }
}

/// `KK_NAV` 的 `space-home…`（`rest` 是去掉 `space-home` 之后的部分）：
/// `-more=n` 点第 n 块的「查看更多」，`-open=n-m` 点第 n 块第 m 张卡，
/// `-live` 点「去TA直播间」。认出来返回 true。
pub fn debug_run(rest: &str) -> bool {
    if let Some(n) = rest.strip_prefix("-more=").and_then(|n| n.parse().ok()) {
        more(n);
    } else if let Some((a, b)) = rest.strip_prefix("-open=").and_then(|v| v.split_once('-')) {
        if let (Ok(a), Ok(b)) = (a.parse(), b.parse()) {
            open(a, b);
        }
    } else if rest == "-live" {
        live();
    } else {
        return false;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn video_card_badges_follow_the_baseline() {
        let v = SpaceArchiveItem {
            badges: vec!["充电专属".to_owned(), "新".to_owned()],
            duration: 75,
            ..SpaceArchiveItem::default()
        };
        let c = video_card(&v);
        assert_eq!(c.badge.as_str(), "充电专属|新");
        assert!(c.badge_error);
        assert_eq!(c.duration.as_str(), "01:15");
        let v = SpaceArchiveItem {
            is_steins: Some(true),
            duration: -1,
            ..SpaceArchiveItem::default()
        };
        let c = video_card(&v);
        assert_eq!(c.badge.as_str(), "互动");
        assert_eq!(c.duration.as_str(), "");
    }

    #[test]
    fn favourite_card_meta() {
        let page = SpacePage {
            favourite: Some(bili_domain::space::SpaceFavBlock {
                count: Some(1),
                items: vec![bili_domain::space::SpaceFavItem {
                    title: Some("默认".to_owned()),
                    count: Some(12),
                    is_public: Some(1),
                    ..Default::default()
                }],
            }),
            ..SpacePage::default()
        };
        let c = cards(&page, SpaceHomeBlock::Favourite);
        assert_eq!(c[0].line2.as_str(), "12个内容 · 私密");
    }
}
