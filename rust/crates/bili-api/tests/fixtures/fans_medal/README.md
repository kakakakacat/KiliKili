# 粉丝勋章的 golden fixture（#1006）

**这些样本全部手工构造，没有真实响应作依据。** 四条接口
（`fansMedal/panel`、`fansMedal/user_medal_info`、`labs/ConfigPlugs`，以及
写操作）都要登录态，匿名请求只会回 `-101`；实现时没有用真实账号抓包，
也没有对线上发过佩戴 / 取下 / 删除 / 改设置。

## 形状依据

按上游 PiliPlus `6a1090102`（feat: fans medal management）的模型写成：

| 文件 | 上游模型 |
|---|---|
| `panel.raw.json` | `lib/models_new/live/live_fans_medal/{data,item,medal,anchor_info}.dart` + `live_medal_wall/uinfo_medal.dart` |
| `user_medal_info*.raw.json` | `lib/models_new/live/live_info_by_user/medal.dart`（`curr_show` / `curr_weared_v2` / `lookup_v2` / `up_medal`） |
| `config_plugs.raw.json` | `lib/models_new/live/live_config_plugs/data.dart`（`configs.<key>.status`） |

上游模型读到的字段，位置与类型照它写；**上游不读的那些字段**（`room_info`、
`uinfo_medal.color_start` 等整数色值、`page_info` 里除 `has_more` 以外的键、
`has_fans_medal`……）是按网页端常见形状补的示意值，只用来钉住「不认识的
字段被忽略」，不证明线上真的这样发。

`panel.raw.json` 里刻意放了一个字符串形式的 `intimacy`（`"88"`）：亲密度
是计数，按 `lenient` 的判据放宽；`wearing_status` 是判别字段，不放宽。

## 脱敏

mid（`8000001xx`）、勋章 id（`9000xx`）、房间号（`700000xx`）、昵称
（「示例主播甲 / 乙 / 丙」）、勋章名、头像地址（`example.invalid`）都是占位值。

## 真机核对

上线后用自己的账号打开「粉丝勋章」页时，若列表、亲密度或佩戴状态与网页端
不一致，先抓一份真实响应脱敏后替换这里的样本，再补回归用例——见上一级
`README.md` 关于构造样本的说明。
