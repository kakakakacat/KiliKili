//! 音频页的播放列表与切换规则（#646）。
//!
//! 移植自基线 `v0.1.0:lib/pages/audio/controller.dart`（`AudioController`）：
//!
//! - **播放列表**：按锚点（oid / subId / itemType / 来源 / extraId）拉第一页，
//!   前后翻页用服务端给的游标，`reachStart` / `reachEnd` 时游标作废；往前插入
//!   后当前下标跟着后移；切换排序后按当前条目重拉。见 [`AudioQueue::query`]、
//!   [`AudioQueue::apply`]、[`AudioQueue::set_order`]。
//! - **切换**：上一首 / 下一首（含「下一分 P」分支、切到倒数第一项时预取下一页）、
//!   点选某项时 subId 的取法、播完按「播放顺序」怎么办。见
//!   [`AudioQueue::play_prev`]、[`AudioQueue::play_next`]、
//!   [`AudioQueue::play_index`]、[`AudioQueue::on_completed`]。
//! - **起播**：从视频页带着音频地址进来时直接播，不再取流（[`AudioStart`]）。
//! - 收藏 / 评论 / 转发用的类型码（[`AudioQueue::fav_rid_type`] 等）。
//!
//! 宿主只负责发请求（`bili_api::audio`）、开播放器、存「播放顺序」设置。
//! 音质偏好（Wi-Fi / 蜂窝两档）在 `bili_core::prefs::audio_quality`，分享链接
//! 与文案在 `bili_core::share_link::audio`。

use crate::audio::{AudioDetail, AudioPlayItem, AudioPlaylist};
use crate::play_queue::PlayRepeat;

/// 视频稿件的音频（基线 `itemType == 1`）；其余（如 3）是音频区稿件。
pub const ITEM_TYPE_UGC: i32 = 1;

/// 音频页「播放顺序」的默认值（基线 `Pref.audioPlayMode` 没存过时是
/// `listOrder`，与视频页默认「播完暂停」不同）。
pub const DEFAULT_AUDIO_REPEAT: PlayRepeat = PlayRepeat::ListOrder;

/// 列表来源（`bilibili.app.listener.v1.PlaylistSource`，值即协议枚举值）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AudioPlaylistSource {
    #[default]
    Default = 0,
    MemSpace = 1,
    AudioCollection = 2,
    AudioCard = 3,
    UserFavourite = 4,
    UpArchive = 5,
    AudioCache = 6,
    PickCard = 7,
    MediaList = 8,
}

impl AudioPlaylistSource {
    #[must_use]
    pub fn code(self) -> i32 {
        self as i32
    }

    /// 协议枚举值 → 来源；认不出为 `None`。
    #[must_use]
    pub fn from_code(code: i32) -> Option<Self> {
        Some(match code {
            0 => Self::Default,
            1 => Self::MemSpace,
            2 => Self::AudioCollection,
            3 => Self::AudioCard,
            4 => Self::UserFavourite,
            5 => Self::UpArchive,
            6 => Self::AudioCache,
            7 => Self::PickCard,
            8 => Self::MediaList,
            _ => return None,
        })
    }
}

/// 列表排序（`bilibili.app.listener.v1.ListOrder`，值即协议枚举值）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AudioListOrder {
    NoOrder = 0,
    /// 基线默认。
    #[default]
    OrderNormal = 1,
    OrderReverse = 2,
    OrderRandom = 3,
}

impl AudioListOrder {
    /// 排序菜单里的顺序（基线 `AudioListOrder.values`）。
    pub const ALL: [Self; 4] = [
        Self::NoOrder,
        Self::OrderNormal,
        Self::OrderReverse,
        Self::OrderRandom,
    ];

    #[must_use]
    pub fn code(self) -> i32 {
        self as i32
    }

    /// 菜单下标 → 排序；越界为 `None`。
    #[must_use]
    pub fn from_index(i: usize) -> Option<Self> {
        Self::ALL.get(i).copied()
    }

