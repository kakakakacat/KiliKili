//! 「保存为图片」分享卡片的链接与文案（#659，基线 `v0.1.0:lib/pages/save_panel/view.dart`）。
//!
//! 卡片底部的二维码链接、「识别二维码，观看视频」这类提示语、保存的文件名、
//! 「保存评论链」挑哪几条、截图后裁哪一块，要各宿主一致，放在这里（AGENTS.md §2）。
//! 卡片排版、出图、保存到相册 / 系统分享是宿主的活。出图方式按 #659 选定的
//! A：宿主把卡片摆在窗口里、截整窗再按卡片几何裁出来（[`crop_rect`]）。
//!
//! 与基线的一处有意差异：基线在音乐详情页里把 `enterUri=<编码后的链接>` 整段
//! 再交给 `_reply2Uri`，后者又加一次 `enterUri=`，拼出 `enterUri=enterUri=…`
//! （基线注释也说官方客户端解析不了）。这里只加一次前缀。

/// 评论链接里要用到的评论字段（基线 `ReplyEntity`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReplyRef {
    /// 评论区类型（1 视频、11/12/17 动态类……）。
    pub kind: i64,
    /// 评论区对象 id。
    pub oid: i64,
    /// 这条评论的 id。
    pub id: i64,
    /// 根评论 id；本身是根评论时为 0。
    pub root: i64,
}

impl ReplyRef {
    fn has_root(&self) -> bool {
        self.root != 0
    }

    fn root_id(&self) -> i64 {
        if self.has_root() { self.root } else { self.id }
    }
}

/// 打开「保存评论」时所在的页面（基线按 `Get.currentRoute` 分支）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReplyPlace<'a> {
    /// 普通稿件详情页。`part_index` 是当前分 P 的下标（从 0 数，找不到为
    /// `None`）。
    Ugc { part_index: Option<usize> },
    /// 番剧 / 课程详情页，`ep_id` 是当前集。
    Pgc { ep_id: i64 },
    /// 动态详情页。`dyn_uri` 是这条动态的 [`dyn_target`] 链接（拿不到动态时
    /// 为 `None`）。
    DynamicDetail { dyn_uri: Option<&'a str> },
    /// 单独打开的评论区页面（基线 `/Scaffold`）。`oid` 是页面参数里的对象 id
    /// （没有时用评论自己的 `oid`），`enter_uri` 是页面参数里的来源链接。
    ReplyPage {
        oid: Option<i64>,
        enter_uri: Option<&'a str>,
    },
    /// 专栏（opus）页面，`id` 是页面 id。
    Article { id: &'a str },
    /// 音乐详情页，`share_url` 是这首歌的分享链接。
    Music { share_url: Option<&'a str> },
    /// 其它页面。
    Other,
}

/// 视频评论的网页链接（基线 `comment_on=1&comment_root_id=…`）。
fn video_comment_url(oid: i64, reply: &ReplyRef) -> String {
    let mut url = format!(
        "https://www.bilibili.com/video/av{oid}?comment_on=1&comment_root_id={}",
        reply.root_id()
    );
    if reply.has_root() {
        url.push_str(&format!("&comment_secondary_id={}", reply.id));
    }
    url
}

/// 基线 `_reply2Uri`：`bilibili://comment/detail/<kind>/<oid>/<根>/`，子评论
/// 带 `anchor=`，有来源时带 `enterUri=`（原样，不再编码）。
fn comment_detail_uri(reply: &ReplyRef, enter_uri: Option<&str>) -> String {
    let mut uri = format!(
        "bilibili://comment/detail/{}/{}/{}/",
        reply.kind,
        reply.oid,
        reply.root_id()
    );
    let mut params = Vec::new();
    if reply.has_root() {
        params.push(format!("anchor={}", reply.id));
    }
    if let Some(e) = enter_uri {
        params.push(format!("enterUri={e}"));
    }
    if !params.is_empty() {
        uri.push('?');
        uri.push_str(&params.join("&"));
    }
    uri
}

/// 「保存评论」卡片二维码里的链接。
pub fn reply_uri(reply: &ReplyRef, place: &ReplyPlace<'_>) -> String {
    match *place {
        ReplyPlace::Ugc { part_index } => {
            let mut url = video_comment_url(reply.oid, reply);
            if let Some(i) = part_index.filter(|i| *i > 0) {
                url.push_str(&format!("&p={}", i + 1));
            }
            url
        }
        ReplyPlace::Pgc { ep_id } => {
            let enter = format!("bilibili://pgc/season/ep/{ep_id}");
            comment_detail_uri(reply, Some(&enter))
        }
        ReplyPlace::DynamicDetail { dyn_uri } => {
            if reply.kind == 1 {
                video_comment_url(reply.oid, reply)
            } else {
                comment_detail_uri(reply, dyn_uri)
            }
        }
        ReplyPlace::ReplyPage { oid, enter_uri } => {
            let oid = oid.unwrap_or(reply.oid);
            if reply.kind == 1 {
                return video_comment_url(oid, reply);
            }
            // 基线这里自己拼：来源要编码；没有来源时动态类评论区补动态详情。
            let enter = match enter_uri.filter(|e| !e.is_empty()) {
                Some(e) => format!("enterUri={}", encode_component(e)),
                None if matches!(reply.kind, 11 | 12 | 17) => {
                    format!("enterUri=bilibili://following/detail/{oid}")
                }
                None => String::new(),
            };
            let anchor = if reply.has_root() {
                format!("anchor={}&", reply.id)
            } else {
                String::new()
            };
            format!(
                "bilibili://comment/detail/{}/{oid}/{}/?{anchor}{enter}",
                reply.kind,
                reply.root_id()
            )
        }
        ReplyPlace::Article { id } => {
            let enter = format!("bilibili://following/detail/{id}");
            comment_detail_uri(reply, Some(&enter))
        }
        ReplyPlace::Music { share_url } => {
            let enter = share_url.map(encode_component);
            comment_detail_uri(reply, enter.as_deref())
        }
        ReplyPlace::Other => comment_detail_uri(reply, None),
    }
}

/// 动态卡片里决定二维码去处的字段（基线 `DynamicItemModel` 的几处）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DynRef<'a> {
    /// `DYNAMIC_TYPE_*`。
    pub kind: &'a str,
    /// 动态 id（`id_str`）。
    pub id_str: &'a str,
    /// 视频动态的 `basic.comment_id_str`（即 aid）。
    pub comment_id_str: Option<&'a str>,
    /// 直播推荐的房间号。
    pub live_room_id: Option<i64>,
    /// 合集动态的 aid。
    pub ugc_season_aid: Option<i64>,
    /// 番剧动态的 epid。
    pub pgc_ep_id: Option<i64>,
    /// 番剧动态的角标文字（「番剧」「国创」……）。
    pub pgc_badge: Option<&'a str>,
    /// 收藏夹动态的收藏夹 id。
    pub medialist_id: Option<i64>,
}

/// 卡片的去处与提示语用词。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CardTarget {
    /// 二维码里的链接；拿不到必要字段时为空串（基线此时不画二维码）。
    pub uri: String,
    /// 「查看」「观看」。
    pub view_label: String,
    /// 「视频」「专栏」「动态」「评论」……，也用于文件名。
    pub item_label: String,
}

