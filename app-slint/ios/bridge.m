// KiliKili iOS 宿主的平台胶水（#449，由 spikes/slint-ios/ios/bridge.m 收编）。
// Rust 那边（`src/ios_host.rs`、`src/player/gl_ios.rs`）通过 C ABI 调这里。
//
// 为什么用 Objective-C 写而不是在 Rust 里 msg_send：这几块全是 Apple 框架的
// 对象图（EAGLContext、CVPixelBuffer、AVPictureInPictureController 的 delegate、
// UIActivityViewController、通知中心的 block），用 ObjC 写一页能看完；在 Rust
// 里要手搓 block、define_class，篇幅翻几倍。按 AGENTS.md §2，这些本来就是
// 「平台 API 调用」，换宿主时留在宿主一侧；这里不放任何业务规则。
//
// 分块：
//   1. 通用：前后台状态与通知、CF 释放、UTF-8 字符串交接。
//   2. 零拷贝视频目标：IOSurface 支撑的 CVPixelBuffer，同时挂成 GLES 的 FBO
//      （给 mpv 画）和 Metal 纹理（给 Slint 的 wgpu 采样）。SPIKE-004 §2。
//   3. 画中画：AVSampleBufferDisplayLayer + AVPictureInPictureController。SPIKE-004 §3。
//   4. 剪贴板、系统分享面板、存相册。
//   （另有 5 常亮、屏幕方向与安全区、6 文件选择 / 导出、末尾的系统音量。）
//
// 实验台里的 AVPlayer 对照组与 #219 插帧的 CADisplayLink 没有收进来：产品走
// mpv（ADR-004），插帧在 iOS 上还没进产品。

#import <AVFoundation/AVFoundation.h>
#import <AVKit/AVKit.h>
#import <CoreVideo/CoreVideo.h>
#import <MediaPlayer/MediaPlayer.h>
#import <Metal/Metal.h>
#import <OpenGLES/EAGL.h>
#import <OpenGLES/ES3/gl.h>
#import <OpenGLES/ES3/glext.h>
#import <PhotosUI/PhotosUI.h>
#import <UIKit/UIKit.h>
#import <UniformTypeIdentifiers/UniformTypeIdentifiers.h>
#include <dlfcn.h>
#include <stdlib.h>
#include <string.h>

static void kk_log(NSString *s) { fprintf(stderr, "[ios] %s\n", s.UTF8String); }

// ---------------------------------------------------------------------------
// 1. 通用
// ---------------------------------------------------------------------------

/// UIApplication.applicationState：0 active，1 inactive，2 background。
int kk_ios_app_state(void) { return (int)UIApplication.sharedApplication.applicationState; }

void kk_ios_cf_release(void *ref) {
    if (ref) CFRelease(ref);
}

/// 把 NSString 复制成 malloc 的 UTF-8 串交给 Rust，由 `kk_ios_free` 释放。
static char *kk_strdup(NSString *s) {
    if (!s) return NULL;
    const char *utf8 = s.UTF8String;
    return utf8 ? strdup(utf8) : NULL;
}

void kk_ios_free(char *p) { free(p); }

/// Rust 侧的前后台回调。事件：0 将失去焦点（WillResignActive）、1 进入后台、
/// 2 将回前台、3 已激活（DidBecomeActive）。都在主线程上调，Slint 的事件
/// 循环也在主线程上，Rust 那边可以直接碰 UI 状态。
typedef void (*KkLifecycleFn)(int event);

/// 前后台通知只装一次。用通知而不是像实验台那样定时轮询 applicationState：
/// 关视频轨要赶在 VideoToolbox 会话失效之前（SPIKE-004 §4），轮询有延迟。
void kk_ios_observe_lifecycle(KkLifecycleFn fn) {
    static BOOL installed = NO;
    if (installed || !fn) return;
    installed = YES;
    NSNotificationCenter *nc = NSNotificationCenter.defaultCenter;
    NSOperationQueue *main = NSOperationQueue.mainQueue;
    [nc addObserverForName:UIApplicationWillResignActiveNotification object:nil queue:main
                usingBlock:^(NSNotification *n) { fn(0); }];
    [nc addObserverForName:UIApplicationDidEnterBackgroundNotification object:nil queue:main
                usingBlock:^(NSNotification *n) { fn(1); }];
    [nc addObserverForName:UIApplicationWillEnterForegroundNotification object:nil queue:main
                usingBlock:^(NSNotification *n) { fn(2); }];
    [nc addObserverForName:UIApplicationDidBecomeActiveNotification object:nil queue:main
                usingBlock:^(NSNotification *n) { fn(3); }];
}

/// 当前窗口的根视图控制器（Slint 的 winit 后端建的那个）。分享面板要从它弹出，
/// PiP 的显示层要挂进它的视图树。
static UIViewController *kk_root_controller(void) {
    for (UIScene *scene in UIApplication.sharedApplication.connectedScenes) {
        if (![scene isKindOfClass:UIWindowScene.class]) continue;
        for (UIWindow *w in ((UIWindowScene *)scene).windows) {
            if (w.isKeyWindow && w.rootViewController) return w.rootViewController;
        }
        for (UIWindow *w in ((UIWindowScene *)scene).windows) {
            if (w.rootViewController) return w.rootViewController;
        }
    }
    return nil;
}