    /// 在 [`Self::ALL`] 里的下标。
    #[must_use]
    pub fn index(self) -> usize {
        Self::ALL.iter().position(|o| *o == self).unwrap_or(0)
    }
}

/// 音频页「播放设置」里可选的播放顺序（基线 `PlayRepeat.values.take(4)`，
/// 没有「自动连播」）。
pub const AUDIO_REPEAT_MODES: [PlayRepeat; 4] = [
    PlayRepeat::Pause,
    PlayRepeat::ListOrder,
    PlayRepeat::SingleCycle,
    PlayRepeat::ListCycle,
];

/// 倍速滑块的范围与步长（基线 `Slider(min: 0.5, max: 2.0, divisions: 15)`）。
pub const AUDIO_SPEED_MIN: f64 = 0.5;
pub const AUDIO_SPEED_MAX: f64 = 2.0;
pub const AUDIO_SPEED_STEP: f64 = 0.1;

/// 拖倍速滑块时的取值：落在范围内、按步长取整到一位小数（基线
/// `value.toPrecision(1)`）。每次打开音频页从 1 倍开始，不记住。
#[must_use]
pub fn snap_audio_speed(value: f64) -> f64 {
    if !value.is_finite() {
        return 1.0;
    }
    let v = value.clamp(AUDIO_SPEED_MIN, AUDIO_SPEED_MAX);
    (v / AUDIO_SPEED_STEP).round() * AUDIO_SPEED_STEP
}

/// 打开音频页时带的参数（基线 `Get.arguments`）。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AudioOpenArgs {
    pub oid: i64,
    /// 列表 id；没有时用 `oid`。
    pub id: Option<i64>,
    /// 没有时用 `[oid]`。
    pub sub_id: Option<Vec<i64>>,
    pub item_type: i32,
    pub source: AudioPlaylistSource,
    pub extra_id: Option<i64>,
    /// 从视频页进来时带的、已经取好的音频地址。
    pub audio_url: Option<String>,
}

/// 起播方式。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AudioStart {
    /// 直接播视频页带来的地址，不取流。基线此时用 PC 浏览器 UA、Referer 为
    /// 站点首页、音量沿用视频页的（这些属于平台调用，由宿主带上）。
    Direct { url: String },
    /// 按音质偏好取流（`bili_api::audio::play_url`）。
    FetchPlayUrl,
}

/// 拉列表的哪一页。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AudioPageLoad {
    /// 以当前条目为锚点重拉（首次进入、切换排序）。
    Init,
    /// 往前翻一页。
    Prev,
    /// 往后翻一页。
    Next,
}

/// 拉列表的请求参数（宿主转成 `bili_api::audio::AudioPlaylistRequest`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioPlaylistQuery {
    pub id: i64,
    /// 只有 [`AudioPageLoad::Init`] 带锚点。
    pub anchor: Option<AudioPlayItem>,
    /// 只有 [`AudioPageLoad::Init`] 带来源。
    pub source: Option<AudioPlaylistSource>,
    /// 每一页都带。
    pub extra_id: Option<i64>,
    /// 翻页游标；[`AudioPageLoad::Init`] 为 `None`。
    pub next: Option<String>,
    pub order: AudioListOrder,
}

/// 一次切换：宿主拿 `item` 去取流，成功后再按 `index` 刷新页面上的条目信息。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioSwitch {
    /// 要取流的条目（已写进 [`AudioQueue::current`]）。
    pub item: AudioPlayItem,
    /// 切到了列表第几项；切的是同一条目的下一分 P 时为 `None`（基线不刷新
    /// 点赞数等条目信息）。
    pub index: Option<usize>,
    /// 切到了已加载列表的最后一项且还有下一页：宿主该同时拉
    /// [`AudioPageLoad::Next`]。
    pub load_next: bool,
}

/// 播完之后怎么办。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AudioCompletion {
    /// 什么也不做。
    Stay,
    /// 从头重播当前这条。
    Replay,
    /// 切到别的条目 / 分 P。
    Switch(AudioSwitch),
}

