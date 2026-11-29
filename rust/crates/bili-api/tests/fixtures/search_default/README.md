# 首页默认搜索词 fixture（#361）

`real.raw.json` 取自 2026-11-29 匿名真实响应（`/x/web-interface/wbi/search/default`，
WBI 签名），已脱敏：`seid`、`id` 换成假值，`name` / `show_name` / `url` 里的词
（真实响应里是一位 UP 主的昵称）换成「某个搜索词」。

对照基线是 `HomeController.querySearchDefault` 的取值规则：取 `data.name`，
不取 `show_name`。
