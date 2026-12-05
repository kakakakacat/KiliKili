# KiliKili 离线设计交接

本包从已确认的 KiliKili Figma 文件导出，包含手机端与桌面端的首页、播放页、动态、我的，以及动态和我的未登录状态。登录面板包含扫码、短信、密码、Cookie 的双端画板。

| 路径 | 用途 |
|---|---|
| `index.html` | 双击在本地浏览器打开，逐页对照手机与桌面稿 |
| `renders/` | 各稿 PNG，来源见 manifest。手机 390 × 844，桌面 1440 × 900 |
| `specs/` | 三份交接规格，包含尺寸、颜色、字体、安全区、组件和交互规则 |
| `data/manifest.json` | 设计稿索引、画板 ID、宽高及类别 |
| `data/<画板名>.json` | 可直接读取的 Figma 图层树、尺寸、文本、填充、效果、约束与原型动作 |
| `data/authoring/` | 无法直接导出图层 JSON 的画板使用原始 Figma 建稿脚本作为补充，并与规格文档一起读 |
| `assets/images/` | Figma 中的原始位图。图层 JSON 的 `assetHash` 对应该目录中的文件名 |
| `assets/icons/` | 按画板分组的 Figma SVG 素材 |

## Agent 阅读顺序

1. 先读对应的 `specs/`，确认界面构成和平台差异。
2. 通过 `data/manifest.json` 找到画板，再打开对应的 PNG 看整体效果。
3. 用同名 JSON 查图层的 `bounds: [x, y, width, height]`、颜色、字体和层级。子图层坐标相对父节点，顶层坐标是 Figma 画布位置。
4. 按 `assetHash` 找位图。登录画板的二维码为演示素材。

登录 PNG 对应 Figma 的浮层画板。运行时把浮层叠加在发起登录的访客页上。规格里的 Figma 链接仅用于定位原稿，读取本包时无需打开它们。

## 导出覆盖与来源

设计稿共 24 张，包含 12 个页面画板、8 个登录状态以及 4 个组件或规格画板。部分 Figma 导出触发 Starter 方案配额限制。6 张登录图用真实导出的 Figma 登录组件按原尺寸合成，3 张访客图用已确认的生成预览按设备裁切，对应的 Figma 图层 JSON 仍在包内。逐稿来源见 `data/manifest.json`。原始建稿脚本需要 Figma 执行环境和素材输入，作为 Agent 离线查阅的源码参考。