/// 音频页的列表与当前条目状态。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioQueue {
    id: i64,
    current: AudioPlayItem,
    /// 基线 `late final bool isUgc = itemType == 1`：第一次读取时定死，之后切到
    /// 别的类型也不变。第一次读取总在切换之前（起播时查空降片段），所以等价于
    /// 打开页面时的类型。收藏、评论、转发、分享都按它走，刻意不随当前条目变。
    is_ugc: bool,
    source: AudioPlaylistSource,
    extra_id: Option<i64>,
    order: AudioListOrder,
    /// 已加载的列表；`index` 为 `Some` 当且仅当首次定位成功、列表可用。
    items: Vec<AudioDetail>,
    index: Option<usize>,
    prev: Option<String>,
    next: Option<String>,
}

impl AudioQueue {
    /// 按打开参数建状态，并给出起播方式。宿主随后应拉
    /// [`AudioPageLoad::Init`]，与起播并行。
    #[must_use]
    pub fn open(args: AudioOpenArgs) -> (Self, AudioStart) {
        let sub_id = args.sub_id.unwrap_or_else(|| vec![args.oid]);
        let queue = Self {
            id: args.id.unwrap_or(args.oid),
            current: AudioPlayItem {
                item_type: args.item_type,
                oid: args.oid,
                sub_id,
            },
            is_ugc: args.item_type == ITEM_TYPE_UGC,
            source: args.source,
            extra_id: args.extra_id,
            order: AudioListOrder::default(),
            items: Vec::new(),
            index: None,
            prev: None,
            next: None,
        };
        let start = match args.audio_url {
            Some(url) => AudioStart::Direct { url },
            None => AudioStart::FetchPlayUrl,
        };
        (queue, start)
    }

    /// 正在播（或正要取流）的条目。
    #[must_use]
    pub fn current(&self) -> &AudioPlayItem {
        &self.current
    }

    #[must_use]
    pub fn is_ugc(&self) -> bool {
        self.is_ugc
    }

    #[must_use]
    pub fn order(&self) -> AudioListOrder {
        self.order
    }

    /// 已加载的列表（首次定位成功前为空）。
    #[must_use]
    pub fn items(&self) -> &[AudioDetail] {
        if self.index.is_some() {
            &self.items
        } else {
            &[]
        }
    }

    /// 当前条目在列表里的下标。
    #[must_use]
    pub fn index(&self) -> Option<usize> {
        self.index
    }

    /// 前面没有更多了（基线 `reachStart`，列表顶部不再显示「加载更多」）。
    #[must_use]
    pub fn reach_start(&self) -> bool {
        self.prev.is_none()
    }

    /// 后面没有更多了。
    #[must_use]
    pub fn reach_end(&self) -> bool {
        self.next.is_none()
    }

    /// 拉某一页的请求参数。往前 / 往后已经到头时为 `None`（基线
    /// `loadPrev` / `loadNext` 直接返回）。
    #[must_use]
    pub fn query(&self, load: AudioPageLoad) -> Option<AudioPlaylistQuery> {
        let (anchor, source, next) = match load {
            AudioPageLoad::Init => (Some(self.current.clone()), Some(self.source), None),
            AudioPageLoad::Prev => (None, None, Some(self.prev.clone()?)),
            AudioPageLoad::Next => (None, None, Some(self.next.clone()?)),
        };
        Some(AudioPlaylistQuery {
            id: self.id,
            anchor,
            source,
            extra_id: self.extra_id,
            next,
            order: self.order,
        })
    }

