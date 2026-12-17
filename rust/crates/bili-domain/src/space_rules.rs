//! UP 主空间页的判定（#457，EPIC #352 模块 6 的第一步）。
//!
//! 取数在 [`crate::space`] 与 `bili_api::space`；这里放的是基线夹在
//! `v0.1.0:lib/pages/member*/controller.dart` 里、协议没规定但两端必须一致的
//! 决定：关系状态怎么拼、哪些标签留下、初始落在哪个标签、投稿列表怎么
//! 翻页与到底、「播放全部」带哪些参数、收藏两组的到底判定、图文筛选的
//! 兜底与选中态、网页投稿的总页数。
//!
//! 只给值与枚举，**不给文案、颜色与布局**。例外是兜底标签与「全部合集 /
//! 列表」那一项的标题：它们在协议里本来就是服务端下发的 `title`，兜底时
//! 由客户端补上，与服务端那份必须长得一样，所以跟数据走。

use crate::space::{
    CoinLikeArcItem, SpaceArchiveItem, SpaceLive, SpacePage, SpaceSearchArchiveItem, SpaceTab2,
    SpaceTab2Item, SpaceTabFilter,
};

// ------------------------------------------------------------ 关系状态

/// 已拉黑对方。服务端用 `relation == -1` 表示，界面统一折成 128，与
/// 关注接口的 `attribute` 取值对齐（`relation_mod` 拉黑后回的也是 128）。
pub const RELATION_BLOCKED: i64 = 128;
/// 被对方拉黑（`relation == -999` 且 `guest_relation == -1`）。
pub const RELATION_BLOCKED_BY_THEM: i64 = -1;
/// 特别关注。
pub const RELATION_SPECIAL: i64 = -10;
/// 互相关注。
pub const RELATION_MUTUAL: i64 = 4;
/// 已关注（单向）。
pub const RELATION_FOLLOWING: i64 = 2;

/// 把空间主页的三处关系字段拼成界面用的一个值。
///
/// 返回 `None` 表示**沿用当前值**：基线在 `relation == -999` 而
/// `guest_relation != -1` 时什么都不写，刷新时保留上一次的状态。
#[must_use]
pub fn space_relation_status(page: &SpacePage) -> Option<i64> {
    match page.relation {
        Some(-1) => Some(RELATION_BLOCKED),
        Some(-999) => (page.guest_relation == Some(-1)).then_some(RELATION_BLOCKED_BY_THEM),
        relation => {
            let card = page.card.as_ref().and_then(|c| c.relation.as_ref());
            if card.and_then(|r| r.is_follow) == Some(1) {
                if page.rel_special == Some(1) {
                    Some(RELATION_SPECIAL)
                } else {
                    Some(card.and_then(|r| r.status).unwrap_or(RELATION_FOLLOWING))
                }
            } else {
                Some(relation.unwrap_or(0))
            }
        }
    }
}

/// 把 `x/relation` 的回包折成同一个关系值（视频详情页的关注按钮，#700；
/// 基线 `UgcIntroController.queryFollowStatus`：特别关注折成 -10，其余取
/// `attribute`，缺省按未关注）。
#[must_use]
pub fn relation_status(relation: &crate::user_list::Relation) -> i64 {
    if relation.special == Some(1) {
        RELATION_SPECIAL
    } else {
        relation.attribute.unwrap_or(0)
    }
}

/// 关注按钮显示「已关注」一侧：除了未关注（0）、已拉黑、被拉黑都算。
#[must_use]
pub fn space_relation_is_follow(status: i64) -> bool {
    !matches!(status, 0 | RELATION_BLOCKED | RELATION_BLOCKED_BY_THEM)
}

/// 是否已拉黑对方。
#[must_use]
pub fn space_relation_is_blocked(status: i64) -> bool {
    status == RELATION_BLOCKED
}

/// 拉黑 / 解除拉黑时发给 `relation/modify` 的 `act`：已拉黑发 6（解除），
/// 否则发 5（拉黑）。
#[must_use]
pub fn space_relation_block_act(status: i64) -> i64 {
    if space_relation_is_blocked(status) {
        6
    } else {
        5
    }
}

/// 拉黑 / 解除拉黑成功后的状态。
#[must_use]
pub fn space_relation_after_block(status: i64) -> i64 {
    if space_relation_is_blocked(status) {
        0
    } else {
        RELATION_BLOCKED
    }
}

/// 移除粉丝成功后的状态：互相关注退回单向关注，其它不变。
#[must_use]
pub fn space_relation_after_remove_fan(status: i64) -> i64 {
    if status == RELATION_MUTUAL {
        RELATION_FOLLOWING
    } else {
        status
    }
}

// ------------------------------------------------------------ 右上角菜单

/// 空间页右上角菜单的一项（#460）。顺序即显示顺序；文案、图标、分隔线
/// 由宿主定（「举报」前面有一条分隔线）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpaceMenuItem {
    /// 加入 / 移除黑名单（看别人时）。
    Block,
    /// 移除粉丝（已登录、对方关注了我）。
    RemoveFan,
    /// 分享（别人：「分享UP主」，自己：「分享我的主页」）。
    Share,
    /// 添加至桌面（移动端）。
    Shortcut,
    /// 网页投稿（投稿标签已经建起来过）。
    WebArchive,
    /// 大会员经验（自己、大会员）。
    VipExp,
    /// 登录设备（自己）。
    LoginDevices,
    /// 登录记录（自己）。
    LoginLog,
    /// 硬币记录（自己）。
    CoinLog,
    /// 经验记录（自己）。
    ExpLog,
    /// 空间设置（自己）。
    SpaceSetting,
    /// 关注时间（已登录、看别人、已关注）。
    FollowTime,
    /// 举报（已登录、看别人）。
    Report,
    /// 粉丝勋章（自己，#1006）。排在「经验记录」与「空间设置」之间（上游
    /// `MemberPage` 同）；枚举里放在最后，是因为宿主按枚举序号取图标，插在
    /// 中间会让后面各项的图标全错一位。
    FansMedal,
}

/// 决定菜单有哪几项要用到的状态。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools)] // 一个开关一项，照基线的条件逐个列
pub struct SpaceMenuInput {
    /// 看的是主账号自己（未登录恒为否）。
    pub owner: bool,
    /// 主账号已登录。
    pub logged_in: bool,
    /// 界面用的关系状态（[`space_relation_status`]）。
    pub relation: i64,
    /// 对方关注了我（名片 `relation.is_followed == 1`，移除粉丝后清掉）。
    pub followed_me: bool,
    /// 大会员（名片 `vip_status > 0`）。
    pub vip: bool,
    /// 平台能「添加至桌面」。
    pub shortcut: bool,
    /// 投稿标签已经建起来过（基线 `Get.isRegistered<MemberContributeCtr>`）。
    pub web_archive: bool,
}

/// 右上角菜单有哪几项（基线 `MemberPage._actions` 的 `PopupMenuButton`）。
#[must_use]
pub fn space_menu_items(input: SpaceMenuInput) -> Vec<SpaceMenuItem> {
    use SpaceMenuItem as M;
    let mut items = Vec::new();
    if !input.owner {
        items.push(M::Block);
        if input.logged_in && input.followed_me {
            items.push(M::RemoveFan);
        }
    }
    items.push(M::Share);
    if input.shortcut {
        items.push(M::Shortcut);
    }
    if input.web_archive {
        items.push(M::WebArchive);
    }
    if !input.logged_in {
        return items;
    }
    if input.owner {
        if input.vip {
            items.push(M::VipExp);
        }
        items.extend([
            M::LoginDevices,
            M::LoginLog,
            M::CoinLog,
            M::ExpLog,
            M::FansMedal,
            M::SpaceSetting,
        ]);
    } else {
        if space_relation_is_follow(input.relation) {
            items.push(M::FollowTime);
        }
        items.push(M::Report);
    }
    items
}

// ------------------------------------------------------------ 标签

