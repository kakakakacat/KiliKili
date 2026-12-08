//! Slint 的动图解码器在绘制时逐帧解码。这里把经过大小限制的原始文件交给
//! 可见项目，在它离开视口或退后台时由 `MediaImage` 释放动图并换回静帧。

#[cfg(target_os = "android")]
use std::cell::RefCell;
use std::collections::HashSet;
use std::sync::{Arc, Mutex};

#[cfg(target_os = "android")]
use slint::Weak;
use slint::{ComponentHandle, Image};

use crate::covers::Covers;
use crate::{AppWindow, MediaAnimation};

#[cfg(target_os = "android")]
crate::ui_local::ui_local! {
    static APP: RefCell<Option<Weak<AppWindow>>> = const { RefCell::new(None) };
}

pub fn install(app: &AppWindow, rt: tokio::runtime::Handle, covers: Arc<Covers>) {
    let weak = app.as_weak();
    #[cfg(target_os = "android")]
    APP.set(Some(weak.clone()));

    let pending = Arc::new(Mutex::new(HashSet::new()));
    app.global::<MediaAnimation>().on_lookup(move |url| {
        if !bili_core::image_url::may_animate(&url) {
            return Image::default();
        }
        if let Some(cached) = covers.cached_animation(&url) {
            return cached
                .and_then(|bytes| Image::load_from_data(&bytes, None).ok())
                .unwrap_or_default();
        }
        // 列表仍持有静帧，但缓存淘汰了原图，滚回视口时才需要重新获取。
        let url = url.to_string();
        if pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(url.clone())
        {
            let covers = covers.clone();
            let weak = weak.clone();
            let pending = pending.clone();
            rt.spawn(async move {
                let loaded = covers.load(&url).await.is_some();
                pending
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .remove(&url);
                if loaded {
                    let _ = weak.upgrade_in_event_loop(|app| {
                        let media = app.global::<MediaAnimation>();
                        media.set_revision(media.get_revision().wrapping_add(1));
                    });
                }
            });
        }
        Image::default()
    });
}

#[cfg(target_os = "android")]
pub fn set_foreground(on: bool) {
    APP.with_borrow(|weak| {
        if let Some(app) = weak.as_ref().and_then(Weak::upgrade) {
            app.global::<MediaAnimation>().set_foreground(on);
        }
    });
}