// ---------------------------------------------------------------------------
// 2. 零拷贝视频目标
// ---------------------------------------------------------------------------

/// 把 CVPixelBuffer（BGRA）包成 Slint 能吃的 MTLTexture。返回 +1 的 id<MTLTexture>；
/// `keep_out` 是要一直活到 GPU 用完为止的引用（+1，CFRelease 释放）。
///
/// Slint 的 `Image::try_from(wgpu::Texture)` 只收 Rgba8Unorm，而 CoreVideo / GLES
/// 这边只有 BGRA。办法是在同一块 IOSurface 上建一张 **RGBA8Unorm** 纹理
/// （按 RGBA 解读 BGRA 的字节，R/B 是反的），再在其上建一个 B↔R 互换的
/// swizzle 视图。视图的格式是真的 RGBA8Unorm，Skia 验格式也过得去；采样
/// 出来的颜色是对的；全程不拷贝像素（SPIKE-004 实验台踩过 BGRA 谎报格式的坑）。
void *kk_ios_mtl_texture(void *pixbuf, void *mtl_device, void **keep_out) {
    CVPixelBufferRef pb = pixbuf;
    IOSurfaceRef surface = CVPixelBufferGetIOSurface(pb);
    if (!surface) {
        kk_log(@"pixbuf 没有 IOSurface");
        return NULL;
    }
    id<MTLDevice> device = (__bridge id<MTLDevice>)mtl_device;
    MTLTextureDescriptor *desc =
        [MTLTextureDescriptor texture2DDescriptorWithPixelFormat:MTLPixelFormatRGBA8Unorm
                                                           width:CVPixelBufferGetWidth(pb)
                                                          height:CVPixelBufferGetHeight(pb)
                                                       mipmapped:NO];
    desc.usage = MTLTextureUsageShaderRead | MTLTextureUsagePixelFormatView;
    id<MTLTexture> base = [device newTextureWithDescriptor:desc iosurface:surface plane:0];
    if (!base) {
        kk_log(@"newTextureWithDescriptor:iosurface: 失败");
        return NULL;
    }
    id<MTLTexture> view = [base newTextureViewWithPixelFormat:MTLPixelFormatRGBA8Unorm
                                                  textureType:MTLTextureType2D
                                                       levels:NSMakeRange(0, 1)
                                                       slices:NSMakeRange(0, 1)
                                                      swizzle:MTLTextureSwizzleChannelsMake(
                                                                  MTLTextureSwizzleBlue, MTLTextureSwizzleGreen,
                                                                  MTLTextureSwizzleRed, MTLTextureSwizzleAlpha)];
    if (!view) {
        kk_log(@"swizzle 视图失败");
        return NULL;
    }
    *keep_out = (void *)CFRetain(pb);
    return (__bridge_retained void *)view;
}

static EAGLContext *g_gl;
static CVOpenGLESTextureCacheRef g_gl_cache;

/// 建 mpv 专用的 GLES3 上下文并设为当前（只建一次）。Slint 在 iOS 上用 Metal，
/// 没有 GL 上下文可借；mpv 的 render API 在 iOS 上只有 GLES（mpv 0.39）。
int kk_ios_gl_init(void) {
    if (g_gl) return [EAGLContext setCurrentContext:g_gl] ? 0 : -1;
    g_gl = [[EAGLContext alloc] initWithAPI:kEAGLRenderingAPIOpenGLES3];
    if (!g_gl || ![EAGLContext setCurrentContext:g_gl]) {
        g_gl = nil;
        return -1;
    }
    CVReturn r = CVOpenGLESTextureCacheCreate(NULL, NULL, g_gl, NULL, &g_gl_cache);
    if (r != kCVReturnSuccess) return -2;
    kk_log([NSString stringWithFormat:@"GL %s | %s", glGetString(GL_RENDERER), glGetString(GL_VERSION)]);
    return 0;
}

int kk_ios_gl_make_current(void) { return g_gl && [EAGLContext setCurrentContext:g_gl] ? 0 : -1; }

/// mpv 的 get_proc_address：OpenGLES.framework 已链进来，dlsym 就能找到。
void *kk_ios_gl_proc(const char *name) { return dlsym(RTLD_DEFAULT, name); }

/// glFlush 足够让同一 GPU 上的 Metal 看到 IOSurface 的新内容（驱动按
/// IOSurface 做跨 API 同步，SPIKE-004 §2 实测）。
void kk_ios_gl_flush(void) { glFlush(); }

typedef struct {
    CVPixelBufferRef pixbuf;
    CVOpenGLESTextureRef gltex;
    GLuint fbo;
} KkTarget;

void kk_ios_target_free(void *target) {
    KkTarget *t = target;
    if (!t) return;
    if (t->fbo) glDeleteFramebuffers(1, &t->fbo);
    if (t->gltex) CFRelease(t->gltex);
    if (t->pixbuf) CFRelease(t->pixbuf);
    free(t);
    if (g_gl_cache) CVOpenGLESTextureCacheFlush(g_gl_cache, 0);
}

