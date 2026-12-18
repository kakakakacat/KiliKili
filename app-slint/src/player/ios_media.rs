//! iOS 系统媒体面板只读当前 mpv 的快照。切片、关页都作废旧媒体键和中断恢复。
#![allow(unsafe_code)]
use std::ffi::{CString, c_char, c_int};
use std::time::Instant;

use super::{
    Core, PlaybackState, Player, PlayerCommand, PlayerPhase, dispatch, effective_speed, seek_now,
    ui, with_core,
};
use crate::{DetailFeed, LiveRoom};
use bili_core::media_presentation::{Interrupted, Timeline};
use slint::ComponentHandle;

unsafe extern "C" {
    fn kk_media_init(callback: extern "C" fn(u64, c_int, f64));
    fn kk_media_activate() -> c_int;
    fn kk_media_clear();
    fn kk_media_update(
        id: u64,
        title: *const c_char,
        position: f64,
        duration: f64,
        rate: f64,
        live: c_int,
    );
    fn kk_media_art(id: u64, rgba: *const u8, width: u32, height: u32);
}

#[derive(Default)]
pub(super) struct Media {
    anchor: Option<(Timeline, Instant)>,
    title: slint::SharedString,
    cover: slint::Image,
    interrupted: Interrupted,
}

impl Media {
    pub(super) fn cancel_interruption(&mut self) {
        self.interrupted.cancel();
    }
}

pub(crate) fn install() {
    // SAFETY: 入口存活至进程退出，ObjC 回调在主线程。
    unsafe { kk_media_init(command) };
}

pub(super) fn activate() -> bool {
    // SAFETY: 只配置本应用的音频会话；失败不应伪造播放成功。
    unsafe { kk_media_activate() != 0 }
}

pub(super) fn clear(c: &mut Core) {
    if c.ios_media.anchor.is_some() {
        // SAFETY: 主线程同步清理，只释放本应用发布的元数据。
        unsafe { kk_media_clear() };
    }
    c.ios_media = Media::default();
}

pub(super) fn publish(c: &mut Core, force: bool) {
    let Some(app) = ui(c) else { return };
    let p = app.global::<Player>();
    if c.opened.is_none() || p.get_phase() != PlayerPhase::Ready {
        return;
    }
    let detail = app.global::<DetailFeed>();
    let matches_detail = c.local.is_some()
        || c.target
            .as_ref()
            .is_some_and(|(bv, _)| detail.get_bvid().as_str() == bv);
    let (mut title, cover) = if c.live {
        (p.get_title(), app.global::<LiveRoom>().get_background())
    } else if matches_detail {
        let title = p.get_title();
        (
            if title.is_empty() {
                detail.get_title()
            } else {
                title
            },
            detail.get_cover(),
        )
    } else {
        (p.get_title(), slint::Image::default())
    };
    if title.is_empty() {
        title = c
            .target
            .as_ref()
            .map_or("KiliKili", |(bv, _)| bv.as_str())
            .into();
    }
    let time = Timeline {
        session: c.request,
        position_ms: c.position_ms,
        duration_ms: if c.live { 0 } else { c.duration_ms },
        rate: if c.last_state == PlaybackState::Playing {
            effective_speed(c)
        } else {
            0.0
        },
    };
    let now = Instant::now();
    let changed_art = cover != c.ios_media.cover;
    if !force
        && !changed_art
        && title == c.ios_media.title
        && c.ios_media.anchor.is_some_and(|(old, at)| {
            !time.needs_update(
                old,
                u64::try_from(now.duration_since(at).as_millis()).unwrap_or(u64::MAX),
            )
        })
    {
        return;
    }
    let Ok(name) = CString::new(title.as_str().replace('\0', " ")) else {
        return;
    };
    // SAFETY: 原生层同步复制标题；封面只在变化时复制像素，不借出 Rust 内存。
    unsafe {
        kk_media_update(
            time.session,
            name.as_ptr(),
            time.position_ms as f64 / 1000.0,
            time.duration_ms as f64 / 1000.0,
            time.rate,
            c_int::from(c.live),
        );
        if changed_art {
            if let Some(pixels) = cover.to_rgba8() {
                kk_media_art(
                    time.session,
                    pixels.as_bytes().as_ptr(),
                    pixels.width(),
                    pixels.height(),
                );
            } else {
                kk_media_art(time.session, std::ptr::null(), 0, 0);
            }
        }
    }
    c.ios_media.cover = cover;
    c.ios_media.title = title;
    c.ios_media.anchor = Some((time, now));
}

extern "C" fn command(id: u64, kind: c_int, value: f64) {
    with_core(|c| {
        if c.request != id || c.opened.is_none() || c.ios_media.anchor.is_none() {
            return;
        }
        let playing = matches!(
            c.last_state,
            PlaybackState::Playing | PlaybackState::Buffering
        );
        match kind {
            0 => dispatch(c, PlayerCommand::Play),
            1 => dispatch(c, PlayerCommand::Pause),
            2 => dispatch(
                c,
                if playing {
                    PlayerCommand::Pause
                } else {
                    PlayerCommand::Play
                },
            ),
            3 if !c.live && c.duration_ms > 0 && value.is_finite() && value >= 0.0 => {
                seek_now(c, (value * 1000.0) as u64);
            }
            4 => {
                if playing {
                    dispatch(c, PlayerCommand::Pause);
                    c.ios_media.interrupted.begin(id, true);
                }
            }
            5 => {
                if c.ios_media.interrupted.end(id, value != 0.0) {
                    dispatch(c, PlayerCommand::Play);
                }
            }
            _ => {}
        }
    });
}
