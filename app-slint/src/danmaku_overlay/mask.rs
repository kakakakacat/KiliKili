//! SVG 遮罩光栅化平台适配：单工作线程、一个解压分段、三个就绪位图。
//! 时间选择由 bili-domain 决定；这里仅把 SVG 画成 GPU 可上传的像素。
use bili_api::danmaku_mask::{Decoder, WebMask};
use std::sync::{Arc, Mutex, mpsc};

#[derive(Debug)]
pub struct Bitmap {
    pub from_ms: u64,
    pub until_ms: u64,
    pub size: (u32, u32),
    pub pixels: Vec<u8>,
}

#[derive(Debug)]
pub struct Source {
    tx: mpsc::SyncSender<f64>,
    ready: Arc<Mutex<Vec<Arc<Bitmap>>>>,
}

impl Source {
    pub fn new(file: WebMask) -> Option<Self> {
        let (tx, rx) = mpsc::sync_channel(1);
        let ready = Arc::new(Mutex::new(Vec::new()));
        let output = ready.clone();
        std::thread::Builder::new()
            .name("danmaku-mask".into())
            .spawn(move || {
                let mut decoder = Decoder::new(file);
                let mut drawn = None;
                let mut cached: Vec<Arc<Bitmap>> = Vec::new();
                while let Ok(time) = rx.recv() {
                    let Ok(Some((frame, _))) = decoder.frame(time) else {
                        continue;
                    };
                    if drawn == Some(frame.time_ms) {
                        continue;
                    }
                    drawn = Some(frame.time_ms);
                    let mut next_time = time;
                    let mut prepared = Vec::new();
                    // 提前光栅化后两帧，避免正常播放每换一张轮廓都空一帧；队列有界。
                    for _ in 0..3 {
                        let Ok(Some((frame, until_ms))) = decoder.frame(next_time) else {
                            break;
                        };
                        let bitmap = cached
                            .iter()
                            .find(|b| b.from_ms == frame.time_ms)
                            .cloned()
                            .or_else(|| {
                                raster(&frame.svg).map(|(size, pixels)| {
                                    Arc::new(Bitmap {
                                        from_ms: frame.time_ms,
                                        until_ms,
                                        size,
                                        pixels,
                                    })
                                })
                            });
                        if let Some(bitmap) = bitmap {
                            prepared.push(bitmap);
                        }
                        next_time = until_ms as f64;
                    }
                    cached = prepared;
                    if let Ok(mut slot) = output.lock() {
                        *slot = cached.clone();
                    }
                    let _ = slint::invoke_from_event_loop(crate::danmaku::mask_ready);
                }
            })
            .ok()?;
        Some(Self { tx, ready })
    }

    pub fn frame(&self, time: f64) -> Option<Arc<Bitmap>> {
        if !time.is_finite() || time < 0.0 {
            return None;
        }
        let _ = self.tx.try_send(time);
        self.ready
            .lock()
            .ok()?
            .iter()
            .find(|b| time >= b.from_ms as f64 && time < b.until_ms as f64)
            .cloned()
    }
}

fn raster(svg: &str) -> Option<((u32, u32), Vec<u8>)> {
    let options = resvg::usvg::Options {
        // 服务端轮廓只需路径，不允许 SVG 去读本地文件或嵌入额外图片。
        image_href_resolver: resvg::usvg::ImageHrefResolver {
            resolve_data: Box::new(|_, _, _| None),
            resolve_string: Box::new(|_, _| None),
        },
        ..Default::default()
    };
    let tree = resvg::usvg::Tree::from_str(svg, &options).ok()?;
    let size = tree.size();
    // 保留长宽比，上传纹理最长边不超过 640；这是合成分辨率，不是页面尺寸。
    let scale = (640.0 / size.width().max(size.height())).min(1.0);
    let w = (size.width() * scale).round().max(1.0) as u32;
    let h = (size.height() * scale).round().max(1.0) as u32;
    let mut pixels = tiny_skia::Pixmap::new(w, h)?;
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut pixels.as_mut(),
    );
    // 全透明或全不透明轮廓都不能证明有人像，直接普通弹幕，避免坏图遮整屏。
    let mut visible = false;
    let mut hole = false;
    for p in pixels.pixels() {
        visible |= p.alpha() > 0;
        hole |= p.alpha() < 255;
    }
    (visible && hole).then(|| ((w, h), pixels.take()))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    #[test]
    fn invalid_and_uniform_masks_fail_open() {
        assert!(raster("broken").is_none());
        assert!(
            raster(r#"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="18"/>"#).is_none()
        );
        assert!(raster(r#"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="18"><rect width="32" height="18"/></svg>"#).is_none());
    }
    #[test]
    fn real_mask_has_visible_background_and_transparent_portrait() {
        let file = WebMask::parse(
            include_bytes!(
                "../../../rust/crates/bili-api/tests/fixtures/danmaku_mask/sample.webmask"
            )
            .to_vec(),
        )
        .unwrap();
        let frames = file.decode_segment(0).unwrap();
        let (size, pixels) = raster(&frames[1].svg).unwrap();
        assert_eq!(size, (320, 180));
        assert!(pixels.as_chunks::<4>().0.iter().any(|p| p[3] == 0));
        assert!(pixels.as_chunks::<4>().0.iter().any(|p| p[3] == 255));
    }
}