/// 建一张 w×h 的零拷贝目标，返回不透明指针；`fbo_out` 给 mpv。须在
/// `kk_ios_gl_init` 之后、上下文为当前时调用。
void *kk_ios_target_create(int w, int h, unsigned *fbo_out) {
    if (!g_gl_cache) return NULL;
    NSDictionary *attrs = @{
        (id)kCVPixelBufferIOSurfacePropertiesKey : @{},
        (id)kCVPixelBufferMetalCompatibilityKey : @YES,
        (id)kCVPixelBufferOpenGLESCompatibilityKey : @YES,
    };
    KkTarget *t = calloc(1, sizeof *t);
    CVReturn r = CVPixelBufferCreate(NULL, w, h, kCVPixelFormatType_32BGRA, (__bridge CFDictionaryRef)attrs,
                                     &t->pixbuf);
    if (r != kCVReturnSuccess) {
        kk_log([NSString stringWithFormat:@"CVPixelBufferCreate %d", r]);
        free(t);
        return NULL;
    }
    // 内部格式 RGBA、外部 BGRA：GLES 上 IOSurface 纹理的固定写法。
    r = CVOpenGLESTextureCacheCreateTextureFromImage(NULL, g_gl_cache, t->pixbuf, NULL, GL_TEXTURE_2D, GL_RGBA, w,
                                                     h, GL_BGRA_EXT, GL_UNSIGNED_BYTE, 0, &t->gltex);
    if (r != kCVReturnSuccess) {
        kk_log([NSString stringWithFormat:@"CVOpenGLESTextureCacheCreateTextureFromImage %d", r]);
        kk_ios_target_free(t);
        return NULL;
    }
    GLuint name = CVOpenGLESTextureGetName(t->gltex);
    glBindTexture(GL_TEXTURE_2D, name);
    glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_MIN_FILTER, GL_LINEAR);
    glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_MAG_FILTER, GL_LINEAR);
    glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_WRAP_S, GL_CLAMP_TO_EDGE);
    glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_WRAP_T, GL_CLAMP_TO_EDGE);
    glBindTexture(GL_TEXTURE_2D, 0);
    glGenFramebuffers(1, &t->fbo);
    glBindFramebuffer(GL_FRAMEBUFFER, t->fbo);
    glFramebufferTexture2D(GL_FRAMEBUFFER, GL_COLOR_ATTACHMENT0, GL_TEXTURE_2D, name, 0);
    GLenum status = glCheckFramebufferStatus(GL_FRAMEBUFFER);
    glBindFramebuffer(GL_FRAMEBUFFER, 0);
    if (status != GL_FRAMEBUFFER_COMPLETE) {
        kk_log([NSString stringWithFormat:@"FBO status 0x%x", status]);
        kk_ios_target_free(t);
        return NULL;
    }
    *fbo_out = t->fbo;
    return t;
}

void *kk_ios_target_pixbuf(void *target) { return ((KkTarget *)target)->pixbuf; }

// ---------------------------------------------------------------------------
// 3. 画中画
// ---------------------------------------------------------------------------

typedef void (*KkPipPlayingFn)(int playing);
typedef void (*KkPipActiveFn)(int active);
static KkPipPlayingFn g_pip_playing;
static KkPipActiveFn g_pip_active;
static double g_duration = 0, g_position = 0;
static int g_paused = 0;

@interface KkPipDelegate : NSObject <AVPictureInPictureSampleBufferPlaybackDelegate,
                                     AVPictureInPictureControllerDelegate>
@end

@implementation KkPipDelegate
- (void)pictureInPictureController:(AVPictureInPictureController *)c setPlaying:(BOOL)playing {
    if (g_pip_playing) g_pip_playing(playing);
}
- (CMTimeRange)pictureInPictureControllerTimeRangeForPlayback:(AVPictureInPictureController *)c {
    // 直播（没有时长）给无限长的时间轴，PiP 窗口不显示进度条。
    if (g_duration <= 0) return CMTimeRangeMake(kCMTimeNegativeInfinity, kCMTimePositiveInfinity);
    // 时间轴以「现在」为基准往回推 position，PiP 窗口的进度条与 mpv 一致。
    CMTime now = CMClockGetTime(CMClockGetHostTimeClock());
    CMTime start = CMTimeSubtract(now, CMTimeMakeWithSeconds(g_position, 1000));
    return CMTimeRangeMake(start, CMTimeMakeWithSeconds(g_duration, 1000));
}
- (BOOL)pictureInPictureControllerIsPlaybackPaused:(AVPictureInPictureController *)c {
    return g_paused;
}
- (void)pictureInPictureController:(AVPictureInPictureController *)c
         didTransitionToRenderSize:(CMVideoDimensions)size {
}
- (void)pictureInPictureController:(AVPictureInPictureController *)c
                    skipByInterval:(CMTime)interval
                 completionHandler:(void (^)(void))done {
    done();
}
- (void)pictureInPictureControllerDidStartPictureInPicture:(AVPictureInPictureController *)c {
    if (g_pip_active) g_pip_active(1);
}
- (void)pictureInPictureController:(AVPictureInPictureController *)c
    failedToStartPictureInPictureWithError:(NSError *)e {
    kk_log([NSString stringWithFormat:@"画中画启动失败：%@", e]);
}
- (void)pictureInPictureControllerDidStopPictureInPicture:(AVPictureInPictureController *)c {
    if (g_pip_active) g_pip_active(0);
}
@end