/// 「保存动态」卡片的去处（基线 `_parseDyn`）。
pub fn dyn_target(d: &DynRef<'_>) -> CardTarget {
    let watch = |item: &str, uri: Option<String>| CardTarget {
        uri: uri.unwrap_or_default(),
        view_label: "观看".to_owned(),
        item_label: item.to_owned(),
    };
    let view = |item: &str, uri: Option<String>| CardTarget {
        uri: uri.unwrap_or_default(),
        view_label: "查看".to_owned(),
        item_label: item.to_owned(),
    };
    match d.kind {
        "DYNAMIC_TYPE_AV" => watch(
            "视频",
            d.comment_id_str.map(|a| format!("bilibili://video/{a}")),
        ),
        "DYNAMIC_TYPE_ARTICLE" => view(
            "专栏",
            Some(format!("bilibili://following/detail/{}", d.id_str)),
        ),
        "DYNAMIC_TYPE_LIVE_RCMD" => watch(
            "直播",
            d.live_room_id.map(|r| format!("bilibili://live/{r}")),
        ),
        "DYNAMIC_TYPE_UGC_SEASON" => watch(
            "合集",
            d.ugc_season_aid.map(|a| format!("bilibili://video/{a}")),
        ),
        "DYNAMIC_TYPE_PGC" | "DYNAMIC_TYPE_PGC_UNION" => watch(
            d.pgc_badge.filter(|b| !b.is_empty()).unwrap_or("番剧"),
            d.pgc_ep_id.map(|e| format!("bilibili://pgc/season/ep/{e}")),
        ),
        "DYNAMIC_TYPE_MEDIALIST" => view(
            "收藏夹",
            d.medialist_id
                .map(|m| format!("bilibili://medialist/detail/{m}")),
        ),
        _ => view(
            "动态",
            Some(format!("bilibili://following/detail/{}", d.id_str)),
        ),
    }
}

