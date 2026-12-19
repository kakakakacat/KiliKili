//! 人像遮罩的时间选择与缺帧回退；不依赖渲染框架。

#[derive(Debug, Clone)]
pub struct MaskFrame {
    pub time_ms: u64,
    pub svg: String,
}

/// 服务端通常每 33ms 一帧；跨缺帧不延用旧轮廓，暂停、跳转、倍速均按媒体时间查。
#[must_use]
pub fn frame_at(frames: &[MaskFrame], time_ms: f64) -> Option<&MaskFrame> {
    if !time_ms.is_finite() || time_ms < 0.0 {
        return None;
    }
    let index = frames
        .partition_point(|f| f.time_ms as f64 <= time_ms)
        .checked_sub(1)?;
    let frame = &frames[index];
    (time_ms - (frame.time_ms as f64) < 100.0).then_some(frame)
}

/// 当前帧有效区间；不得跨下一帧或超过缺帧容忍时间。
#[must_use]
pub fn frame_end(frames: &[MaskFrame], frame: &MaskFrame) -> u64 {
    let next = frames.partition_point(|f| f.time_ms <= frame.time_ms);
    frames
        .get(next)
        .map_or(u64::MAX, |f| f.time_ms)
        .min(frame.time_ms.saturating_add(100))
}

/// SVG 的整数像素尺寸可能舍入；明显不同的画面比例不猜测裁剪位置。
pub fn compatible_aspect(mask: (u32, u32), video: (u32, u32)) -> bool {
    if mask.0 == 0 || mask.1 == 0 || video.0 == 0 || video.1 == 0 {
        return false;
    }
    let ratio = (f64::from(mask.0) * f64::from(video.1)) / (f64::from(mask.1) * f64::from(video.0));
    (ratio - 1.0).abs() <= 0.01
}

/// 首批没有片源旋转变换，未知也不猜零度；宿主仅提供平台读数。
#[must_use]
pub fn supported_video_size(size: Option<(u32, u32)>, rotation: Option<u32>) -> Option<(u32, u32)> {
    (rotation == Some(0)).then_some(size).flatten()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn aspect_fails_open_for_crop_or_rotation() {
        assert!(supported_video_size(Some((1920, 1080)), None).is_none());
        assert!(supported_video_size(Some((1920, 1080)), Some(180)).is_none());
        assert!(compatible_aspect((320, 180), (1920, 1080)));
        assert!(!compatible_aspect((320, 180), (1080, 1920)));
        assert!(!compatible_aspect((320, 180), (1440, 1080)));
        assert!(!compatible_aspect((0, 180), (1920, 1080)));
    }

    #[test]
    fn seek_gaps_pause_and_invalid_clock() {
        let frames = vec![
            MaskFrame {
                time_ms: 100,
                svg: String::new(),
            },
            MaskFrame {
                time_ms: 300,
                svg: String::new(),
            },
        ];
        assert!(frame_at(&frames, 99.0).is_none());
        assert_eq!(frame_at(&frames, 100.0).map(|f| f.time_ms), Some(100));
        assert!(frame_at(&frames, 200.0).is_none());
        assert_eq!(frame_at(&frames, 300.0).map(|f| f.time_ms), Some(300));
        assert_eq!(frame_at(&frames, 130.0).map(|f| f.time_ms), Some(100));
        assert!(frame_at(&frames, f64::NAN).is_none());
        assert!(frame_at(&frames, -1.0).is_none());
    }
}