static AVSampleBufferDisplayLayer *g_layer;
static AVPictureInPictureController *g_pip;
static KkPipDelegate *g_pip_delegate;

/// 装好画中画。PiP 要求源层挂在可见的视图树里，所以显示层放在根视图的左下角、
/// 只占 1×1 点（实验台用的是 160×90 的可见缩略图，产品里不该露出来）。
/// 返回 0 成功；-1 还没有窗口，-2 设备不支持。
int kk_ios_pip_setup(KkPipPlayingFn playing, KkPipActiveFn active) {
    if (g_pip) return 0;
    UIViewController *vc = kk_root_controller();
    UIView *root = vc.view;
    if (!root) return -1;
    if (!AVPictureInPictureController.isPictureInPictureSupported) return -2;
    g_pip_playing = playing;
    g_pip_active = active;
    g_layer = [AVSampleBufferDisplayLayer layer];
    g_layer.videoGravity = AVLayerVideoGravityResizeAspect;
    CGRect b = root.bounds;
    g_layer.frame = CGRectMake(0, b.size.height - 1, 1, 1);
    [root.layer addSublayer:g_layer];
    g_pip_delegate = [KkPipDelegate new];
    AVPictureInPictureControllerContentSource *src =
        [[AVPictureInPictureControllerContentSource alloc] initWithSampleBufferDisplayLayer:g_layer
                                                                           playbackDelegate:g_pip_delegate];
    g_pip = [[AVPictureInPictureController alloc] initWithContentSource:src];
    g_pip.delegate = g_pip_delegate;
    // 上滑回桌面时自动进小窗——这是用户真正会走的路径。
    g_pip.canStartPictureInPictureAutomaticallyFromInline = YES;
    return 0;
}

void kk_ios_pip_timeline(double position, double duration, int paused) {
    BOOL changed = g_paused != paused || fabs(g_duration - duration) > 0.5;
    g_position = position;
    g_duration = duration;
    g_paused = paused;
    if (changed && g_pip) [g_pip invalidatePlaybackState];
}

int kk_ios_pip_active(void) { return g_pip && g_pip.isPictureInPictureActive; }

/// 回前台时收起小窗，回到 app 内接着播。只停 PiP、不清显示层：视频还在播，
/// 下次退后台仍要能自动进小窗。
void kk_ios_pip_stop(void) {
    if (g_pip.isPictureInPictureActive) [g_pip stopPictureInPicture];
}

/// 没在播视频（离开播放页、停播）时清空显示层：层里没有帧，系统就不会在
/// 上滑回桌面时自动开出一个黑的小窗。
void kk_ios_pip_clear(void) {
    if (!g_layer) return;
    if (g_pip.isPictureInPictureActive) [g_pip stopPictureInPicture];
    [g_layer flushAndRemoveImage];
}

/// 把一帧 CVPixelBuffer 包成 CMSampleBuffer 送进显示层，立即显示。
void kk_ios_pip_enqueue(void *pixbuf) {
    if (!g_layer) return;
    if (g_layer.status == AVQueuedSampleBufferRenderingStatusFailed) {
        kk_log([NSString stringWithFormat:@"画中画显示层出错，重置：%@", g_layer.error]);
        [g_layer flush];
    }
    if (!g_layer.readyForMoreMediaData) return;
    CVPixelBufferRef pb = pixbuf;
    CMVideoFormatDescriptionRef fmt = NULL;
    if (CMVideoFormatDescriptionCreateForImageBuffer(NULL, pb, &fmt) != noErr) return;
    CMSampleTimingInfo timing = {kCMTimeInvalid, CMClockGetTime(CMClockGetHostTimeClock()), kCMTimeInvalid};
    CMSampleBufferRef sb = NULL;
    CMSampleBufferCreateReadyWithImageBuffer(NULL, pb, fmt, &timing, &sb);
    CFRelease(fmt);
    if (!sb) return;
    CFArrayRef atts = CMSampleBufferGetSampleAttachmentsArray(sb, YES);
    CFMutableDictionaryRef d = (CFMutableDictionaryRef)CFArrayGetValueAtIndex(atts, 0);
    CFDictionarySetValue(d, kCMSampleAttachmentKey_DisplayImmediately, kCFBooleanTrue);
    [g_layer enqueueSampleBuffer:sb];
    CFRelease(sb);
}

// ---------------------------------------------------------------------------
// 4. 剪贴板、系统分享、存相册
// ---------------------------------------------------------------------------

void kk_ios_clipboard_set(const char *text) {
    UIPasteboard.generalPasteboard.string = [NSString stringWithUTF8String:text ? text : ""];
}