/// 客户端认识的一级标签。
///
/// `def` 是设置页「默认」那一项的名字，服务端不会下发；基线的
/// `MemberTabType.contains` 拿整张枚举表去比，于是它也在表里，照搬，
/// 免得两端在这个死角上不一致。
const KNOWN_TABS: [&str; 8] = [
    "def",
    "home",
    "dynamic",
    "contribute",
    "favorite",
    "bangumi",
    "cheese",
    "shop",
];

/// 这个一级标签客户端认不认识。「小店」受设置开关控制，默认关。
#[must_use]
pub fn space_tab_known(param: &str, show_shop: bool) -> bool {
    if param == "shop" && !show_shop {
        return false;
    }
    KNOWN_TABS.contains(&param)
}

/// 设置「用户页默认展示TAB」存的下标（基线 `MemberTabType` 的 `index`）对应
/// 的标签参数，交给 [`space_tab_layout`] 的 `preferred_tab`。两张表同序。
#[must_use]
pub fn member_tab_param(index: i64) -> Option<&'static str> {
    usize::try_from(index)
        .ok()
        .and_then(|i| KNOWN_TABS.get(i))
        .copied()
}

/// 过滤后的标签与初始下标。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SpaceTabLayout {
    pub tabs: Vec<SpaceTab2>,
    /// 初始落在哪个标签。`tabs` 为空时是 0，界面不会用到。
    pub initial_index: usize,
}

/// 决定空间页留下哪些一级标签、初始落在哪个。
///
/// - 只留认识的（[`space_tab_known`]）；
/// - 主页没内容（`has_item == false`）时去掉打头的 `home`；
/// - 初始标签先看用户偏好（`None` 或 `def` 表示没偏好），找不到再看服务端
///   `default_tab`——它的 `video` 与 `tab2` 里的 `contribute` 是同一个
///   标签——还找不到就取 0。
#[must_use]
pub fn space_tab_layout(
    tab2: Vec<SpaceTab2>,
    has_item: bool,
    default_tab: Option<&str>,
    preferred_tab: Option<&str>,
    show_shop: bool,
) -> SpaceTabLayout {
    let mut tabs: Vec<SpaceTab2> = tab2
        .into_iter()
        .filter(|t| {
            t.param
                .as_deref()
                .is_some_and(|p| space_tab_known(p, show_shop))
        })
        .collect();
    if !has_item && tabs.first().and_then(|t| t.param.as_deref()) == Some("home") {
        tabs.remove(0);
    }
    let find = |param: &str| tabs.iter().position(|t| t.param.as_deref() == Some(param));
    let preferred = preferred_tab.filter(|p| *p != "def").and_then(find);
    let initial_index = preferred
        .or_else(|| {
            let default_tab = match default_tab {
                Some("video") => Some("contribute"),
                other => other,
            };
            default_tab.and_then(find)
        })
        .unwrap_or(0);
    SpaceTabLayout {
        tabs,
        initial_index,
    }
}

/// 取不到空间信息时的兜底标签：动态 / 投稿（只有视频）/ 收藏 / 追番。
#[must_use]
pub fn space_fallback_tab2() -> Vec<SpaceTab2> {
    let tab = |title: &str, param: &str, items: Vec<SpaceTab2Item>| SpaceTab2 {
        title: Some(title.to_owned()),
        param: Some(param.to_owned()),
        items,
    };
    vec![
        tab("动态", "dynamic", Vec::new()),
        tab(
            "投稿",
            "contribute",
            vec![SpaceTab2Item {
                title: Some("视频".to_owned()),
                param: Some("video".to_owned()),
                ..SpaceTab2Item::default()
            }],
        ),
        tab("收藏", "favorite", Vec::new()),
        tab("追番", "bangumi", Vec::new()),
    ]
}

/// 投稿页的二级标签。
///
/// 多于一个时才有标签栏；此时若有合集或列表，末尾多一个「全部合集 /
/// 列表」（`ugcSeason`）。只有一个时原样返回，界面不画标签栏。
///
/// 基线是往 `tab2` 里那份列表上就地 `add`，投稿页重建一次就多一项；
/// 这里每次返回新列表，不改调用方手里的那份。
#[must_use]
pub fn space_contribute_items(
    mut items: Vec<SpaceTab2Item>,
    has_season_or_series: bool,
) -> Vec<SpaceTab2Item> {
    if items.len() > 1 && has_season_or_series {
        items.push(SpaceTab2Item {
            title: Some("全部合集/列表".to_owned()),
            param: Some("ugcSeason".to_owned()),
            ..SpaceTab2Item::default()
        });
    }
    items
}

// ------------------------------------------------------------ 投稿翻页

/// 投稿列表的六个标签，与 `bili_api::space::SpaceArchiveKind` 一一对应。
///
/// 领域层不依赖 `bili_api`，所以在这里另立一份。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpaceArchiveTab {
    Video,
    Charging,
    Season,
    Series,
    Bangumi,
    Comic,
}

/// 投稿视频的排序字段。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpaceArchiveOrderBy {
    Pubdate,
    Click,
}

/// 合集 / 列表的排序方向。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpaceArchiveDirection {
    Desc,
    Asc,
}

/// 翻一页投稿要发的那几个可省参数。省掉的就不发。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpaceArchiveQuery {
    /// 视频的游标：往后翻取末条，往前翻取首条。
    pub aid: Option<String>,
    pub order: Option<SpaceArchiveOrderBy>,
    pub sort: Option<SpaceArchiveDirection>,
    /// 只有充电专属按页码翻。
    pub page: Option<i64>,
    /// 从视频页进来定位时，首屏要把游标那一条也带上。
    pub include_cursor: bool,
}

/// 算出翻一页投稿的参数。
///
/// `first_aid` / `last_aid` 是已加载列表首 / 末条的 `param`；`page` 是
/// 已翻过的页数（0 表示首屏）。
#[allow(clippy::too_many_arguments)]
#[must_use]
pub fn space_archive_query(
    tab: SpaceArchiveTab,
    load_previous: bool,
    locating: bool,
    page: i64,
    first_aid: Option<&str>,
    last_aid: Option<&str>,
    order: SpaceArchiveOrderBy,
    sort: SpaceArchiveDirection,
) -> SpaceArchiveQuery {
    let video = tab == SpaceArchiveTab::Video;
    SpaceArchiveQuery {
        aid: video
            .then_some(if load_previous { first_aid } else { last_aid })
            .flatten()
            .map(str::to_owned),
        order: video.then_some(order),
        sort: if video {
            // 视频往前翻靠 `sort=asc` + 首条游标；往后翻不带 sort。
            load_previous.then_some(SpaceArchiveDirection::Asc)
        } else {
            Some(sort)
        },
        page: (tab == SpaceArchiveTab::Charging).then_some(page),
        include_cursor: locating && page == 0,
    }
}

/// 收到一页投稿后要更新的状态。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SpaceArchiveOutcome {
    /// `Some` 时更新「还能往前翻」；`None` 表示这页不影响它。
    pub has_prev: Option<bool>,
    /// 往前翻已经到头：界面要把「只滚内层」放开。
    pub release_inner_scroll: bool,
    /// 往后到底了。只会置真，刷新时由界面复位。
    pub reached_end: bool,
    /// 「共 N 视频」的 N。合集取本页条数（服务端给的是别的数）。
    pub count: Option<i64>,
}

/// 判一页投稿的翻页状态。
///
/// - 首屏与往前翻才更新 `has_prev`；
/// - 首屏与往后翻才判到底：视频看 `has_next == false`，其它看
///   `next == 0`，空页一律到底。
#[allow(clippy::too_many_arguments)]
#[must_use]
pub fn space_archive_outcome(
    tab: SpaceArchiveTab,
    first_page: bool,
    load_previous: bool,
    has_next: Option<bool>,
    has_prev: Option<bool>,
    next: Option<i64>,
    item_count: i64,
    count: Option<i64>,
) -> SpaceArchiveOutcome {
    let video = tab == SpaceArchiveTab::Video;
    let has_prev = (first_page || load_previous).then_some(has_prev == Some(true));
    let release_inner_scroll = load_previous && has_prev == Some(false);
    let reached_end = (first_page || !load_previous)
        && (if video {
            has_next == Some(false)
        } else {
            next == Some(0)
        } || item_count == 0);
    SpaceArchiveOutcome {
        has_prev,
        release_inner_scroll,
        reached_end,
        count: if tab == SpaceArchiveTab::Season {
            Some(item_count)
        } else {
            count
        },
    }
}

