//! 直播 FLV 中的官方字幕（#842）。只旁读完整视频 tag，不修改交给解码器的字节。

use bili_core::live_subtitle::Update;
use serde::Deserialize;

#[derive(Debug, Default)]
pub struct FlvSubtitles {
    buf: Vec<u8>,
    header: bool,
    skip: usize,
    origin: Option<u32>,
    length_size: Option<usize>,
}

fn u24(b: &[u8]) -> u32 {
    u32::from_be_bytes([0, b[0], b[1], b[2]])
}

impl FlvSubtitles {
    /// 跨网络块保留半个 tag。FLV 长度字段只有 24 位；大于 4 MiB 的帧直接跳过。
    pub fn feed(&mut self, mut data: &[u8], mut emit: impl FnMut(Update)) {
        while !data.is_empty() {
            let skipped = self.skip.min(data.len());
            self.skip -= skipped;
            data = &data[skipped..];
            if data.is_empty() {
                return;
            }
            let needed: usize = if self.header { 11 } else { 9 };
            let count = needed.saturating_sub(self.buf.len()).min(data.len());
            self.buf.extend_from_slice(&data[..count]);
            data = &data[count..];
            if self.buf.len() < needed {
                return;
            }
            if !self.header {
                let b = &self.buf;
                let offset = u32::from_be_bytes([b[5], b[6], b[7], b[8]]) as usize;
                self.skip = if b.starts_with(b"FLV") && offset >= 9 {
                    offset - 9 + 4
                } else {
                    usize::MAX
                };
                self.header = true;
                self.buf.clear();
                continue;
            }
            let size = u24(&self.buf[1..]) as usize;
            if size > 4 * 1024 * 1024 || !matches!(self.buf[0], 8 | 9) {
                self.skip = size + 4;
                self.buf.clear();
                continue;
            }
            let count = (11 + size - self.buf.len()).min(data.len());
            self.buf.extend_from_slice(&data[..count]);
            data = &data[count..];
            if self.buf.len() < 11 + size {
                return;
            }
            let b = &self.buf;
            let ts = u24(&b[4..]) | u32::from(b[7]) << 24;
            let body = &b[11..];
            // AAC/AVC 配置头常从零开始，不能拿它当作直播的媒体时间原点。
            if body.get(1) == Some(&1) {
                let origin = *self.origin.get_or_insert(ts);
                if b[0] == 9 && body.len() >= 5 {
                    let cts = ((u24(&body[2..]) << 8) as i32) >> 8;
                    let pts = i64::from(ts.wrapping_sub(origin) as i32) + i64::from(cts);
                    video(
                        body,
                        self.length_size.unwrap_or(4),
                        pts.max(0) as u64,
                        &mut emit,
                    );
                }
            } else if b[0] == 9 && body.get(1) == Some(&0) {
                let index = match body[0] & 15 {
                    7 => 9,
                    12 => 26,
                    _ => 0,
                };
                if index != 0 {
                    self.length_size = body.get(index).map(|v| usize::from(v & 3) + 1);
                }
            }
            self.buf.clear();
            self.skip = 4;
        }
    }
}

fn video(body: &[u8], width: usize, pts: u64, emit: &mut impl FnMut(Update)) {
    let mut rest = &body[5..];
    while rest.len() >= width {
        let len = rest[..width]
            .iter()
            .fold(0usize, |n, b| n * 256 + usize::from(*b));
        let Some((nal, tail)) = rest[width..].split_at_checked(len) else {
            return;
        };
        rest = tail;
        if nal.is_empty() {
            continue;
        }
        let head = match body[0] & 15 {
            7 if nal[0] & 31 == 6 => 1,
            12 if matches!((nal[0] >> 1) & 63, 39 | 40) && nal.len() >= 2 => 2,
            _ => continue,
        };
        if nal.len() > 128 * 1024 {
            continue;
        }
        let mut rbsp = Vec::with_capacity(nal.len());
        for (i, &b) in nal[head..].iter().enumerate() {
            if b == 3 && i >= 2 && nal[head + i - 2..head + i] == [0, 0] {
                continue;
            }
            rbsp.push(b);
        }
        sei(&rbsp, pts, emit);
    }
}

fn number(data: &mut &[u8]) -> Option<usize> {
    let n = data.iter().position(|v| *v != 255)?;
    let value = n * 255 + usize::from(data[n]);
    *data = &data[n + 1..];
    Some(value)
}

#[derive(Deserialize)]
struct Caption {
    sub_id: u64,
    sub: String,
    ot_ms: f64,
    dt_ms: u64,
    #[serde(rename = "type")]
    state: u8,
}

fn sei(mut data: &[u8], pts_ms: u64, emit: &mut impl FnMut(Update)) {
    while let (Some(kind), Some(len)) = (number(&mut data), number(&mut data)) {
        let Some((payload, rest)) = data.split_at_checked(len) else {
            return;
        };
        data = rest;
        if kind != 5 {
            continue;
        }
        let Some(json) = payload.strip_prefix(b"BILILIVESUBTITLE") else {
            continue;
        };
        let Ok(rows) = serde_json::from_slice::<Vec<Caption>>(json) else {
            continue;
        };
        for row in rows {
            if row.sub.trim().is_empty() || row.sub.len() > 2048 {
                continue;
            }
            emit(Update {
                pts_ms,
                id: row.sub_id,
                text: row.sub,
                offset_ms: row.ot_ms as i64,
                duration_ms: row.dt_ms,
                finalized: row.state == 0,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(hevc: bool) -> Vec<u8> {
        let mut stream = b"FLV\x01\x05\0\0\0\x09\0\0\0\0".to_vec();
        let payload =
            br#"BILILIVESUBTITLE[{"type":1,"sub_id":1,"sub":"test","ot_ms":-804.5,"dt_ms":300}]"#;
        let mut nal = if hevc { vec![0x4e, 1] } else { vec![6] };
        nal.extend([5, payload.len() as u8]);
        nal.extend(payload);
        nal.push(128);
        stream.extend([9, 0, 0, (9 + nal.len()) as u8, 1, 2, 3, 4, 0, 0, 0]);
        stream.extend([
            if hevc { 0x2c } else { 0x27 },
            1,
            0,
            0,
            66,
            0,
            0,
            0,
            nal.len() as u8,
        ]);
        stream.extend(nal);
        stream.extend([0; 4]);
        stream
    }

    #[test]
    fn every_chunk_boundary() {
        for hevc in [false, true] {
            let bytes = fixture(hevc);
            for cut in 0..=bytes.len() {
                let mut parser = FlvSubtitles::default();
                let mut out = vec![];
                parser.feed(&bytes[..cut], |u| out.push(u));
                parser.feed(&bytes[cut..], |u| out.push(u));
                assert_eq!(out.len(), 1);
                assert_eq!(out[0].pts_ms, 66);
                assert_eq!(out[0].text, "test");
            }
        }
    }

    #[test]
    fn malformed_nal_does_not_hide_next_tag() {
        let mut bytes = fixture(false);
        bytes[32] = 255;
        bytes.extend(&fixture(true)[13..]);
        let mut parser = FlvSubtitles::default();
        let mut count = 0;
        for b in bytes.chunks(1) {
            parser.feed(b, |_| count += 1);
        }
        assert_eq!(count, 1);
    }
}