/// 剪贴板里的文字；没有文字时返回 NULL。返回值用 `kk_ios_free` 释放。
char *kk_ios_clipboard_get(void) { return kk_strdup(UIPasteboard.generalPasteboard.string); }

/// 弹出系统分享面板。`text` 与 `file`（本地路径）可以只给一个，另一个传 NULL。
/// iPad 上分享面板是 popover，必须给锚点，否则 UIKit 直接抛异常。返回 0 成功。
int kk_ios_share(const char *text, const char *file) {
    UIViewController *vc = kk_root_controller();
    if (!vc) return -1;
    while (vc.presentedViewController) vc = vc.presentedViewController;
    NSMutableArray *items = [NSMutableArray array];
    if (text) [items addObject:[NSString stringWithUTF8String:text]];
    if (file) [items addObject:[NSURL fileURLWithPath:[NSString stringWithUTF8String:file]]];
    if (items.count == 0) return -2;
    UIActivityViewController *share = [[UIActivityViewController alloc] initWithActivityItems:items
                                                                       applicationActivities:nil];
    UIPopoverPresentationController *pop = share.popoverPresentationController;
    if (pop) {
        pop.sourceView = vc.view;
        CGRect b = vc.view.bounds;
        pop.sourceRect = CGRectMake(CGRectGetMidX(b), CGRectGetMidY(b), 1, 1);
        pop.permittedArrowDirections = 0;
    }
    [vc presentViewController:share animated:YES completion:nil];
    return 0;
}

@interface KkSaveTarget : NSObject
@end

@implementation KkSaveTarget
- (void)image:(UIImage *)image didFinishSavingWithError:(NSError *)error contextInfo:(void *)info {
    if (error) kk_log([NSString stringWithFormat:@"存相册失败：%@", error]);
}
@end

/// 把一张本地图片存进相册（要 Info.plist 的 NSPhotoLibraryAddUsageDescription）。
/// 系统异步写入，这里只报「读不出图片」这类同步错误；用户拒绝授权时系统
/// 自己提示，结果只进日志。返回 0 表示已交给系统。
int kk_ios_save_image(const char *path) {
    static KkSaveTarget *target;
    if (!target) target = [KkSaveTarget new];
    // 先整份读进内存：`imageWithContentsOfFile` 是懒加载的，调用方存完就删临时文件。
    NSData *data = [NSData dataWithContentsOfFile:[NSString stringWithUTF8String:path]];
    UIImage *image = data ? [UIImage imageWithData:data] : nil;
    if (!image) return -1;
    UIImageWriteToSavedPhotosAlbum(image, target, @selector(image:didFinishSavingWithError:contextInfo:), NULL);
    return 0;
}

// ---------------------------------------------------------------------------
// 5. 常亮、屏幕方向、安全区（#448 的系统界面规则在 iOS 上的落点）
// ---------------------------------------------------------------------------

/// 播放时屏幕常亮（Android 的 FLAG_KEEP_SCREEN_ON）。
void kk_ios_set_idle_timer_disabled(int disabled) {
    UIApplication.sharedApplication.idleTimerDisabled = disabled != 0;
}

/// 请系统按新的允许方向转屏。`mask` 是 UIInterfaceOrientationMask。
///
/// 允许方向本身由 winit 的视图控制器给（Rust 侧先调 `set_valid_orientations`）；
/// winit 改完只调 `attemptRotationToDeviceOrientation`，那在 iOS 16 起不再转屏，
/// 所以这里再补 iOS 16 的两步：让控制器重读允许方向，再请场景转到其中之一。
/// 允许的方向里已含当前方向时系统不转，正合「Any 不强制」的语义。
void kk_ios_request_orientation(unsigned long mask) {
    UIViewController *vc = kk_root_controller();
    if (!vc) return;
    [vc setNeedsUpdateOfSupportedInterfaceOrientations];
    UIWindowScene *scene = vc.view.window.windowScene;
    if (!scene) return;
    UIWindowSceneGeometryPreferencesIOS *prefs =
        [[UIWindowSceneGeometryPreferencesIOS alloc] initWithInterfaceOrientations:mask];
    [scene requestGeometryUpdateWithPreferences:prefs
                                   errorHandler:^(NSError *error) {
                                       kk_log([NSString stringWithFormat:@"转屏失败：%@", error]);
                                   }];
}

/// 安全区（#813），单位 pt（= Slint 的逻辑像素）：上、左、下、右。
typedef void (*KkSafeAreaFn)(double top, double left, double bottom, double right);

/// 探针视图：铺满根视图、不画东西、不吃点击，只为拿 `safeAreaInsetsDidChange`。
///
/// 为什么不直接用 Slint 的 `safe-area-insets`：Slint 的 winit 后端只在窗口尺寸
/// 变化（winit 的 `layoutSubviews`）时重算，而转屏时那一刻 UIKit 的安全区还是
/// 竖屏的；之后安全区单独变化（转屏动画落定、藏状态栏 / Home 条）窗口尺寸不变，
/// Slint 不再刷新，全屏横屏一直停在竖屏的「上 62 / 下 34」。winit 的视图控制器
/// 是它自己的类，不好覆写 `viewSafeAreaInsetsDidChange`，所以挂一个子视图来听。
@interface KkSafeAreaProbe : UIView
@property(nonatomic) KkSafeAreaFn fn;
@end