// ------------------------------------------------------------ 播放全部

/// 「播放全部 / 继续播放」要带给播放页的参数。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpacePlayAll {
    /// 服务端给了「继续播放」：从 `oid` 那条接着播。
    pub is_continue: bool,
    /// 继续播放时的稿件 aid。
    pub oid: Option<i64>,
    /// 播放全部时，从已加载列表的第几条开始（第一条有 `cid` 的）。
    pub index: Option<i64>,
    /// 播放列表的 `biz_id`：合集 id、列表 id 或 UP 主 mid。
    pub media_id: i64,
    /// 播放列表类型（按钮地址里的 `page_type`），只有合集 / 列表带。
    pub media_type: Option<i64>,
    pub desc: bool,
    /// 播放列表排序字段。播放全部时只有视频带（1 最新、2 最多播放）。
    pub sort_field: Option<i64>,
    /// 总条数。列表不带。
    pub count: Option<i64>,
}

/// 算「播放全部 / 继续播放」的参数。返回 `None` 表示什么都不做。
///
/// `items_with_cid` 是已加载稿件各自有没有 `cid`。
///
/// 基线把 `page_type` / `sort_field` 原样以字符串塞进路由参数，而播放页
/// 按整数读，合集「继续播放」会在那里类型出错；这里解析成整数，解析不了
/// 按没给。
#[allow(clippy::too_many_arguments)]
#[must_use]
pub fn space_play_all(
    tab: SpaceArchiveTab,
    button_text: Option<&str>,
    button_uri: Option<&str>,
    mid: i64,
    season_id: Option<i64>,
    series_id: Option<i64>,
    order: SpaceArchiveOrderBy,
    sort: SpaceArchiveDirection,
    count: Option<i64>,
    items_with_cid: &[bool],
) -> Option<SpacePlayAll> {
    let media_id = season_id.or(series_id).unwrap_or(mid);
    let in_list = season_id.is_some() || series_id.is_some();
    let count = if series_id.is_none() { count } else { None };
    let uri = button_uri.filter(|u| !u.is_empty());
    let int_param = |key: &str| {
        uri.and_then(|u| query_param(u, key))
            .and_then(|v| v.parse().ok())
    };
    let media_type = if in_list {
        int_param("page_type")
    } else {
        None
    };

    if button_text == Some("继续播放") && uri.is_some() {
        let oid: i64 = int_param("oid")?;
        return Some(SpacePlayAll {
            is_continue: true,
            oid: Some(oid),
            index: None,
            media_id,
            media_type,
            desc: uri.and_then(|u| query_param(u, "desc")).as_deref() == Some("1"),
            sort_field: int_param("sort_field"),
            count,
        });
    }

    let index = items_with_cid.iter().position(|has| *has)?;
    let video = tab == SpaceArchiveTab::Video;
    let flipped = if video {
        order == SpaceArchiveOrderBy::Click
    } else {
        sort == SpaceArchiveDirection::Asc
    };
    // 合集默认正序、其它默认倒序；合集 / 列表换了排序就反过来。
    let desc = season_id.is_none() != (in_list && flipped);
    Some(SpacePlayAll {
        is_continue: false,
        oid: None,
        index: i64::try_from(index).ok(),
        media_id,
        media_type,
        desc,
        sort_field: video.then_some(if order == SpaceArchiveOrderBy::Click {
            2
        } else {
            1
        }),
        count,
    })
}

/// 取查询串里某个键的值（解码后）。同名键取最后一个，与基线
/// `Uri.queryParameters` 一致。
fn query_param(uri: &str, key: &str) -> Option<String> {
    let query = uri.split_once('?')?.1;
    let query = query.split_once('#').map_or(query, |(q, _)| q);
    query.split('&').rev().find_map(|pair| {
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        (percent_decode(k) == key).then(|| percent_decode(v))
    })
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < bytes.len() => {
                let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).ok();
                match hex.and_then(|h| u8::from_str_radix(h, 16).ok()) {
                    Some(b) => {
                        out.push(b);
                        i += 3;
                        continue;
                    }
                    None => out.push(b'%'),
                }
            }
            b => out.push(b),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

// ------------------------------------------------------------ 收藏 / 图文 / 网页投稿

/// 空间「收藏」页首屏某一组是否已经到底：总数缺省按 -1，于是缺省即到底。
#[must_use]
pub fn space_fav_group_is_end(total: Option<i64>, loaded: i64) -> bool {
    total.unwrap_or(-1) <= loaded
}

/// 空间「收藏」页某一组翻页后是否到底：空页或 `has_more == false`。
#[must_use]
pub fn space_fav_more_is_end(page_len: i64, has_more: Option<bool>) -> bool {
    page_len == 0 || has_more == Some(false)
}

/// 服务端不下发筛选条时，图文页用的筛选项。
#[must_use]
pub fn space_opus_default_filter() -> SpaceTabFilter {
    SpaceTabFilter {
        text: Some("全部图文".to_owned()),
        meta: "all".to_owned(),
        tab_name: Some("图文".to_owned()),
    }
}

/// 两个筛选项是不是同一个：**只比 `meta`**。文案由服务端决定，拿它参与
/// 相等判断等于把选中态压在一句可变的中文上。
#[must_use]
pub fn space_tab_filter_same(a: &SpaceTabFilter, b: &SpaceTabFilter) -> bool {
    a.meta == b.meta
}

/// 网页投稿 / 合集列表的总页数（向上取整）。`page_size <= 0` 时为 0。
#[must_use]
pub fn space_web_total_pages(count: i64, page_size: i64) -> i64 {
    if page_size <= 0 || count <= 0 {
        return 0;
    }
    (count + page_size - 1) / page_size
}

/// 网页投稿 / 合集列表是否到底：页码到了总页数，或已加载条数够了总数。
#[must_use]
pub fn space_web_is_end(
    page: i64,
    total_pages: Option<i64>,
    count: Option<i64>,
    loaded: i64,
) -> bool {
    total_pages.is_some_and(|t| page >= t)
        || usize::try_from(loaded).is_ok_and(|n| crate::mine::reached_total(n, count))
}

// ------------------------------------------------------------ 漫画（#464）

/// 漫画列表是否到底（基线 `MemberComicController.checkIsEnd`）：已加载条数达到
/// 服务端总数；总数缺省时不判到底（空页由列表本身判）。
#[must_use]
pub fn space_comic_is_end(loaded: i64, count: Option<i64>) -> bool {
    usize::try_from(loaded).is_ok_and(|n| crate::mine::reached_total(n, count))
}

/// 点开一部漫画去的网页（基线 `MemberComicItem` 拼的 `manga.bilibili.com`
/// 详情页，`param` 是漫画 id）。`param` 为空时没有去处。
#[must_use]
pub fn space_comic_url(param: Option<&str>) -> Option<String> {
    param
        .filter(|p| !p.is_empty())
        .map(|p| format!("https://manga.bilibili.com/detail/mc{p}"))
}

// ------------------------------------------------------------ 收藏 / 追番 / 课堂（#465）

/// 空间「收藏」页里一项是哪一类（基线 `MemberFavItem` 按 `type` 分的四种）。
/// 决定卡片的说明行与角标，文案由宿主给。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpaceFavItemKind {
    /// 自己建的收藏夹（`type == 0`）：「n个内容 · 公开 / 私密」。
    Folder,
    /// 收藏的别人的收藏夹（`type == 11`）：「n个内容 · UP 主」，角标「收藏夹」。
    SubFolder,
    /// 订阅的合集（`type == 21`）：「n个视频 · n播放」，角标「合集」，带 UP 主。
    Season,
    /// 其它：只有「n个内容」。
    Other,
}

