# webmask 样本

2026-12-16 从公开 API 文档所列的服务端 webmask 样本取第二段的前三帧；
保留真实时间戳 10000、10033、10067 与 SVG 路径，重建单段索引并用 mtime=0 重压 gzip。
文件不含 CDN 地址、视频标识、用户信息；文件名已替换，SVG 只有几何轮廓。
来源入口与格式核实过程见 `docs/architecture/danmaku-mask-971.md`。