@implementation KkSafeAreaProbe
- (void)safeAreaInsetsDidChange {
    [super safeAreaInsetsDidChange];
    [self report];
}
- (void)report {
    UIEdgeInsets e = self.safeAreaInsets;
    if (self.fn) self.fn(e.top, e.left, e.bottom, e.right);
}
@end

static KkSafeAreaProbe *g_safe_probe;

static void kk_attach_safe_probe(KkSafeAreaFn fn, int tries) {
    UIViewController *vc = kk_root_controller();
    if (!vc) {
        // 窗口要等事件循环跑起来、winit 收到 resumed 才建；没建好就稍后再试。
        if (tries <= 0) {
            kk_log(@"安全区探针没挂上：找不到根视图控制器");
            return;
        }
        dispatch_after(dispatch_time(DISPATCH_TIME_NOW, (int64_t)(0.2 * NSEC_PER_SEC)),
                       dispatch_get_main_queue(), ^{ kk_attach_safe_probe(fn, tries - 1); });
        return;
    }
    g_safe_probe = [[KkSafeAreaProbe alloc] initWithFrame:vc.view.bounds];
    g_safe_probe.fn = fn;
    g_safe_probe.userInteractionEnabled = NO;
    g_safe_probe.backgroundColor = nil;
    g_safe_probe.autoresizingMask = UIViewAutoresizingFlexibleWidth | UIViewAutoresizingFlexibleHeight;
    // 放最底层：没有内容、不参与合成之外的任何事，不挡画中画层与音量视图。
    [vc.view insertSubview:g_safe_probe atIndex:0];
    // 挂上时先报一次当前值：之后只在变化时才回调。
    [g_safe_probe report];
}

/// 开始听安全区变化。主线程上调，重复调只挂一次；`fn` 在主线程上被调。
void kk_ios_observe_safe_area(KkSafeAreaFn fn) {
    static BOOL started = NO;
    if (started || !fn) return;
    started = YES;
    kk_attach_safe_probe(fn, 50);
}

// ---------------------------------------------------------------------------
// 6. 选文件、存文件（Android 的 SAF 在 iOS 上的对应）
// ---------------------------------------------------------------------------
//
// 都是异步的：弹出控制器就返回，结果经回调交回 Rust（主线程）。同一时间只有
// 一个选择器（Rust 那边也只留一个回调槽），代理对象挂在静态变量上保活。

/// 选好的文件路径（`count` 个）；取消时 `count` 为 -1。路径在回调期间有效。
typedef void (*KkPickedFn)(const char *const *paths, int count);
/// 0 已存、1 取消、2 失败。
typedef void (*KkExportedFn)(int status);

static UIViewController *kk_top_controller(void) {
    UIViewController *vc = kk_root_controller();
    while (vc.presentedViewController) vc = vc.presentedViewController;
    return vc;
}

static void kk_deliver_paths(KkPickedFn fn, NSArray<NSString *> *paths) {
    if (!paths) {
        fn(NULL, -1);
        return;
    }
    const char **c = calloc(paths.count ? paths.count : 1, sizeof(char *));
    for (NSUInteger i = 0; i < paths.count; i++) c[i] = paths[i].UTF8String;
    fn(c, (int)paths.count);
    free(c);
}

@interface KkPicker : NSObject <UIDocumentPickerDelegate, PHPickerViewControllerDelegate>
@property(nonatomic) KkPickedFn picked;
@property(nonatomic) KkExportedFn exported;
@end

static KkPicker *g_picker;

@implementation KkPicker
// 文件 App（UIDocumentPicker）：`asCopy:YES` 时系统已把文件拷进本应用的
// 临时目录，路径直接可读。
- (void)documentPicker:(UIDocumentPickerViewController *)c didPickDocumentsAtURLs:(NSArray<NSURL *> *)urls {
    if (self.exported) {
        self.exported(0);
    } else if (self.picked) {
        NSMutableArray *paths = [NSMutableArray array];
        for (NSURL *u in urls) [paths addObject:u.path];
        kk_deliver_paths(self.picked, paths.count ? paths : nil);
    }
    g_picker = nil;
}

- (void)documentPickerWasCancelled:(UIDocumentPickerViewController *)c {
    if (self.exported) self.exported(1);
    else if (self.picked) kk_deliver_paths(self.picked, nil);
    g_picker = nil;
}