/// 见 [`SpaceFavItemKind`]。
#[must_use]
pub fn space_fav_item_kind(kind: Option<i64>) -> SpaceFavItemKind {
    match kind {
        Some(0) => SpaceFavItemKind::Folder,
        Some(11) => SpaceFavItemKind::SubFolder,
        Some(21) => SpaceFavItemKind::Season,
        _ => SpaceFavItemKind::Other,
    }
}

/// 点开空间「收藏」页里的一项去哪。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpaceFavItemOpen {
    /// 已失效（`state == 1`）：点了不响应。
    None,
    /// 收藏夹详情（`type` 为 0 或 11）。
    FavDetail,
    /// 订阅的合集详情（其余）。
    SubDetail,
}

/// 基线 `MemberFavItem.onTap`：失效的不响应；`type` 0 / 11 进收藏夹详情，
/// 其余（含 `type` 缺省）进合集详情。
#[must_use]
pub fn space_fav_item_open(kind: Option<i64>, state: Option<i64>) -> SpaceFavItemOpen {
    if state == Some(1) {
        return SpaceFavItemOpen::None;
    }
    match kind {
        Some(0 | 11) => SpaceFavItemOpen::FavDetail,
        _ => SpaceFavItemOpen::SubDetail,
    }
}

/// 追番列表是否到底（基线 `MemberBangumiCtr`：已加载条数达到 `count`；
/// 总数缺省不判到底，空页由列表本身判）。
#[must_use]
pub fn space_bangumi_is_end(loaded: i64, count: Option<i64>) -> bool {
    usize::try_from(loaded).is_ok_and(|n| crate::mine::reached_total(n, count))
}

/// 课堂卡片右上角的角标：服务端的 `marks` 用「|」连起来（基线
/// `MemberCheeseItem`，个人空间与收藏页的课堂共用这张卡）。没有时为空串。
#[must_use]
pub fn space_cheese_marks(marks: &[String]) -> String {
    marks.join("|")
}

// ------------------------------------------------------------ 主页标签（#461）

/// 主页标签上的一块。顺序即 [`space_home_sections`] 的摆放顺序。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpaceHomeBlock {
    /// 投稿视频。
    Archive,
    /// 收藏夹。
    Favourite,
    /// 最近投币的视频。
    CoinArchive,
    /// 最近点赞的视频。
    LikeArchive,
    /// 图文。
    Article,
    /// 音频。
    Audio,
    /// 漫画。
    Comic,
    /// 追番。
    Season,
}

impl SpaceHomeBlock {
    /// 「查看更多」找的一级标签 `param` 与投稿页二级标签 `param`（基线 `_header`
    /// 的 `param` / `param1`）。投币 / 点赞的一级标签服务端不下发，找不到时
    /// 进各自的全量页。
    #[must_use]
    pub fn params(self) -> (&'static str, Option<&'static str>) {
        match self {
            Self::Archive => ("contribute", Some("video")),
            Self::Favourite => ("favorite", None),
            Self::CoinArchive => ("coinArchive", None),
            Self::LikeArchive => ("likeArchive", None),
            Self::Article => ("contribute", Some("opus")),
            Self::Audio => ("contribute", Some("audio")),
            Self::Comic => ("contribute", Some("comic")),
            Self::Season => ("bangumi", None),
        }
    }
}

/// 点「查看更多」去哪。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpaceHomeMore {
    /// 切到本空间的第 `index` 个一级标签；`sub_index` 有值时投稿页同时落到
    /// 那个二级标签。
    Tab {
        index: usize,
        sub_index: Option<usize>,
    },
    /// 投币全量页。
    CoinArchive,
    /// 点赞全量页。
    LikeArchive,
    /// 没有去处（基线提示 `view <param>`）。
    Unsupported,
}

/// 主页上的一块：哪一块、标题右边的数量、本人看自己时的公开状态、「查看
/// 更多」去哪。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SpaceHomeSection {
    pub block: SpaceHomeBlock,
    pub count: i64,
    /// 本人看自己的空间时标题右边的眼睛：`Some(true)` 公开、`Some(false)`
    /// 隐藏；看别人（服务端不下发 `setting`）或这一块没有开关时为 `None`。
    pub visible: Option<bool>,
    pub more: SpaceHomeMore,
}

/// 「查看更多」去哪（基线 `_header` 的 `onTap`）。
///
/// `tabs` 是过滤后的一级标签（[`space_tab_layout`] 的结果）。找到 `param`
/// 就切过去，`param1` 在那个标签的二级标签里找得到时一并定位；找不到时投币 /
/// 点赞进全量页，其余没有去处。
#[must_use]
pub fn space_home_more(tabs: &[SpaceTab2], param: &str, param1: Option<&str>) -> SpaceHomeMore {
    if let Some(index) = tabs.iter().position(|t| t.param.as_deref() == Some(param)) {
        let sub_index = param1
            .filter(|p| ["video", "opus", "audio", "comic"].contains(p))
            .and_then(|p1| {
                tabs[index]
                    .items
                    .iter()
                    .position(|i| i.param.as_deref() == Some(p1))
            });
        return SpaceHomeMore::Tab { index, sub_index };
    }
    match param {
        "coinArchive" => SpaceHomeMore::CoinArchive,
        "likeArchive" => SpaceHomeMore::LikeArchive,
        _ => SpaceHomeMore::Unsupported,
    }
}

/// 主页标签要摆哪几块（基线 `MemberHome._buildBody`）：按固定顺序，只留有
/// 内容的块。`tabs` 同 [`space_home_more`]。`owner` 为看自己的空间：只有这时
/// 才按 `setting` 画眼睛（基线只在 `mid == 主账号` 时记下 `spaceSetting`）。
#[must_use]
pub fn space_home_sections(
    page: &SpacePage,
    tabs: &[SpaceTab2],
    owner: bool,
) -> Vec<SpaceHomeSection> {
    let setting = page.setting.as_ref().filter(|_| owner);
    let eye =
        |pick: fn(&crate::space::SpaceSetting) -> Option<i64>| setting.map(|s| pick(s) == Some(1));
    let video = |b: &Option<crate::space::SpaceVideoBlock>| {
        b.as_ref()
            .filter(|b| !b.items.is_empty())
            .map(|b| b.count.unwrap_or(0))
    };
    let blocks = [
        (SpaceHomeBlock::Archive, video(&page.archive), None),
        (
            SpaceHomeBlock::Favourite,
            page.favourite
                .as_ref()
                .filter(|b| !b.items.is_empty())
                .map(|b| b.count.unwrap_or(0)),
            eye(|s| s.fav_video),
        ),
        (
            SpaceHomeBlock::CoinArchive,
            video(&page.coin_archive),
            eye(|s| s.coins_video),
        ),
        (
            SpaceHomeBlock::LikeArchive,
            video(&page.like_archive),
            eye(|s| s.likes_video),
        ),
        (
            SpaceHomeBlock::Article,
            page.article
                .as_ref()
                .filter(|b| !b.items.is_empty())
                .map(|b| b.count.unwrap_or(0)),
            None,
        ),
        (
            SpaceHomeBlock::Audio,
            page.audio
                .as_ref()
                .filter(|b| !b.items.is_empty())
                .map(|b| b.count.unwrap_or(0)),
            None,
        ),
        (SpaceHomeBlock::Comic, video(&page.comic), None),
        (
            SpaceHomeBlock::Season,
            video(&page.season),
            eye(|s| s.bangumi),
        ),
    ];
    blocks
        .into_iter()
        .filter_map(|(block, count, visible)| {
            let (param, param1) = block.params();
            Some(SpaceHomeSection {
                block,
                count: count?,
                visible,
                more: space_home_more(tabs, param, param1),
            })
        })
        .collect()
}

/// 主页底部要不要「TA现在并没有直播，去TA直播间」：有直播间但没在播。
#[must_use]
pub fn space_home_live_hint(live: Option<&SpaceLive>) -> bool {
    live.is_some_and(|l| l.room_status == Some(1) && l.live_status != Some(1))
}

