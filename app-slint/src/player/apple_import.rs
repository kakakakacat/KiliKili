//! IOSurface → Slint Metal 纹理（#784），只在 UI 线程导入；缓冲的引用由
//! wgpu 持有到 GPU 用完，渲染线程不会重写仍在显示的帧。
#![allow(unsafe_code)]
use super::apple_native as native;
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_metal::{MTLDevice, MTLTexture, MTLTextureType};
use slint::wgpu_30::wgpu;
use std::ffi::c_void;
/// 把一张 BGRA 的 CVPixelBuffer 包成 Slint 能画的 Image，不拷贝像素。
pub(super) fn import(device: &wgpu::Device, pixbuf: *mut c_void) -> Result<slint::Image, String> {
    // SAFETY: device 在整个导入期间有效，hal guard 保持原生设备存活。
    let mtl_device = unsafe {
        let hal = device
            .as_hal::<wgpu::hal::api::Metal>()
            .ok_or("Slint 的 wgpu 设备不是 Metal")?;
        let raw: &Retained<ProtocolObject<dyn MTLDevice>> = hal.raw_device();
        Retained::as_ptr(raw) as *mut c_void
    };
    let mut keep = std::ptr::null_mut();
    // SAFETY: pixbuf 是有效的 CVPixelBufferRef；返回值是 +1 的 id<MTLTexture>。
    let raw = unsafe { native::kk_apple_mtl_texture(pixbuf, mtl_device, &raw mut keep) };
    // SAFETY: 同上，所有权转给 Retained。
    let raw: Retained<ProtocolObject<dyn MTLTexture>> =
        unsafe { Retained::from_raw(raw.cast()) }.ok_or("IOSurface 上的 MTLTexture 建不出来")?;
    let (width, height) = (
        u32::try_from(raw.width()).map_err(|e| e.to_string())?,
        u32::try_from(raw.height()).map_err(|e| e.to_string())?,
    );
    // CVPixelBuffer 必须活到 GPU 不再用这张纹理为止：交给 wgpu 的 drop
    // 回调，wgpu-core 会等提交完成才真正销毁。
    let keep = keep as usize;
    let on_drop: wgpu::hal::DropCallback = Box::new(move || {
        // SAFETY: keep 是 `kk_apple_mtl_texture` 交出来的 +1 引用，只释放这一次。
        unsafe { native::kk_apple_cf_release(keep as *mut c_void) }
    });
    // raw 是 IOSurface 上的 RGBA8Unorm + B↔R swizzle 视图（见 apple/render.m
    // `kk_apple_mtl_texture`），格式与这里声明的一致。
    // SAFETY: raw 是 2D、单层、单 mip 的纹理，尺寸与 copy_size 一致。
    let hal_texture = unsafe {
        wgpu::hal::metal::Device::texture_from_raw(
            raw,
            wgpu::TextureFormat::Rgba8Unorm,
            MTLTextureType::Type2D,
            1,
            1,
            wgpu::hal::CopyExtent {
                width,
                height,
                depth: 1,
            },
            Some(on_drop),
        )
    };
    let desc = wgpu::TextureDescriptor {
        label: Some("mpv-iosurface"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        // RENDER_ATTACHMENT 只为过 Slint 的检查；我们只采样它。
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    };
    // SAFETY: hal_texture 来自同一个 Metal 设备，desc 与它的真实属性一致。
    let texture = unsafe {
        device.create_texture_from_hal::<wgpu::hal::api::Metal>(
            hal_texture,
            &desc,
            wgpu::TextureUses::RESOURCE,
        )
    };
    slint::Image::try_from(texture).map_err(|e| format!("Image::try_from：{e:?}"))
}