/// 「保存评论」卡片的去处：提示语固定为「查看评论」。
pub fn reply_target(reply: &ReplyRef, place: &ReplyPlace<'_>) -> CardTarget {
    CardTarget {
        uri: reply_uri(reply, place),
        view_label: "查看".to_owned(),
        item_label: "评论".to_owned(),
    }
}

/// 二维码旁的提示语：「识别二维码，观看视频」。
pub fn qr_caption(target: &CardTarget) -> String {
    format!("识别二维码，{}{}", target.view_label, target.item_label)
}

/// 保存的文件名（不含扩展名）：`KiliKili_评论_20261206153000`。`stamp` 是
/// 本地时间 `yyyyMMddHHmmss`，由宿主按本地时区给出。
pub fn file_stem(item_label: &str, stamp: &str) -> String {
    format!("KiliKili_{item_label}_{stamp}")
}

/// 直播醒目留言「保存为图片」的文件名（不含扩展名，基线
/// `Bili_SuperChat_<房间号>_<昵称>_￥<价格>_<id>`）。昵称里不能进文件名的字符
/// 换成 `_`（基线没处理，Windows 上会存失败）。
pub fn superchat_file_stem(room_id: i64, uname: &str, price: i64, id: i64) -> String {
    format!(
        "Bili_SuperChat_{room_id}_{}_￥{price}_{id}",
        sanitize_file_name(uname)
    )
}

/// 把 Windows / Unix 文件名里不允许的字符（`\ / : * ? " < > |` 与控制字符）
/// 换成 `_`。
pub fn sanitize_file_name(s: &str) -> String {
    s.chars()
        .map(|c| {
            if c.is_control() || matches!(c, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|') {
                '_'
            } else {
                c
            }
        })
        .collect()
}

/// 「保存评论链」里的一条：楼中楼列表的第几行，或楼主。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChainItem {
    /// 楼中楼列表的第 n 行。
    Row(usize),
    /// 楼中楼页顶部的楼主。
    FirstFloor,
}

/// 基线 `getParentChain`：从楼中楼第 `index` 条起往前找它回复的那条、再找那条
/// 回复的……，最后补上楼主（已经在链里就不补），自上而下返回。`rows` 是楼中楼
/// 列表每条的 `(id, parent)`；`first_floor` 是楼主的 id。`index` 越界时返回空。
pub fn parent_chain(rows: &[(i64, i64)], index: usize, first_floor: Option<i64>) -> Vec<ChainItem> {
    let Some(&(id, mut parent)) = rows.get(index) else {
        return Vec::new();
    };
    let mut chain = vec![ChainItem::Row(index)];
    let mut last = id;
    for (i, &(rid, rparent)) in rows[..index].iter().enumerate().rev() {
        if rid == parent {
            chain.push(ChainItem::Row(i));
            last = rid;
            parent = rparent;
        }
    }
    if first_floor.is_some_and(|f| f != last) {
        chain.push(ChainItem::FirstFloor);
    }
    chain.reverse();
    chain
}

/// 评论链的第一条是根评论（`parent == 0`）时，它下面隔一道粗分隔线（基线
/// `first.parent == 0` 的分支）。
pub fn chain_has_split(first_parent: i64) -> bool {
    first_parent == 0
}

/// 截图里的一块（物理像素）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PixelRect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

/// 卡片在窗口里的逻辑坐标 → 整窗截图里要裁的那一块：按缩放比换成物理像素、
/// 四边各自取整、夹进截图范围。夹完是空的（卡片整个在窗口外、缩放比非法）
/// 返回 `None`。
pub fn crop_rect(
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    scale: f32,
    buf_width: u32,
    buf_height: u32,
) -> Option<PixelRect> {
    if !(scale.is_finite() && scale > 0.0) {
        return None;
    }
    let edge = |v: f32, max: u32| -> u32 {
        let v = (v * scale).round();
        if v.is_nan() || v <= 0.0 {
            0
        } else if v >= max as f32 {
            max
        } else {
            v as u32
        }
    };
    let (x0, x1) = (edge(x, buf_width), edge(x + width, buf_width));
    let (y0, y1) = (edge(y, buf_height), edge(y + height, buf_height));
    (x1 > x0 && y1 > y0).then_some(PixelRect {
        x: x0,
        y: y0,
        width: x1 - x0,
        height: y1 - y0,
    })
}

