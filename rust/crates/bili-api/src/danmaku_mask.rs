//! 服务端 webmask v1：有界索引与分段解码。下载内容始终按不可信输入处理。

use base64::Engine;
use bili_domain::error::{DomainError, ErrorKind};
use std::io::Read;

/// 压缩文件上限；超大视频回退普通弹幕，避免无限缓存。
pub const MAX_FILE_BYTES: usize = 32 << 20;
const MAX_SEGMENT_BYTES: usize = 8 << 20;
const MAX_FRAME_BYTES: usize = 256 << 10;

use bili_domain::danmaku_mask::MaskFrame;

#[derive(Debug)]
pub struct WebMask {
    bytes: Vec<u8>,
    index: Vec<(u64, usize)>,
}

fn invalid() -> DomainError {
    DomainError::new(ErrorKind::Protocol, "人像遮罩数据损坏或格式不支持")
}

fn number(bytes: &[u8], offset: usize, len: usize) -> Result<u64, DomainError> {
    let slice = bytes
        .get(offset..offset.checked_add(len).ok_or_else(invalid)?)
        .ok_or_else(invalid)?;
    Ok(slice.iter().fold(0, |n, b| (n << 8) | u64::from(*b)))
}

impl WebMask {
    /// 校验完整文件索引，gzip 仅在请求对应分段时解压。
    pub fn parse(bytes: Vec<u8>) -> Result<Self, DomainError> {
        if bytes.len() > MAX_FILE_BYTES
            || bytes.get(..4) != Some(b"MASK")
            || number(&bytes, 4, 4)? != 1
            || number(&bytes, 8, 4)? != 0x0200_0000
        {
            return Err(invalid());
        }
        let count = usize::try_from(number(&bytes, 12, 4)?).map_err(|_| invalid())?;
        if count == 0 || count > 100_000 {
            return Err(invalid());
        }
        let table_end = 16 + count * 16;
        if table_end > bytes.len() {
            return Err(invalid());
        }
        let mut index = Vec::with_capacity(count);
        for i in 0..count {
            let time = number(&bytes, 16 + i * 16, 8)?;
            let offset = usize::try_from(number(&bytes, 24 + i * 16, 8)?).map_err(|_| invalid())?;
            if offset < table_end
                || offset >= bytes.len()
                || index.last().is_some_and(|&(t, o)| time <= t || offset <= o)
            {
                return Err(invalid());
            }
            index.push((time, offset));
        }
        Ok(Self { bytes, index })
    }

    #[must_use]
    pub fn segment_at(&self, time_ms: u64) -> Option<usize> {
        self.index
            .partition_point(|&(t, _)| t <= time_ms)
            .checked_sub(1)
    }

    pub fn decode_segment(&self, segment: usize) -> Result<Vec<MaskFrame>, DomainError> {
        let &(start_time, start) = self.index.get(segment).ok_or_else(invalid)?;
        let (end_time, end) = self
            .index
            .get(segment + 1)
            .copied()
            .unwrap_or((u64::MAX, self.bytes.len()));
        let mut decoded = Vec::new();
        flate2::read::GzDecoder::new(&self.bytes[start..end])
            .take((MAX_SEGMENT_BYTES + 1) as u64)
            .read_to_end(&mut decoded)
            .map_err(|_| invalid())?;
        if decoded.len() > MAX_SEGMENT_BYTES {
            return Err(invalid());
        }
        let mut frames: Vec<MaskFrame> = Vec::new();
        let mut cursor = 0;
        while cursor < decoded.len() {
            let len = usize::try_from(number(&decoded, cursor, 4)?).map_err(|_| invalid())?;
            let time_ms = number(&decoded, cursor + 4, 8)?;
            cursor += 12;
            if len > MAX_FRAME_BYTES
                || time_ms < start_time
                || time_ms >= end_time
                || frames.last().is_some_and(|f| time_ms < f.time_ms)
            {
                return Err(invalid());
            }
            let data = decoded
                .get(cursor..cursor.checked_add(len).ok_or_else(invalid)?)
                .ok_or_else(invalid)?;
            cursor += len;
            let encoded = data
                .strip_prefix(b"data:image/svg+xml;base64,")
                .ok_or_else(invalid)?;
            // 线上 SVG base64 会折行；不可用按前缀拆串代替长度字段。
            let encoded: Vec<u8> = encoded
                .iter()
                .copied()
                .filter(|b| !b.is_ascii_whitespace())
                .collect();
            let svg = base64::engine::general_purpose::STANDARD
                .decode(encoded)
                .map_err(|_| invalid())?;
            let svg = String::from_utf8(svg).map_err(|_| invalid())?;
            // 样本中同一时间戳可出现多帧，取最后一帧，避免顺序随二分查找变化。
            if frames.last().is_some_and(|f| f.time_ms == time_ms) {
                frames.pop();
            }
            frames.push(MaskFrame { time_ms, svg });
            if frames.len() > 10_000 {
                return Err(invalid());
            }
        }
        Ok(frames)
    }
}