    /// 收下一页的结果。返回列表或当前条目是否有变化（宿主据此重绘列表）。
    ///
    /// - `Init`：在新列表里找当前 oid；找不到时**保留**旧列表与下标，只更新
    ///   游标（基线如此，切排序后当前条目不在第一页时列表不变）。
    /// - `Prev`：插到前面，当前下标后移同样条数。
    /// - `Next`：接到后面。
    ///
    /// 请求失败时宿主不调用本方法（基线只弹提示，状态不变）。
    pub fn apply(&mut self, load: AudioPageLoad, page: AudioPlaylist) -> bool {
        let cursor = |reach: bool, value: String| (!reach).then_some(value);
        match load {
            AudioPageLoad::Init => {
                self.prev = cursor(page.reach_start, page.prev);
                self.next = cursor(page.reach_end, page.next);
                let oid = self.current.oid;
                match page.list.iter().position(|e| e.item.oid == oid) {
                    Some(i) => {
                        self.index = Some(i);
                        self.items = page.list;
                        true
                    }
                    None => false,
                }
            }
            AudioPageLoad::Prev => {
                self.prev = cursor(page.reach_start, page.prev);
                let Some(index) = self.index.as_mut() else {
                    return false;
                };
                if page.list.is_empty() {
                    return false;
                }
                *index += page.list.len();
                self.items.splice(0..0, page.list);
                true
            }
            AudioPageLoad::Next => {
                self.next = cursor(page.reach_end, page.next);
                if self.index.is_none() || page.list.is_empty() {
                    return false;
                }
                self.items.extend(page.list);
                true
            }
        }
    }

    /// 切换排序。返回 `true` 时宿主要重拉 [`AudioPageLoad::Init`]。
    pub fn set_order(&mut self, order: AudioListOrder) -> bool {
        if self.order == order {
            return false;
        }
        self.order = order;
        true
    }

    /// 上一首。`player_ready` 是播放器是否已建好（基线没建好时不切）。
    pub fn play_prev(&mut self, player_ready: bool) -> Option<AudioSwitch> {
        if !player_ready {
            return None;
        }
        let prev = self.index?.checked_sub(1)?;
        self.play_index(prev, None)
    }

    /// 下一首：先试同一条目的下一分 P，到最后一 P 才进列表里的下一项。
    ///
    /// 用户点「下一首」与播完自动切一样先切分 P。基线只有自动续播才这样，
    /// 手点会把多 P 稿件中间的分 P 跳过去；上游 `b2d4b70ca` 统一成先切分 P
    /// （#1003）。
    pub fn play_next(&mut self, player_ready: bool) -> Option<AudioSwitch> {
        if let Some(switch) = self.next_part() {
            return Some(switch);
        }
        if !player_ready {
            return None;
        }
        let next = self.index? + 1;
        if next >= self.items.len() {
            return None;
        }
        let load_next = next == self.items.len() - 1 && self.next.is_some();
        let mut switch = self.play_index(next, None)?;
        switch.load_next = load_next;
        Some(switch)
    }

    /// 同一条目的下一分 P。基线这一支不看播放器是否就绪、不改列表下标，
    /// 条目信息来自页面上正显示的那一项（即列表里的当前项）。
    fn next_part(&mut self) -> Option<AudioSwitch> {
        let parts = &self.items.get(self.index?)?.parts;
        if parts.len() <= 1 {
            return None;
        }
        let sub_id = self.current.sub_id.first().copied();
        let next = parts.iter().position(|p| Some(p.sub_id) == sub_id)? + 1;
        let part = parts.get(next)?;
        self.current.oid = part.oid;
        self.current.sub_id = vec![part.sub_id];
        Some(AudioSwitch {
            item: self.current.clone(),
            index: None,
            load_next: false,
        })
    }