// 相册（PHPicker）：结果只是 item provider，要逐个导出成文件。系统给的临时
// 文件只在完成回调里有效，所以拷进自己的临时目录；下滑关掉时 results 为空。
- (void)picker:(PHPickerViewController *)picker didFinishPicking:(NSArray<PHPickerResult *> *)results {
    [picker dismissViewControllerAnimated:YES completion:nil];
    KkPickedFn fn = self.picked;
    g_picker = nil;
    if (results.count == 0) {
        kk_deliver_paths(fn, nil);
        return;
    }
    NSString *dir = [NSTemporaryDirectory() stringByAppendingPathComponent:
                                                [@"picked/" stringByAppendingString:NSUUID.UUID.UUIDString]];
    [NSFileManager.defaultManager createDirectoryAtPath:dir withIntermediateDirectories:YES attributes:nil error:nil];
    NSMutableArray *slots = [NSMutableArray array];
    for (NSUInteger i = 0; i < results.count; i++) [slots addObject:NSNull.null];
    dispatch_group_t group = dispatch_group_create();
    for (NSUInteger i = 0; i < results.count; i++) {
        NSItemProvider *provider = results[i].itemProvider;
        NSString *type = nil;
        for (NSString *t in provider.registeredTypeIdentifiers) {
            UTType *ut = [UTType typeWithIdentifier:t];
            if (ut && [ut conformsToType:UTTypeImage]) {
                type = t;
                break;
            }
        }
        if (!type) continue;
        dispatch_group_enter(group);
        [provider loadFileRepresentationForTypeIdentifier:type
                                        completionHandler:^(NSURL *url, NSError *error) {
                                            if (url) {
                                                // 序号打头：多选时同名（IMG_0001.jpg）不互相覆盖。
                                                NSString *name = [NSString stringWithFormat:@"%lu-%@",
                                                                                            (unsigned long)i,
                                                                                            url.lastPathComponent];
                                                NSString *dst = [dir stringByAppendingPathComponent:name];
                                                NSError *e = nil;
                                                if ([NSFileManager.defaultManager copyItemAtPath:url.path
                                                                                          toPath:dst
                                                                                           error:&e]) {
                                                    @synchronized(slots) {
                                                        slots[i] = dst;
                                                    }
                                                } else {
                                                    kk_log([NSString stringWithFormat:@"拷贝选中的图片失败：%@", e]);
                                                }
                                            } else {
                                                kk_log([NSString stringWithFormat:@"读取选中的图片失败：%@", error]);
                                            }
                                            dispatch_group_leave(group);
                                        }];
    }
    dispatch_group_notify(group, dispatch_get_main_queue(), ^{
        NSMutableArray *paths = [NSMutableArray array];
        for (id p in slots)
            if (p != NSNull.null) [paths addObject:p];
        kk_deliver_paths(fn, paths.count ? paths : nil);
    });
}
@end

/// 选文件。`images` 非 0 时从相册选（HEIC 由系统转成 JPEG），否则从文件 App
/// 选任意文件（同 Android：扩展名过滤在 iOS 上同样认不准，内容对不对由调用方判）。
/// 返回 0 表示已弹出；非 0 时不会回调。
int kk_ios_pick(int images, int multiple, KkPickedFn fn) {
    UIViewController *vc = kk_top_controller();
    if (!vc) return -1;
    if (g_picker) return -2;
    g_picker = [KkPicker new];
    g_picker.picked = fn;
    if (images) {
        PHPickerConfiguration *config = [PHPickerConfiguration new];
        config.filter = PHPickerFilter.imagesFilter;
        config.selectionLimit = multiple ? 0 : 1;
        config.preferredAssetRepresentationMode = PHPickerConfigurationAssetRepresentationModeCompatible;
        PHPickerViewController *picker = [[PHPickerViewController alloc] initWithConfiguration:config];
        picker.delegate = g_picker;
        [vc presentViewController:picker animated:YES completion:nil];
    } else {
        UIDocumentPickerViewController *picker =
            [[UIDocumentPickerViewController alloc] initForOpeningContentTypes:@[ UTTypeItem ] asCopy:YES];
        picker.allowsMultipleSelection = multiple != 0;
        picker.delegate = g_picker;
        [vc presentViewController:picker animated:YES completion:nil];
    }
    return 0;
}

/// 「存储到文件」：把已写好的本地文件 `path` 交给文件 App，由用户选位置。
/// 系统拷走一份，调用方在回调之后可以删 `path`。返回 0 表示已弹出。
int kk_ios_export(const char *path, KkExportedFn fn) {
    UIViewController *vc = kk_top_controller();
    if (!vc) return -1;
    if (g_picker) return -2;
    g_picker = [KkPicker new];
    g_picker.exported = fn;
    NSURL *url = [NSURL fileURLWithPath:[NSString stringWithUTF8String:path]];
    UIDocumentPickerViewController *picker = [[UIDocumentPickerViewController alloc] initForExportingURLs:@[ url ]
                                                                                                  asCopy:YES];
    picker.delegate = g_picker;
    [vc presentViewController:picker animated:YES completion:nil];
    return 0;
}

// ---------------------------------------------------------------------------
// 系统音量（#757 第 8 项）
// ---------------------------------------------------------------------------
//
// iOS 没有设系统音量的公开接口，通行做法（基线 v0.1.0 用的音量插件
// 同此）是放一个看不见的 MPVolumeView、改它里面那根 UISlider。MPVolumeView 在
// 窗口里时系统也不弹音量 HUD（基线 `showSystemUI(false)`）。读数与变化监听走
// AVAudioSession 的 outputVolume（KVO）。