/// 不带账号下载 CDN 遮罩，流式检查大小，超限立即放弃。
#[cfg(feature = "reqwest-transport")]
pub async fn fetch(url: &str) -> Result<WebMask, String> {
    let url = bili_domain::download_task::http_to_https(url);
    let parsed = url::Url::parse(&url).map_err(|e| e.to_string())?;
    if parsed.scheme() != "https" {
        return Err("遮罩地址不是 HTTPS".to_owned());
    }
    let client = crate::transport_reqwest::client(&crate::http::TransportConfig::default())
        .map_err(|e| e.to_string())?;
    let mut response = client
        .get(parsed)
        .send()
        .await
        .map_err(|e| e.to_string())?
        .error_for_status()
        .map_err(|e| e.to_string())?;
    if response
        .content_length()
        .is_some_and(|n| n > MAX_FILE_BYTES as u64)
    {
        return Err("遮罩文件过大".to_owned());
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|e| e.to_string())? {
        if bytes.len().saturating_add(chunk.len()) > MAX_FILE_BYTES {
            return Err("遮罩文件过大".to_owned());
        }
        bytes.extend_from_slice(&chunk);
    }
    WebMask::parse(bytes).map_err(|e| e.to_string())
}

/// 只保留当前解压分段；跳转后同步更换，损坏分段不反复解压。
#[derive(Debug)]
pub struct Decoder {
    file: WebMask,
    segment: Option<usize>,
    frames: Vec<MaskFrame>,
}

impl Decoder {
    #[must_use]
    pub fn new(file: WebMask) -> Self {
        Self {
            file,
            segment: None,
            frames: Vec::new(),
        }
    }

    pub fn frame(&mut self, time_ms: f64) -> Result<Option<(&MaskFrame, u64)>, DomainError> {
        if !time_ms.is_finite() || time_ms < 0.0 {
            return Ok(None);
        }
        let segment = self.file.segment_at(time_ms as u64);
        if segment != self.segment {
            self.frames.clear();
            self.segment = segment;
            if let Some(i) = segment {
                self.frames = self.file.decode_segment(i)?;
            }
        }
        Ok(
            bili_domain::danmaku_mask::frame_at(&self.frames, time_ms).map(|frame| {
                (
                    frame,
                    bili_domain::danmaku_mask::frame_end(&self.frames, frame).min(
                        self.segment
                            .and_then(|i| self.file.index.get(i + 1))
                            .map_or(u64::MAX, |&(t, _)| t),
                    ),
                )
            }),
        )
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use std::io::Write;
    const SAMPLE: &[u8] = include_bytes!("../tests/fixtures/danmaku_mask/sample.webmask");

    #[test]
    fn real_segment_and_seek() {
        let mask = WebMask::parse(SAMPLE.to_vec()).expect("真实样本");
        assert_eq!(mask.segment_at(9999), None);
        let frames = mask.decode_segment(0).expect("gzip 与折行 base64");
        assert_eq!(
            frames.iter().map(|f| f.time_ms).collect::<Vec<_>>(),
            [10000, 10033, 10067]
        );
        assert!(frames[1].svg.starts_with("<svg"));
        let mut decoder = Decoder::new(mask);
        assert_eq!(
            decoder
                .frame(10040.0)
                .expect("帧")
                .map(|(f, e)| (f.time_ms, e)),
            Some((10033, 10067))
        );
        assert!(decoder.frame(10200.0).expect("缺帧").is_none());
        assert_eq!(
            decoder
                .frame(10001.0)
                .expect("回拖")
                .map(|(f, _)| f.time_ms),
            Some(10000)
        );
    }

    #[test]
    fn rejects_bad_headers_offsets_and_truncated_payloads() {
        for n in 0..SAMPLE.len() {
            if let Ok(mask) = WebMask::parse(SAMPLE[..n].to_vec()) {
                assert!(mask.decode_segment(0).is_err());
            }
        }
        for position in [0, 7, 8, 15, 24] {
            let mut bad = SAMPLE.to_vec();
            bad[position] = 255;
            assert!(WebMask::parse(bad).is_err());
        }
    }

    fn file(payload: &[u8]) -> WebMask {
        let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        encoder.write_all(payload).expect("压缩");
        let compressed = encoder.finish().expect("压缩");
        let mut bytes = SAMPLE[..32].to_vec();
        bytes.extend(compressed);
        WebMask::parse(bytes).expect("合法索引")
    }

    #[test]
    fn rejects_decompression_bomb_and_wrong_frame_length() {
        assert!(
            file(&vec![0; MAX_SEGMENT_BYTES + 1])
                .decode_segment(0)
                .is_err()
        );
        assert!(file(&[255; 12]).decode_segment(0).is_err());
    }

    #[test]
    fn duplicate_timestamp_uses_last_frame() {
        let mut payload = Vec::new();
        for text in ["first", "second"] {
            let data = format!(
                "data:image/svg+xml;base64,{}",
                base64::engine::general_purpose::STANDARD.encode(text)
            );
            payload.extend((data.len() as u32).to_be_bytes());
            payload.extend(10000u64.to_be_bytes());
            payload.extend(data.as_bytes());
        }
        let frames = file(&payload).decode_segment(0).expect("重复时间戳");
        assert_eq!(frames.len(), 1);
        assert_eq!(frames[0].svg, "second");
    }
}