    /// 点选列表第 `index` 项；`sub_id` 指定分 P（点了某一分 P 时）。
    ///
    /// 点的就是当前项且没指定分 P 时不动。没指定分 P 时用条目自带的 subId，
    /// 没有就用第一分 P 的。
    pub fn play_index(&mut self, index: usize, sub_id: Option<Vec<i64>>) -> Option<AudioSwitch> {
        if Some(index) == self.index && sub_id.is_none() {
            return None;
        }
        let detail = self.items().get(index)?;
        let sub_id = sub_id.unwrap_or_else(|| {
            if detail.item.sub_id.is_empty() {
                detail
                    .parts
                    .first()
                    .map(|p| vec![p.sub_id])
                    .unwrap_or_default()
            } else {
                detail.item.sub_id.clone()
            }
        });
        self.current = AudioPlayItem {
            item_type: detail.item.item_type,
            oid: detail.item.oid,
            sub_id,
        };
        self.index = Some(index);
        Some(AudioSwitch {
            item: self.current.clone(),
            index: Some(index),
            load_next: false,
        })
    }

    /// 播完之后按「播放顺序」决定（基线 `stream.completed`）。定时关闭在等
    /// 「播完再停」时由宿主先处理，不调用本方法。
    pub fn on_completed(&mut self, repeat: PlayRepeat, player_ready: bool) -> AudioCompletion {
        match repeat {
            PlayRepeat::Pause | PlayRepeat::AutoPlayRelated => AudioCompletion::Stay,
            PlayRepeat::SingleCycle => AudioCompletion::Replay,
            PlayRepeat::ListOrder => self
                .play_next(player_ready)
                .map_or(AudioCompletion::Stay, AudioCompletion::Switch),
            PlayRepeat::ListCycle => {
                if let Some(switch) = self.play_next(player_ready) {
                    return AudioCompletion::Switch(switch);
                }
                if self.index.is_some_and(|i| i != 0)
                    && let Some(switch) = self.play_index(0, None)
                {
                    return AudioCompletion::Switch(switch);
                }
                AudioCompletion::Replay
            }
        }
    }

    /// 播放列表里点了第 `index` 项的「×」：从已加载的列表里拿掉（只改本地，
    /// 不发请求）。当前项没有「×」，返回 `false`；拿掉的在当前项前面时当前
    /// 下标跟着前移（基线 `_showPlaylist` 的 `playlist.removeAt`）。
    pub fn remove(&mut self, index: usize) -> bool {
        let Some(current) = self.index else {
            return false;
        };
        if index == current || index >= self.items.len() {
            return false;
        }
        self.items.remove(index);
        if index < current {
            self.index = Some(current - 1);
        }
        true
    }

    /// 收藏用的 `(rid, type)`：视频音频 2，音频区稿件 12。
    #[must_use]
    pub fn fav_rid_type(&self) -> (i64, i32) {
        (self.current.oid, if self.is_ugc { 2 } else { 12 })
    }

    /// 评论区类型：视频 1，音频 14。
    #[must_use]
    pub fn reply_type(&self) -> i32 {
        if self.is_ugc { 1 } else { 14 }
    }

    /// 「分享至动态」的动态类型：视频 8，音频 256。
    #[must_use]
    pub fn repost_dyn_type(&self) -> i32 {
        if self.is_ugc { 8 } else { 256 }
    }