/// 点开主页 / 投币 / 点赞列表里的一张卡去哪。宿主按种类读条目里对应的字段。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpaceItemOpen {
    /// 番剧，`param` 是 ep id。
    PgcEp,
    /// 番剧，按 `uri` 打开。
    PgcUri,
    /// 普通视频：有 `bvid` 用它，否则 `param` 是 aid。
    Video,
    /// 交给站内路由解析 `uri`。
    Uri,
    /// 没有去处，点了不响应。
    None,
}

fn has_text(s: Option<&str>) -> bool {
    s.is_some_and(|s| !s.is_empty())
}

/// 主页视频块的一张卡（基线 `VideoCardVMemberHome.onPushDetail`）：`goto`
/// 为 `bangumi` 进番剧；`av` 时番剧按 `uri`、否则要有 aid 或 BV 号；其余交给
/// 站内路由。
#[must_use]
pub fn space_archive_open(item: &SpaceArchiveItem) -> SpaceItemOpen {
    match item.goto.as_deref() {
        Some("bangumi") => {
            if item
                .param
                .as_deref()
                .is_some_and(|p| p.parse::<i64>().is_ok())
            {
                SpaceItemOpen::PgcEp
            } else {
                SpaceItemOpen::None
            }
        }
        Some("av") => {
            if item.is_pgc == Some(true) {
                if has_text(item.uri.as_deref()) {
                    SpaceItemOpen::PgcUri
                } else {
                    SpaceItemOpen::None
                }
            } else if item.bvid.is_some()
                || item
                    .param
                    .as_deref()
                    .is_some_and(|p| p.parse::<i64>().is_ok())
            {
                SpaceItemOpen::Video
            } else {
                SpaceItemOpen::None
            }
        }
        _ if has_text(item.uri.as_deref()) => SpaceItemOpen::Uri,
        _ => SpaceItemOpen::None,
    }
}

/// 投币 / 点赞列表的一张卡（基线 `MemberCoinLikeItem._onTap`）：番剧按 `uri`，
/// 否则 `param` 是 aid。
#[must_use]
pub fn space_coin_like_open(item: &CoinLikeArcItem) -> SpaceItemOpen {
    if item.is_pgc == Some(true) {
        if has_text(item.uri.as_deref()) {
            SpaceItemOpen::PgcUri
        } else {
            SpaceItemOpen::None
        }
    } else if item
        .param
        .as_deref()
        .is_some_and(|p| p.parse::<i64>().is_ok())
    {
        SpaceItemOpen::Video
    } else {
        SpaceItemOpen::None
    }
}

// ------------------------------------------------------------ 空间搜索（#466）

/// 空间搜索（搜 TA 的投稿）里一条结果点开去哪（基线 `SearchArchiveGrpc.open`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpaceSearchOpen {
    /// 课堂：按 `uri` 打开课堂页（`uri` 缺省时同基线传空串）。
    Pugv,
    /// 番剧：按 `redirect_url` 打开。
    Pgc,
    /// 普通视频：aid 转 BV 号进详情页，带 `first_cid`。
    Video,
}

/// 一条空间搜索结果点开去哪：课堂优先，其次有跳转地址的进番剧，其余是视频。
#[must_use]
pub fn space_search_open(item: &SpaceSearchArchiveItem) -> SpaceSearchOpen {
    if item.is_pugv {
        SpaceSearchOpen::Pugv
    } else if has_text(item.redirect_url.as_deref()) {
        SpaceSearchOpen::Pgc
    } else {
        SpaceSearchOpen::Video
    }
}

/// 空间搜索是否到底：已加载条数够了服务端给的总数。总数缺省按 0（基线
/// `total ?? 0`），即缺省就到底。空页到底是列表的通用规则，宿主自己判。
#[must_use]
pub fn space_search_is_end(total: Option<i64>, loaded: i64) -> bool {
    loaded >= total.unwrap_or(0)
}

// ------------------------------------------------------------ 投稿列表的卡片

/// 投稿卡上的观看进度（基线 `VideoCardHMemberVideo` 的 `topDuration` 与进度条）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SpaceArchiveProgress {
    /// 看到的位置，秒。
    pub progress: i64,
    /// 观看记录里的总时长，秒（恒大于 0）。
    pub duration: i64,
    /// 看完了：封面上写「已看完」而不是「看到哪 / 总长」。
    pub finished: bool,
}

/// 有观看进度时给进度；没有（缺字段或总时长不大于 0）时为 `None`，界面改画
/// 稿件自己的时长（`duration > 0` 才画）。
#[must_use]
pub fn space_archive_progress(item: &SpaceArchiveItem) -> Option<SpaceArchiveProgress> {
    let h = item.history.as_ref()?;
    let (progress, duration) = (h.progress?, h.duration?);
    (duration > 0).then_some(SpaceArchiveProgress {
        progress,
        duration,
        finished: progress == duration,
    })
}

/// 投稿卡封面右下角的角标（基线把全部角标用 `|` 连成一个）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpaceArchiveBadge {
    pub text: String,
    /// 第一个角标是「充电专属」：用警示色。
    pub charging: bool,
}