/// 与 JavaScript / 基线的 `encodeComponent` 相同：只保留
/// `A-Z a-z 0-9 - _ . ! ~ * ' ( )`，其余按 UTF-8 字节 `%XX`（大写）。
pub fn encode_component(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&b) {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROOT: ReplyRef = ReplyRef {
        kind: 1,
        oid: 100,
        id: 5,
        root: 0,
    };
    const CHILD: ReplyRef = ReplyRef {
        kind: 1,
        oid: 100,
        id: 6,
        root: 5,
    };

    #[test]
    fn ugc_comment_links() {
        let p = ReplyPlace::Ugc { part_index: None };
        assert_eq!(
            reply_uri(&ROOT, &p),
            "https://www.bilibili.com/video/av100?comment_on=1&comment_root_id=5"
        );
        let p = ReplyPlace::Ugc {
            part_index: Some(2),
        };
        assert_eq!(
            reply_uri(&CHILD, &p),
            "https://www.bilibili.com/video/av100?comment_on=1&comment_root_id=5&comment_secondary_id=6&p=3"
        );
        // 第一 P 不带 `p=`。
        let p = ReplyPlace::Ugc {
            part_index: Some(0),
        };
        assert!(!reply_uri(&ROOT, &p).contains("&p="));
    }

    #[test]
    fn pgc_comment_link() {
        let p = ReplyPlace::Pgc { ep_id: 42 };
        assert_eq!(
            reply_uri(&CHILD, &p),
            "bilibili://comment/detail/1/100/5/?anchor=6&enterUri=bilibili://pgc/season/ep/42"
        );
    }

    #[test]
    fn dynamic_detail_links() {
        let r = ReplyRef { kind: 11, ..ROOT };
        let p = ReplyPlace::DynamicDetail {
            dyn_uri: Some("bilibili://following/detail/9"),
        };
        assert_eq!(
            reply_uri(&r, &p),
            "bilibili://comment/detail/11/100/5/?enterUri=bilibili://following/detail/9"
        );
        let p = ReplyPlace::DynamicDetail { dyn_uri: None };
        assert_eq!(reply_uri(&r, &p), "bilibili://comment/detail/11/100/5/");
        // 视频类评论区仍给网页链接。
        assert!(reply_uri(&ROOT, &p).starts_with("https://www.bilibili.com/video/av100"));
    }

    #[test]
    fn reply_page_links() {
        let r = ReplyRef { kind: 17, ..CHILD };
        let p = ReplyPlace::ReplyPage {
            oid: Some(7),
            enter_uri: None,
        };
        assert_eq!(
            reply_uri(&r, &p),
            "bilibili://comment/detail/17/7/5/?anchor=6&enterUri=bilibili://following/detail/7"
        );
        let p = ReplyPlace::ReplyPage {
            oid: None,
            enter_uri: Some("bilibili://a b"),
        };
        assert_eq!(
            reply_uri(&r, &p),
            "bilibili://comment/detail/17/100/5/?anchor=6&enterUri=bilibili%3A%2F%2Fa%20b"
        );
        let r = ReplyRef { kind: 22, ..ROOT };
        let p = ReplyPlace::ReplyPage {
            oid: None,
            enter_uri: Some(""),
        };
        assert_eq!(reply_uri(&r, &p), "bilibili://comment/detail/22/100/5/?");
        let p = ReplyPlace::ReplyPage {
            oid: Some(8),
            enter_uri: None,
        };
        assert!(reply_uri(&ROOT, &p).starts_with("https://www.bilibili.com/video/av8?"));
    }

    #[test]
    fn article_music_other_links() {
        let r = ReplyRef { kind: 12, ..ROOT };
        assert_eq!(
            reply_uri(&r, &ReplyPlace::Article { id: "77" }),
            "bilibili://comment/detail/12/100/5/?enterUri=bilibili://following/detail/77"
        );
        assert_eq!(
            reply_uri(
                &r,
                &ReplyPlace::Music {
                    share_url: Some("https://m.bilibili.com/x?a=1")
                }
            ),
            "bilibili://comment/detail/12/100/5/?enterUri=https%3A%2F%2Fm.bilibili.com%2Fx%3Fa%3D1"
        );
        assert_eq!(
            reply_uri(&CHILD, &ReplyPlace::Other),
            "bilibili://comment/detail/1/100/5/?anchor=6"
        );
    }

    #[test]
    fn dyn_targets() {
        let av = DynRef {
            kind: "DYNAMIC_TYPE_AV",
            id_str: "1",
            comment_id_str: Some("123"),
            ..Default::default()
        };
        let t = dyn_target(&av);
        assert_eq!(t.uri, "bilibili://video/123");
        assert_eq!(qr_caption(&t), "识别二维码，观看视频");

        let pgc = DynRef {
            kind: "DYNAMIC_TYPE_PGC_UNION",
            pgc_ep_id: Some(5),
            pgc_badge: Some("国创"),
            ..Default::default()
        };
        let t = dyn_target(&pgc);
        assert_eq!(t.uri, "bilibili://pgc/season/ep/5");
        assert_eq!(t.item_label, "国创");

        let ml = DynRef {
            kind: "DYNAMIC_TYPE_MEDIALIST",
            medialist_id: Some(9),
            ..Default::default()
        };
        assert_eq!(qr_caption(&dyn_target(&ml)), "识别二维码，查看收藏夹");

        let word = DynRef {
            kind: "DYNAMIC_TYPE_WORD",
            id_str: "88",
            ..Default::default()
        };
        let t = dyn_target(&word);
        assert_eq!(t.uri, "bilibili://following/detail/88");
        assert_eq!(qr_caption(&t), "识别二维码，查看动态");

        // 缺字段：基线抛错被吞，链接为空、不画二维码。
        let live = DynRef {
            kind: "DYNAMIC_TYPE_LIVE_RCMD",
            ..Default::default()
        };
        assert_eq!(dyn_target(&live).uri, "");
    }

    #[test]
    fn reply_target_and_file_stem() {
        let t = reply_target(&ROOT, &ReplyPlace::Other);
        assert_eq!(qr_caption(&t), "识别二维码，查看评论");
        assert_eq!(
            file_stem(&t.item_label, "20261206153000"),
            "KiliKili_评论_20261206153000"
        );
    }

    #[test]
    fn parent_chain_walks_up_and_adds_first_floor() {
        // 楼主 1；2 回 1，3 回 1，4 回 2，5 回 4。
        let rows = [(2, 1), (3, 1), (4, 2), (5, 4)];
        assert_eq!(
            parent_chain(&rows, 3, Some(1)),
            vec![
                ChainItem::FirstFloor,
                ChainItem::Row(0),
                ChainItem::Row(2),
                ChainItem::Row(3)
            ]
        );
        // 直接回楼主的：楼主 + 自己。
        assert_eq!(
            parent_chain(&rows, 1, Some(1)),
            vec![ChainItem::FirstFloor, ChainItem::Row(1)]
        );
        // 楼主还没取到。
        assert_eq!(
            parent_chain(&rows, 2, None),
            vec![ChainItem::Row(0), ChainItem::Row(2)]
        );
        // 越界。
        assert!(parent_chain(&rows, 9, Some(1)).is_empty());
        // 楼主已经在链里（列表里也有楼主那一行）就不重复补。
        let rows = [(1, 0), (2, 1)];
        assert_eq!(
            parent_chain(&rows, 1, Some(1)),
            vec![ChainItem::Row(0), ChainItem::Row(1)]
        );
        assert!(chain_has_split(0));
        assert!(!chain_has_split(7));
    }

    #[test]
    fn superchat_stem_sanitizes_name() {
        assert_eq!(
            superchat_file_stem(1, "a/b:c", 30, 9),
            "Bili_SuperChat_1_a_b_c_￥30_9"
        );
    }

    #[test]
    fn crop_rect_scales_and_clamps() {
        assert_eq!(
            crop_rect(10.0, 20.0, 100.0, 50.0, 2.0, 1000, 1000),
            Some(PixelRect {
                x: 20,
                y: 40,
                width: 200,
                height: 100
            })
        );
        // 超出左边与下边的部分夹掉。
        assert_eq!(
            crop_rect(-5.0, 90.0, 50.0, 50.0, 1.0, 40, 100),
            Some(PixelRect {
                x: 0,
                y: 90,
                width: 40,
                height: 10
            })
        );
        assert_eq!(crop_rect(0.0, 200.0, 10.0, 10.0, 1.0, 100, 100), None);
        assert_eq!(crop_rect(0.0, 0.0, 10.0, 10.0, 0.0, 100, 100), None);
    }

    #[test]
    fn encode_component_matches_baseline() {
        assert_eq!(encode_component("aZ09-_.!~*'()"), "aZ09-_.!~*'()");
        assert_eq!(encode_component("中 /?"), "%E4%B8%AD%20%2F%3F");
    }
}