    /// 查空降片段用的 `(aid, cid)`：只有视频音频才查，cid 取当前第一个
    /// subId（没有时不查）。是否启用空降助手由宿主判断。
    #[must_use]
    pub fn sponsor_target(&self) -> Option<(i64, i64)> {
        if !self.is_ugc {
            return None;
        }
        Some((self.current.oid, *self.current.sub_id.first()?))
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use crate::audio::{AudioArchive, AudioOwner, AudioPart, AudioStat};

    fn detail(oid: i64, sub_id: Vec<i64>, parts: &[(i64, i64)]) -> AudioDetail {
        AudioDetail {
            item: AudioPlayItem {
                item_type: 1,
                oid,
                sub_id,
            },
            arc: AudioArchive {
                title: String::new(),
                cover: String::new(),
                desc: String::new(),
                duration: 0,
                publish: 0,
                displayed_oid: String::new(),
                copyright: 1,
            },
            parts: parts
                .iter()
                .map(|(oid, sub_id)| AudioPart {
                    oid: *oid,
                    sub_id: *sub_id,
                    title: String::new(),
                })
                .collect(),
            owner: AudioOwner {
                mid: 0,
                name: String::new(),
                avatar: String::new(),
                has_name: false,
                has_avatar: false,
            },
            stat: AudioStat {
                like: 0,
                coin: 0,
                favourite: 0,
                reply: 0,
                share: 0,
                view: 0,
                has_like: false,
                has_coin: false,
                has_fav: false,
            },
            associated_item: AudioPlayItem {
                item_type: 0,
                oid: 0,
                sub_id: vec![],
            },
            has_associated_oid: false,
            has_desc: false,
        }
    }

    fn page(list: Vec<AudioDetail>, prev: Option<&str>, next: Option<&str>) -> AudioPlaylist {
        AudioPlaylist {
            reach_start: prev.is_none(),
            reach_end: next.is_none(),
            prev: prev.unwrap_or("ignored").into(),
            next: next.unwrap_or("ignored").into(),
            list,
        }
    }

    fn open(oid: i64) -> AudioQueue {
        AudioQueue::open(AudioOpenArgs {
            oid,
            item_type: 1,
            ..Default::default()
        })
        .0
    }

    /// 列表 [10, 20, 30]，当前 20。
    fn loaded() -> AudioQueue {
        let mut q = open(20);
        let list = vec![
            detail(10, vec![11], &[]),
            detail(20, vec![21], &[]),
            detail(30, vec![], &[(30, 31), (30, 32)]),
        ];
        assert!(q.apply(AudioPageLoad::Init, page(list, Some("p1"), Some("n1"))));
        q
    }

    #[test]
    fn open_defaults_follow_the_baseline() {
        let (q, start) = AudioQueue::open(AudioOpenArgs {
            oid: 5,
            item_type: 3,
            ..Default::default()
        });
        assert_eq!(start, AudioStart::FetchPlayUrl);
        let init = q.query(AudioPageLoad::Init).expect("init 总能拉");
        assert_eq!(init.id, 5);
        assert_eq!(
            init.anchor,
            Some(AudioPlayItem {
                item_type: 3,
                oid: 5,
                sub_id: vec![5],
            })
        );
        assert_eq!(init.source, Some(AudioPlaylistSource::Default));
        assert_eq!(init.order, AudioListOrder::OrderNormal);
        assert!(init.next.is_none());
        assert!(!q.is_ugc());
        assert_eq!(q.fav_rid_type(), (5, 12));
        assert_eq!(q.reply_type(), 14);
        assert_eq!(q.repost_dyn_type(), 256);
        assert_eq!(q.sponsor_target(), None);
    }

    #[test]
    fn audio_url_plays_directly() {
        let (q, start) = AudioQueue::open(AudioOpenArgs {
            oid: 7,
            id: Some(99),
            sub_id: Some(vec![8]),
            item_type: 1,
            extra_id: Some(4),
            audio_url: Some("https://a.invalid/x.m4s".into()),
            ..Default::default()
        });
        assert_eq!(
            start,
            AudioStart::Direct {
                url: "https://a.invalid/x.m4s".into()
            }
        );
        assert_eq!(q.fav_rid_type(), (7, 2));
        assert_eq!(q.sponsor_target(), Some((7, 8)));
        let init = q.query(AudioPageLoad::Init).expect("init");
        assert_eq!((init.id, init.extra_id), (99, Some(4)));
    }

    #[test]
    fn paging_cursors_and_index_shift() {
        let mut q = loaded();
        assert_eq!(q.index(), Some(1));
        assert!(!q.reach_start() && !q.reach_end());

        let prev = q.query(AudioPageLoad::Prev).expect("还有上一页");
        assert_eq!(prev.next.as_deref(), Some("p1"));
        assert!(prev.anchor.is_none() && prev.source.is_none());
        assert!(q.apply(
            AudioPageLoad::Prev,
            page(
                vec![detail(1, vec![], &[]), detail(2, vec![], &[])],
                None,
                Some("x")
            ),
        ));
        assert_eq!(q.index(), Some(3));
        assert_eq!(q.items()[3].item.oid, 20);
        assert!(q.reach_start());
        assert!(q.query(AudioPageLoad::Prev).is_none());
        // 往前翻页只动 prev 游标。
        assert_eq!(
            q.query(AudioPageLoad::Next).and_then(|x| x.next).as_deref(),
            Some("n1")
        );

        assert!(q.apply(
            AudioPageLoad::Next,
            page(vec![detail(40, vec![], &[])], Some("y"), None),
        ));
        assert_eq!(q.items().len(), 6);
        assert!(q.reach_end());
        assert!(q.query(AudioPageLoad::Next).is_none());
    }

    #[test]
    fn init_without_current_keeps_old_list() {
        let mut q = loaded();
        assert!(q.set_order(AudioListOrder::OrderReverse));
        assert!(!q.set_order(AudioListOrder::OrderReverse));
        let init = q.query(AudioPageLoad::Init).expect("init");
        assert_eq!(init.order, AudioListOrder::OrderReverse);
        assert!(!q.apply(
            AudioPageLoad::Init,
            page(vec![detail(99, vec![], &[])], None, None),
        ));
        assert_eq!(q.index(), Some(1));
        assert_eq!(q.items().len(), 3);
        // 游标照样更新。
        assert!(q.reach_start() && q.reach_end());
    }

    #[test]
    fn pages_before_first_locate_are_dropped() {
        let mut q = open(1);
        assert!(!q.apply(
            AudioPageLoad::Init,
            page(vec![detail(2, vec![], &[])], Some("p"), Some("n"))
        ));
        assert!(q.items().is_empty());
        assert!(!q.apply(
            AudioPageLoad::Next,
            page(vec![detail(3, vec![], &[])], None, None)
        ));
        assert!(q.items().is_empty());
        assert!(q.play_next(true).is_none());
        assert!(q.play_prev(true).is_none());
    }

    #[test]
    fn prev_and_next_switch_items() {
        let mut q = loaded();
        assert!(q.play_prev(false).is_none(), "播放器没建好不切");
        let s = q.play_prev(true).expect("有上一首");
        assert_eq!(s.index, Some(0));
        assert_eq!(s.item.sub_id, vec![11]);
        assert!(q.play_prev(true).is_none(), "已是第一项");

        let s = q.play_next(true).expect("下一首");
        assert_eq!((s.index, s.load_next), (Some(1), false));
        // 切到最后一项、还有下一页：预取。
        let s = q.play_next(true).expect("下一首");
        assert_eq!((s.index, s.load_next), (Some(2), true));
        // 条目没有 subId 时用第一分 P。
        assert_eq!(s.item.sub_id, vec![31]);
        // 最后一项有两分 P：手点「下一首」也先切分 P（#1003）。
        let s = q.play_next(true).expect("下一分 P");
        assert_eq!((s.index, s.item.sub_id.clone()), (None, vec![32]));
        assert!(q.play_next(true).is_none(), "已是最后一项的最后一分 P");
    }

    #[test]
    fn next_part_comes_before_next_item() {
        let mut q = loaded();
        q.play_index(2, None).expect("点选第三项");
        let s = q.play_next(false).expect("下一分 P 不看播放器");
        assert_eq!(s.index, None);
        assert_eq!(s.item.sub_id, vec![32]);
        assert_eq!(q.index(), Some(2));
        // 已是最后一分 P：退回下一首，但已到列表末尾。
        assert!(q.play_next(true).is_none());
    }

    #[test]
    fn play_index_rules() {
        let mut q = loaded();
        assert!(q.play_index(1, None).is_none(), "点当前项不动");
        let s = q.play_index(1, Some(vec![77])).expect("指定分 P 时照切");
        assert_eq!(s.item.sub_id, vec![77]);
        assert!(q.play_index(9, None).is_none(), "越界");
    }

    #[test]
    fn completion_follows_repeat_mode() {
        let mut q = loaded();
        assert_eq!(
            q.on_completed(PlayRepeat::Pause, true),
            AudioCompletion::Stay
        );
        assert_eq!(
            q.on_completed(PlayRepeat::AutoPlayRelated, true),
            AudioCompletion::Stay
        );
        assert_eq!(
            q.on_completed(PlayRepeat::SingleCycle, true),
            AudioCompletion::Replay
        );
        assert!(matches!(
            q.on_completed(PlayRepeat::ListOrder, true),
            AudioCompletion::Switch(AudioSwitch { index: Some(2), .. })
        ));
        // 第三项有两分 P，当前是第一分 P。
        assert!(matches!(
            q.on_completed(PlayRepeat::ListOrder, true),
            AudioCompletion::Switch(AudioSwitch { index: None, .. })
        ));
        assert_eq!(
            q.on_completed(PlayRepeat::ListOrder, true),
            AudioCompletion::Stay
        );
        // 列表循环：到头回第一项。
        assert!(matches!(
            q.on_completed(PlayRepeat::ListCycle, true),
            AudioCompletion::Switch(AudioSwitch { index: Some(0), .. })
        ));
        // 只有一项时重播。
        let mut single = open(1);
        single.apply(
            AudioPageLoad::Init,
            page(vec![detail(1, vec![], &[])], None, None),
        );
        assert_eq!(
            single.on_completed(PlayRepeat::ListCycle, true),
            AudioCompletion::Replay
        );
    }

    #[test]
    fn is_ugc_is_fixed_at_open() {
        let mut q = open(20);
        let mut other = detail(30, vec![31], &[]);
        other.item.item_type = 3;
        q.apply(
            AudioPageLoad::Init,
            page(vec![detail(20, vec![21], &[]), other], None, None),
        );
        let s = q.play_next(true).expect("下一首");
        assert_eq!(s.item.item_type, 3);
        assert!(q.is_ugc());
        assert_eq!(q.fav_rid_type(), (30, 2));
    }

    #[test]
    fn remove_shifts_the_current_index() {
        let mut q = loaded();
        assert!(!q.remove(1), "当前项不能删");
        assert!(!q.remove(9));
        assert!(q.remove(0));
        assert_eq!(q.index(), Some(0));
        assert_eq!(q.items().len(), 2);
        assert!(q.remove(1));
        assert_eq!(q.index(), Some(0));
        assert_eq!(q.items()[0].item.oid, 20);
        assert!(!open(5).remove(0), "没定位到当前项时没有列表");
    }

    #[test]
    fn order_menu_and_speed_follow_the_baseline() {
        assert_eq!(AudioListOrder::ALL.len(), 4);
        assert_eq!(
            AudioListOrder::from_index(2),
            Some(AudioListOrder::OrderReverse)
        );
        assert_eq!(AudioListOrder::from_index(4), None);
        assert_eq!(AudioListOrder::default().index(), 1);
        assert_eq!(AUDIO_REPEAT_MODES.len(), 4);
        assert!(!AUDIO_REPEAT_MODES.contains(&PlayRepeat::AutoPlayRelated));
        assert!((snap_audio_speed(1.26) - 1.3).abs() < 1e-9);
        assert!((snap_audio_speed(0.1) - 0.5).abs() < 1e-9);
        assert!((snap_audio_speed(9.0) - 2.0).abs() < 1e-9);
        assert!((snap_audio_speed(f64::NAN) - 1.0).abs() < 1e-9);
    }

    #[test]
    fn source_codes_round_trip() {
        for code in 0..=8 {
            let source = AudioPlaylistSource::from_code(code).expect("认得");
            assert_eq!(source.code(), code);
        }
        assert_eq!(AudioPlaylistSource::from_code(9), None);
    }

    #[test]
    fn default_repeat_is_list_order() {
        assert_eq!(DEFAULT_AUDIO_REPEAT, PlayRepeat::ListOrder);
    }
}