/// 没有角标时为 `None`。
#[must_use]
pub fn space_archive_badge(item: &SpaceArchiveItem) -> Option<SpaceArchiveBadge> {
    let first = item.badges.first()?;
    Some(SpaceArchiveBadge {
        text: item.badges.join("|"),
        charging: first == "充电专属",
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::space::{SpaceCard, SpaceRelation};

    #[test]
    fn relation_status_folds_special_into_minus_ten() {
        let mut r = crate::user_list::Relation::default();
        assert_eq!(relation_status(&r), 0);
        r.attribute = Some(2);
        assert_eq!(relation_status(&r), RELATION_FOLLOWING);
        r.special = Some(1);
        assert_eq!(relation_status(&r), RELATION_SPECIAL);
        r.special = Some(0);
        r.attribute = Some(128);
        assert_eq!(relation_status(&r), RELATION_BLOCKED);
    }

    #[test]
    fn member_tab_param_follows_enum() {
        assert_eq!(member_tab_param(0), Some("def"));
        assert_eq!(member_tab_param(3), Some("contribute"));
        assert_eq!(member_tab_param(7), Some("shop"));
        assert_eq!(member_tab_param(8), None);
        assert_eq!(member_tab_param(-1), None);
    }

    fn page(
        relation: Option<i64>,
        guest: Option<i64>,
        special: Option<i64>,
        card: Option<(i64, Option<i64>)>,
    ) -> SpacePage {
        SpacePage {
            relation,
            guest_relation: guest,
            rel_special: special,
            card: card.map(|(is_follow, status)| SpaceCard {
                relation: Some(SpaceRelation {
                    status,
                    is_follow: Some(is_follow),
                    is_followed: None,
                }),
                ..SpaceCard::default()
            }),
            ..SpacePage::default()
        }
    }

    #[test]
    fn relation_status_follows_baseline() {
        assert_eq!(
            space_relation_status(&page(Some(-1), None, None, None)),
            Some(128)
        );
        assert_eq!(
            space_relation_status(&page(Some(-999), Some(-1), None, None)),
            Some(-1)
        );
        assert_eq!(
            space_relation_status(&page(Some(-999), Some(0), None, None)),
            None
        );
        assert_eq!(
            space_relation_status(&page(Some(2), None, Some(1), Some((1, Some(6))))),
            Some(-10)
        );
        assert_eq!(
            space_relation_status(&page(Some(2), None, None, Some((1, Some(6))))),
            Some(6)
        );
        assert_eq!(
            space_relation_status(&page(Some(2), None, None, Some((1, None)))),
            Some(2)
        );
        assert_eq!(
            space_relation_status(&page(Some(3), None, Some(1), Some((0, Some(6))))),
            Some(3)
        );
        assert_eq!(
            space_relation_status(&page(None, None, None, None)),
            Some(0)
        );
    }

    #[test]
    fn relation_transitions() {
        for s in [0, 128, -1] {
            assert!(!space_relation_is_follow(s));
        }
        for s in [2, 4, 6, -10] {
            assert!(space_relation_is_follow(s));
        }
        assert_eq!(space_relation_block_act(128), 6);
        assert_eq!(space_relation_block_act(2), 5);
        assert_eq!(space_relation_after_block(128), 0);
        assert_eq!(space_relation_after_block(4), 128);
        assert_eq!(space_relation_after_remove_fan(4), 2);
        assert_eq!(space_relation_after_remove_fan(6), 6);
    }

    fn tabs(params: &[&str]) -> Vec<SpaceTab2> {
        params
            .iter()
            .map(|p| SpaceTab2 {
                title: Some((*p).to_owned()),
                param: Some((*p).to_owned()),
                items: Vec::new(),
            })
            .collect()
    }

    fn params(layout: &SpaceTabLayout) -> Vec<&str> {
        layout
            .tabs
            .iter()
            .filter_map(|t| t.param.as_deref())
            .collect()
    }

    #[test]
    fn tab_filter_and_home_removal() {
        let all = tabs(&["home", "dynamic", "contribute", "shop", "unknown", "cheese"]);
        let l = space_tab_layout(all.clone(), true, None, None, false);
        assert_eq!(params(&l), ["home", "dynamic", "contribute", "cheese"]);
        let l = space_tab_layout(all.clone(), false, None, None, true);
        assert_eq!(params(&l), ["dynamic", "contribute", "shop", "cheese"]);
        // home 不在第一个时不动。
        let l = space_tab_layout(tabs(&["dynamic", "home"]), false, None, None, false);
        assert_eq!(params(&l), ["dynamic", "home"]);
        let mut none = tabs(&["home"]);
        none[0].param = None;
        assert!(
            space_tab_layout(none, true, None, None, false)
                .tabs
                .is_empty()
        );
    }

    #[test]
    fn tab_initial_index() {
        let all = tabs(&["home", "dynamic", "contribute", "favorite"]);
        let l = space_tab_layout(all.clone(), true, Some("video"), None, false);
        assert_eq!(l.initial_index, 2);
        let l = space_tab_layout(all.clone(), true, Some("video"), Some("favorite"), false);
        assert_eq!(l.initial_index, 3);
        // 偏好找不到时退回服务端默认；def 等于没偏好。
        let l = space_tab_layout(all.clone(), true, Some("dynamic"), Some("cheese"), false);
        assert_eq!(l.initial_index, 1);
        let l = space_tab_layout(all.clone(), true, Some("dynamic"), Some("def"), false);
        assert_eq!(l.initial_index, 1);
        let l = space_tab_layout(all.clone(), true, Some("bangumi"), None, false);
        assert_eq!(l.initial_index, 0);
        // 去掉 home 后下标跟着变。
        let l = space_tab_layout(all, false, Some("dynamic"), None, false);
        assert_eq!(l.initial_index, 0);
    }

    #[test]
    fn fallback_and_contribute_items() {
        let f = space_fallback_tab2();
        let p: Vec<_> = f.iter().filter_map(|t| t.param.as_deref()).collect();
        assert_eq!(p, ["dynamic", "contribute", "favorite", "bangumi"]);
        assert_eq!(f[1].items[0].param.as_deref(), Some("video"));

        let one = vec![SpaceTab2Item::default()];
        assert_eq!(space_contribute_items(one.clone(), true).len(), 1);
        let two = vec![SpaceTab2Item::default(), SpaceTab2Item::default()];
        assert_eq!(space_contribute_items(two.clone(), false).len(), 2);
        let with = space_contribute_items(two, true);
        assert_eq!(with.len(), 3);
        assert_eq!(with[2].param.as_deref(), Some("ugcSeason"));
    }

    use SpaceArchiveDirection::{Asc, Desc};
    use SpaceArchiveOrderBy::{Click, Pubdate};
    use SpaceArchiveTab::{Bangumi, Charging, Season, Series, Video};

    #[test]
    fn archive_query() {
        let q = space_archive_query(Video, false, true, 0, Some("f"), Some("l"), Click, Desc);
        assert_eq!(q.aid.as_deref(), Some("l"));
        assert_eq!(q.order, Some(Click));
        assert_eq!(q.sort, None);
        assert_eq!(q.page, None);
        assert!(q.include_cursor);
        let q = space_archive_query(Video, true, true, 2, Some("f"), Some("l"), Pubdate, Desc);
        assert_eq!(q.aid.as_deref(), Some("f"));
        assert_eq!(q.sort, Some(Asc));
        assert!(!q.include_cursor);
        let q = space_archive_query(Season, false, false, 3, Some("f"), Some("l"), Click, Asc);
        assert_eq!(q.aid, None);
        assert_eq!(q.order, None);
        assert_eq!(q.sort, Some(Asc));
        let q = space_archive_query(Charging, false, false, 3, None, None, Pubdate, Desc);
        assert_eq!(q.page, Some(3));
        assert_eq!(q.sort, Some(Desc));
    }

    #[test]
    fn archive_outcome() {
        // 首屏：更新 has_prev、判到底。
        let o = space_archive_outcome(
            Video,
            true,
            false,
            Some(false),
            Some(true),
            None,
            5,
            Some(9),
        );
        assert_eq!(o.has_prev, Some(true));
        assert!(o.reached_end);
        assert_eq!(o.count, Some(9));
        // 往后翻：不碰 has_prev。
        let o = space_archive_outcome(Video, false, false, Some(true), Some(false), None, 5, None);
        assert_eq!(o.has_prev, None);
        assert!(!o.reached_end);
        // 往前翻到头：放开内层滚动，且不判到底（空页也不判）。
        let o = space_archive_outcome(Video, false, true, Some(false), None, None, 0, None);
        assert_eq!(o.has_prev, Some(false));
        assert!(o.release_inner_scroll);
        assert!(!o.reached_end);
        // 非视频看 next。
        assert!(
            space_archive_outcome(Series, false, false, Some(false), None, Some(0), 3, None)
                .reached_end
        );
        assert!(
            !space_archive_outcome(Series, false, false, Some(false), None, None, 3, None)
                .reached_end
        );
        assert!(
            space_archive_outcome(Bangumi, false, false, None, None, Some(7), 0, None).reached_end
        );
        // 合集的总数取本页条数。
        assert_eq!(
            space_archive_outcome(Season, true, false, None, None, Some(1), 4, Some(99)).count,
            Some(4)
        );
    }

    #[test]
    fn play_all_continue() {
        let uri = "bilibili://music/playlist/playpage/1?oid=170001&page_type=8&desc=1&sort_field=3";
        let p = space_play_all(
            Season,
            Some("继续播放"),
            Some(uri),
            9,
            Some(5),
            None,
            Pubdate,
            Desc,
            Some(20),
            &[],
        )
        .unwrap();
        assert!(p.is_continue);
        assert_eq!(p.oid, Some(170_001));
        assert_eq!(p.media_id, 5);
        assert_eq!(p.media_type, Some(8));
        assert!(p.desc);
        assert_eq!(p.sort_field, Some(3));
        assert_eq!(p.count, Some(20));
        // 列表不带 count；UP 主投稿不带 media_type。
        let p = space_play_all(
            Series,
            Some("继续播放"),
            Some(uri),
            9,
            None,
            Some(6),
            Pubdate,
            Desc,
            Some(20),
            &[],
        )
        .unwrap();
        assert_eq!(p.count, None);
        assert_eq!(p.media_id, 6);
        let p = space_play_all(
            Video,
            Some("继续播放"),
            Some(uri),
            9,
            None,
            None,
            Pubdate,
            Desc,
            Some(20),
            &[],
        )
        .unwrap();
        assert_eq!(p.media_type, None);
        assert_eq!(p.media_id, 9);
        // 没有 oid：什么都不做，也不落到「播放全部」。
        assert_eq!(
            space_play_all(
                Video,
                Some("继续播放"),
                Some("a://b?x=1"),
                9,
                None,
                None,
                Pubdate,
                Desc,
                None,
                &[true]
            ),
            None
        );
    }

    #[test]
    fn play_all_first() {
        let uri = Some("a://b?page_type=8");
        let p = space_play_all(
            Video,
            Some("播放全部"),
            uri,
            9,
            None,
            None,
            Click,
            Desc,
            Some(3),
            &[false, true],
        )
        .unwrap();
        assert!(!p.is_continue);
        assert_eq!(p.index, Some(1));
        assert!(p.desc);
        assert_eq!(p.sort_field, Some(2));
        assert_eq!(p.media_type, None);
        // 合集默认正序，倒过来排就是倒序。
        let p = space_play_all(
            Season,
            None,
            uri,
            9,
            Some(5),
            None,
            Pubdate,
            Desc,
            Some(3),
            &[true],
        )
        .unwrap();
        assert!(!p.desc);
        assert_eq!(p.sort_field, None);
        assert_eq!(p.media_type, Some(8));
        let p = space_play_all(
            Season,
            None,
            uri,
            9,
            Some(5),
            None,
            Pubdate,
            Asc,
            Some(3),
            &[true],
        )
        .unwrap();
        assert!(p.desc);
        let p = space_play_all(
            Series,
            None,
            uri,
            9,
            None,
            Some(6),
            Pubdate,
            Asc,
            Some(3),
            &[true],
        )
        .unwrap();
        assert!(!p.desc);
        assert_eq!(
            space_play_all(
                Video,
                None,
                uri,
                9,
                None,
                None,
                Pubdate,
                Desc,
                None,
                &[false]
            ),
            None
        );
    }

    #[test]
    fn query_param_decodes() {
        assert_eq!(
            query_param("a://b?x=1&k=a%20b+c&k=2#f", "k").as_deref(),
            Some("2")
        );
        assert_eq!(
            query_param("a://b?k=a%20b+c", "k").as_deref(),
            Some("a b c")
        );
        assert_eq!(query_param("a://b?k=%zz%", "k").as_deref(), Some("%zz%"));
        assert_eq!(query_param("a://b", "k"), None);
    }

    #[test]
    fn fav_opus_web() {
        assert!(space_fav_group_is_end(None, 0));
        assert!(space_fav_group_is_end(Some(3), 3));
        assert!(!space_fav_group_is_end(Some(4), 3));
        assert!(space_fav_more_is_end(0, Some(true)));
        assert!(space_fav_more_is_end(3, Some(false)));
        assert!(!space_fav_more_is_end(3, None));

        let d = space_opus_default_filter();
        assert_eq!(d.meta, "all");
        let other = SpaceTabFilter {
            text: Some("别的文案".to_owned()),
            ..d.clone()
        };
        assert!(space_tab_filter_same(&d, &other));

        assert_eq!(space_web_total_pages(61, 30), 3);
        assert_eq!(space_web_total_pages(60, 30), 2);
        assert_eq!(space_web_total_pages(0, 30), 0);
        assert!(space_web_is_end(3, Some(3), None, 0));
        assert!(!space_web_is_end(2, Some(3), Some(90), 60));
        assert!(space_web_is_end(1, None, Some(10), 10));
        assert!(!space_web_is_end(1, None, None, 10));
    }

    #[test]
    fn comic_end_and_url_follow_the_baseline() {
        assert!(space_comic_is_end(20, Some(20)));
        assert!(!space_comic_is_end(19, Some(20)));
        assert!(!space_comic_is_end(20, None));
        assert_eq!(
            space_comic_url(Some("12345")).as_deref(),
            Some("https://manga.bilibili.com/detail/mc12345")
        );
        assert_eq!(space_comic_url(Some("")), None);
        assert_eq!(space_comic_url(None), None);
    }

    #[test]
    fn menu_items_follow_the_baseline_conditions() {
        use SpaceMenuItem as M;
        let guest = SpaceMenuInput::default();
        assert_eq!(space_menu_items(guest), [M::Block, M::Share]);
        // 未登录时「对方关注了我」不算。
        let guest = SpaceMenuInput {
            followed_me: true,
            web_archive: true,
            shortcut: true,
            ..guest
        };
        assert_eq!(
            space_menu_items(guest),
            [M::Block, M::Share, M::Shortcut, M::WebArchive]
        );
        let other = SpaceMenuInput {
            logged_in: true,
            relation: RELATION_MUTUAL,
            followed_me: true,
            ..SpaceMenuInput::default()
        };
        assert_eq!(
            space_menu_items(other),
            [M::Block, M::RemoveFan, M::Share, M::FollowTime, M::Report]
        );
        let blocked = SpaceMenuInput {
            relation: RELATION_BLOCKED,
            followed_me: false,
            ..other
        };
        assert_eq!(space_menu_items(blocked), [M::Block, M::Share, M::Report]);
        let me = SpaceMenuInput {
            owner: true,
            logged_in: true,
            vip: true,
            ..SpaceMenuInput::default()
        };
        assert_eq!(
            space_menu_items(me),
            [
                M::Share,
                M::VipExp,
                M::LoginDevices,
                M::LoginLog,
                M::CoinLog,
                M::ExpLog,
                M::FansMedal,
                M::SpaceSetting
            ]
        );
        let me = SpaceMenuInput { vip: false, ..me };
        assert_eq!(space_menu_items(me)[1], M::LoginDevices);
    }

    fn video_block(count: Option<i64>, n: usize) -> Option<crate::space::SpaceVideoBlock> {
        Some(crate::space::SpaceVideoBlock {
            count,
            items: vec![SpaceArchiveItem::default(); n],
        })
    }

    #[test]
    fn home_more_targets_follow_the_baseline_header() {
        let mut t = tabs(&["home", "dynamic", "contribute", "favorite"]);
        t[2].items = ["video", "audio"]
            .iter()
            .map(|p| SpaceTab2Item {
                param: Some((*p).to_owned()),
                ..SpaceTab2Item::default()
            })
            .collect();
        assert_eq!(
            space_home_more(&t, "contribute", Some("audio")),
            SpaceHomeMore::Tab {
                index: 2,
                sub_index: Some(1)
            }
        );
        // 二级标签里没有：只切一级。
        assert_eq!(
            space_home_more(&t, "contribute", Some("comic")),
            SpaceHomeMore::Tab {
                index: 2,
                sub_index: None
            }
        );
        assert_eq!(
            space_home_more(&t, "favorite", None),
            SpaceHomeMore::Tab {
                index: 3,
                sub_index: None
            }
        );
        assert_eq!(
            space_home_more(&t, "coinArchive", None),
            SpaceHomeMore::CoinArchive
        );
        assert_eq!(
            space_home_more(&t, "likeArchive", None),
            SpaceHomeMore::LikeArchive
        );
        assert_eq!(
            space_home_more(&t, "bangumi", None),
            SpaceHomeMore::Unsupported
        );
    }

    #[test]
    fn home_sections_keep_order_and_skip_empty_blocks() {
        let p = SpacePage {
            archive: video_block(Some(12), 2),
            coin_archive: video_block(Some(3), 1),
            like_archive: video_block(Some(5), 0),
            season: video_block(None, 1),
            ..SpacePage::default()
        };
        let t = tabs(&["home", "contribute", "bangumi"]);
        let got = space_home_sections(&p, &t, false);
        let blocks: Vec<_> = got.iter().map(|s| s.block).collect();
        assert_eq!(
            blocks,
            [
                SpaceHomeBlock::Archive,
                SpaceHomeBlock::CoinArchive,
                SpaceHomeBlock::Season
            ]
        );
        assert_eq!(got[0].count, 12);
        assert_eq!(got[2].count, 0);
        // 看别人：没有眼睛。
        assert!(got.iter().all(|s| s.visible.is_none()));
        assert_eq!(got[1].more, SpaceHomeMore::CoinArchive);
        assert_eq!(
            got[2].more,
            SpaceHomeMore::Tab {
                index: 2,
                sub_index: None
            }
        );
    }

    #[test]
    fn home_sections_show_the_eye_only_for_the_owner() {
        let p = SpacePage {
            archive: video_block(Some(1), 1),
            coin_archive: video_block(Some(1), 1),
            like_archive: video_block(Some(1), 1),
            setting: Some(crate::space::SpaceSetting {
                coins_video: Some(1),
                likes_video: Some(0),
                ..Default::default()
            }),
            ..SpacePage::default()
        };
        let got = space_home_sections(&p, &[], true);
        assert_eq!(got[0].visible, None);
        assert_eq!(got[1].visible, Some(true));
        assert_eq!(got[2].visible, Some(false));
        // 看别人时即使服务端给了 `setting` 也不画。
        assert!(
            space_home_sections(&p, &[], false)
                .iter()
                .all(|s| s.visible.is_none())
        );
    }

    #[test]
    fn live_hint_only_when_room_exists_but_offline() {
        let live = |room, status| SpaceLive {
            room_status: room,
            live_status: status,
            room_id: Some(1),
        };
        assert!(space_home_live_hint(Some(&live(Some(1), Some(0)))));
        assert!(space_home_live_hint(Some(&live(Some(1), None))));
        assert!(!space_home_live_hint(Some(&live(Some(1), Some(1)))));
        assert!(!space_home_live_hint(Some(&live(Some(0), Some(0)))));
        assert!(!space_home_live_hint(None));
    }

    #[test]
    fn archive_open_kinds() {
        let item = |goto: &str, param: Option<&str>, bvid: Option<&str>, pgc, uri: Option<&str>| {
            SpaceArchiveItem {
                goto: Some(goto.to_owned()),
                param: param.map(str::to_owned),
                bvid: bvid.map(str::to_owned),
                is_pgc: pgc,
                uri: uri.map(str::to_owned),
                ..SpaceArchiveItem::default()
            }
        };
        let o = |i: &SpaceArchiveItem| space_archive_open(i);
        assert_eq!(
            o(&item("bangumi", Some("123"), None, None, None)),
            SpaceItemOpen::PgcEp
        );
        assert_eq!(
            o(&item("bangumi", Some("x"), None, None, None)),
            SpaceItemOpen::None
        );
        assert_eq!(
            o(&item("av", Some("1"), None, Some(true), Some("u"))),
            SpaceItemOpen::PgcUri
        );
        assert_eq!(
            o(&item("av", Some("1"), None, Some(true), Some(""))),
            SpaceItemOpen::None
        );
        assert_eq!(
            o(&item("av", Some("1"), None, None, None)),
            SpaceItemOpen::Video
        );
        assert_eq!(
            o(&item("av", None, Some("BV1"), None, None)),
            SpaceItemOpen::Video
        );
        assert_eq!(o(&item("av", None, None, None, None)), SpaceItemOpen::None);
        assert_eq!(
            o(&item("comic", None, None, None, Some("bilicomic://x"))),
            SpaceItemOpen::Uri
        );
        assert_eq!(
            o(&item("comic", None, None, None, None)),
            SpaceItemOpen::None
        );
    }

    #[test]
    fn coin_like_open_kinds() {
        let item = |param: Option<&str>, pgc, uri: Option<&str>| CoinLikeArcItem {
            param: param.map(str::to_owned),
            is_pgc: pgc,
            uri: uri.map(str::to_owned),
            ..CoinLikeArcItem::default()
        };
        assert_eq!(
            space_coin_like_open(&item(Some("1"), None, None)),
            SpaceItemOpen::Video
        );
        assert_eq!(
            space_coin_like_open(&item(None, None, None)),
            SpaceItemOpen::None
        );
        assert_eq!(
            space_coin_like_open(&item(Some("1"), Some(true), Some("u"))),
            SpaceItemOpen::PgcUri
        );
        assert_eq!(
            space_coin_like_open(&item(Some("1"), Some(true), None)),
            SpaceItemOpen::None
        );
    }

    #[test]
    fn search_open_kinds() {
        let item = |pugv, redirect: Option<&str>| SpaceSearchArchiveItem {
            is_pugv: pugv,
            redirect_url: redirect.map(str::to_owned),
            ..SpaceSearchArchiveItem::default()
        };
        assert_eq!(
            space_search_open(&item(true, Some("r"))),
            SpaceSearchOpen::Pugv
        );
        assert_eq!(
            space_search_open(&item(false, Some("r"))),
            SpaceSearchOpen::Pgc
        );
        assert_eq!(
            space_search_open(&item(false, Some(""))),
            SpaceSearchOpen::Video
        );
        assert_eq!(
            space_search_open(&item(false, None)),
            SpaceSearchOpen::Video
        );
    }

    #[test]
    fn search_end_follows_the_total() {
        assert!(!space_search_is_end(Some(30), 20));
        assert!(space_search_is_end(Some(30), 30));
        assert!(space_search_is_end(Some(0), 0));
        assert!(space_search_is_end(None, 20));
    }

    #[test]
    fn archive_progress_needs_positive_duration() {
        use crate::space::SpaceArchiveHistory;
        let mut item = SpaceArchiveItem::default();
        assert_eq!(space_archive_progress(&item), None);
        item.history = Some(SpaceArchiveHistory {
            progress: Some(30),
            duration: Some(0),
        });
        assert_eq!(space_archive_progress(&item), None);
        item.history = Some(SpaceArchiveHistory {
            progress: Some(30),
            duration: Some(60),
        });
        assert_eq!(
            space_archive_progress(&item),
            Some(SpaceArchiveProgress {
                progress: 30,
                duration: 60,
                finished: false
            })
        );
        item.history = Some(SpaceArchiveHistory {
            progress: Some(60),
            duration: Some(60),
        });
        assert!(space_archive_progress(&item).unwrap().finished);
        item.history = Some(SpaceArchiveHistory {
            progress: None,
            duration: Some(60),
        });
        assert_eq!(space_archive_progress(&item), None);
    }

    #[test]
    fn archive_badge_joins_and_flags_charging() {
        let mut item = SpaceArchiveItem::default();
        assert_eq!(space_archive_badge(&item), None);
        item.badges = vec!["充电专属".to_owned(), "合作".to_owned()];
        assert_eq!(
            space_archive_badge(&item),
            Some(SpaceArchiveBadge {
                text: "充电专属|合作".to_owned(),
                charging: true
            })
        );
        item.badges = vec!["合作".to_owned(), "充电专属".to_owned()];
        assert!(!space_archive_badge(&item).unwrap().charging);
    }

    #[test]
    fn fav_items_open_and_kind_follow_the_baseline() {
        assert_eq!(space_fav_item_kind(Some(0)), SpaceFavItemKind::Folder);
        assert_eq!(space_fav_item_kind(Some(11)), SpaceFavItemKind::SubFolder);
        assert_eq!(space_fav_item_kind(Some(21)), SpaceFavItemKind::Season);
        assert_eq!(space_fav_item_kind(None), SpaceFavItemKind::Other);
        assert_eq!(
            space_fav_item_open(Some(0), None),
            SpaceFavItemOpen::FavDetail
        );
        assert_eq!(
            space_fav_item_open(Some(11), Some(0)),
            SpaceFavItemOpen::FavDetail
        );
        assert_eq!(
            space_fav_item_open(Some(21), None),
            SpaceFavItemOpen::SubDetail
        );
        assert_eq!(space_fav_item_open(None, None), SpaceFavItemOpen::SubDetail);
        assert_eq!(
            space_fav_item_open(Some(0), Some(1)),
            SpaceFavItemOpen::None
        );
    }

    #[test]
    fn bangumi_end_and_cheese_marks() {
        assert!(space_bangumi_is_end(20, Some(20)));
        assert!(!space_bangumi_is_end(19, Some(20)));
        assert!(!space_bangumi_is_end(5, None));
        assert_eq!(space_cheese_marks(&[]), "");
        assert_eq!(space_cheese_marks(&["a".to_owned(), "b".to_owned()]), "a|b");
    }
}