typedef void (*KkVolumeFn)(float);

@interface KkVolumeObserver : NSObject
@property(nonatomic) KkVolumeFn fn;
@end

@implementation KkVolumeObserver
- (void)observeValueForKeyPath:(NSString *)keyPath
                      ofObject:(id)object
                        change:(NSDictionary *)change
                       context:(void *)context {
    if (self.fn) self.fn(AVAudioSession.sharedInstance.outputVolume);
}
@end

static MPVolumeView *g_volume_view;
static KkVolumeObserver *g_volume_observer;

static UISlider *kk_volume_slider(void) {
    if (!g_volume_view) {
        g_volume_view = [[MPVolumeView alloc] initWithFrame:CGRectMake(-2000, -2000, 1, 1)];
        g_volume_view.alpha = 0.01;
    }
    if (!g_volume_view.superview) {
        UIViewController *vc = kk_root_controller();
        if (vc) [vc.view addSubview:g_volume_view];
    }
    for (UIView *v in g_volume_view.subviews) {
        if ([v isKindOfClass:UISlider.class]) return (UISlider *)v;
    }
    return nil;
}

/// 0..1。
float kk_ios_system_volume(void) { return AVAudioSession.sharedInstance.outputVolume; }

void kk_ios_set_system_volume(float volume) {
    float v = volume < 0 ? 0 : volume > 1 ? 1 : volume;
    dispatch_async(dispatch_get_main_queue(), ^{
        UISlider *slider = kk_volume_slider();
        if (!slider) {
            kk_log(@"设系统音量失败：没找到 MPVolumeView 的滑块");
            return;
        }
        [slider setValue:v animated:NO];
        [slider sendActionsForControlEvents:UIControlEventValueChanged];
    });
}

/// 只注册一次；`fn` 在主线程上被调。
void kk_ios_observe_system_volume(KkVolumeFn fn) {
    if (g_volume_observer) return;
    g_volume_observer = [KkVolumeObserver new];
    g_volume_observer.fn = fn;
    [AVAudioSession.sharedInstance addObserver:g_volume_observer
                                    forKeyPath:@"outputVolume"
                                       options:NSKeyValueObservingOptionNew
                                       context:NULL];
    // 先把 MPVolumeView 挂进窗口：不在窗口里时按音量键会弹系统 HUD。
    kk_volume_slider();
}

// ---------------------------------------------------------------------------
// 插帧（#219）：显示刷新驱动、刷新率请求、温控
// ---------------------------------------------------------------------------
//
// 插帧要按屏幕刷新出帧，而且要向系统要帧率（ProMotion 上
// 60 档要 60 或 120 Hz）。iOS 上这只能经 CADisplayLink.preferredFrameRateRange，
// 所以起一个 display link：每次刷新回调 Rust（催 Slint 画下一帧），顺带报系统
// 实际给的帧间隔。由 `spikes/slint-ios` 的 SpikeTicker 收来（iPhone 16 Pro Max
// 上验过）。ProMotion 还要 Info.plist 的 CADisableMinimumFrameDurationOnPhone。

typedef void (*KkTickFn)(double interval);

@interface KkTicker : NSObject
@property(nonatomic) KkTickFn fn;
@property(nonatomic, strong) CADisplayLink *link;
@end

@implementation KkTicker
- (void)tick:(CADisplayLink *)link {
    if (self.fn) self.fn(link.targetTimestamp - link.timestamp);
}
@end

static KkTicker *g_ticker;

/// `rate > 0`：起 display link（或改速率）并按它请求帧率；`rate <= 0`：停掉。
/// 主线程上调用；`fn` 在主线程上被调。
void kk_ios_displaylink_set(float rate, KkTickFn fn) {
    if (rate <= 0) {
        if (g_ticker) g_ticker.link.paused = YES;
        return;
    }
    if (!g_ticker) {
        g_ticker = [KkTicker new];
        g_ticker.link = [CADisplayLink displayLinkWithTarget:g_ticker selector:@selector(tick:)];
        [g_ticker.link addToRunLoop:NSRunLoop.mainRunLoop forMode:NSRunLoopCommonModes];
    }
    g_ticker.fn = fn;
    // 上下限都钉在 rate：给 (rate/2, rate) 时 iPhone 16 Pro Max 上系统时不时挑
    // 40 Hz，刷新率在 40/60 之间来回跳，回退控制器把 40 Hz 的间隔当成掉帧
    // （#219 spike 实测）。
    g_ticker.link.preferredFrameRateRange = CAFrameRateRangeMake(rate, rate, rate);
    g_ticker.link.paused = NO;
}

/// 屏幕的最高刷新率（ProMotion 机型 120）。
int kk_ios_screen_max_fps(void) { return (int)UIScreen.mainScreen.maximumFramesPerSecond; }

/// NSProcessInfo.thermalState：0 nominal、1 fair、2 serious、3 critical。
int kk_ios_thermal_state(void) { return (int)NSProcessInfo.processInfo.thermalState; }
