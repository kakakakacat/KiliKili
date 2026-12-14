// Apple 播放输出（ADR-017，#784）。UI 线程只改图层几何；出帧与显示时钟
// 属于独立线程。iOS 的 EAGL 与 macOS 的 CGL 共用 IOSurface 交接，不做 CPU 读回。
#import <TargetConditionals.h>
#import <Foundation/Foundation.h>
#import <QuartzCore/QuartzCore.h>
#import <Metal/Metal.h>
#import <CoreVideo/CoreVideo.h>
#import <AVFoundation/AVFoundation.h>
#import <IOSurface/IOSurfaceRef.h>
#import <dlfcn.h>
#import <stdatomic.h>
#if TARGET_OS_IPHONE
#import <UIKit/UIKit.h>
#import <OpenGLES/EAGL.h>
#import <OpenGLES/ES3/gl.h>
#import <OpenGLES/ES3/glext.h>
#else
#define GL_SILENCE_DEPRECATION
#import <AppKit/AppKit.h>
#import <OpenGL/OpenGL.h>
#import <OpenGL/gl3.h>
#endif

void kk_apple_cf_release(void *r) { if (r) CFRelease(r); }

// 池只由渲染线程访问。CVPixelBufferPool 只有在所有显示端引用都释放后才复用
// IOSurface；固定三张轮换不足以证明 Slint / 系统合成器已经读完。
static CVPixelBufferPoolRef g_pool;
static int g_width, g_height;
static CVReturn kk_pixel_buffer(int w, int h, NSDictionary *extra, CVPixelBufferRef *out) {
    if (!g_pool || g_width != w || g_height != h) {
        if (g_pool) CFRelease(g_pool);
        g_pool = NULL;
        NSMutableDictionary *attrs = [extra mutableCopy];
        attrs[(id)kCVPixelBufferWidthKey] = @(w);
        attrs[(id)kCVPixelBufferHeightKey] = @(h);
        attrs[(id)kCVPixelBufferPixelFormatTypeKey] = @(kCVPixelFormatType_32BGRA);
        CVReturn r = CVPixelBufferPoolCreate(NULL, NULL, (__bridge CFDictionaryRef)attrs, &g_pool);
        if (r != kCVReturnSuccess) return r;
        g_width = w; g_height = h;
    }
    // 显示端堵住时丢这一帧，不能让缓冲池无界增长。
    NSDictionary *limits = @{(id)kCVPixelBufferPoolAllocationThresholdKey: @8};
    return CVPixelBufferPoolCreatePixelBufferWithAuxAttributes(NULL, g_pool,
        (__bridge CFDictionaryRef)limits, out);
}
/// 把 CVPixelBuffer（BGRA）包成 Slint 能吃的 MTLTexture。返回 +1 的 id<MTLTexture>；
/// `keep_out` 是要一直活到 GPU 用完为止的引用（+1，CFRelease 释放）。
///
/// Slint 的 `Image::try_from(wgpu::Texture)` 只收 Rgba8Unorm，而 CoreVideo / GLES
/// 这边只有 BGRA。办法是在同一块 IOSurface 上建一张 **RGBA8Unorm** 纹理
/// （按 RGBA 解读 BGRA 的字节，R/B 是反的），再在其上建一个 B↔R 互换的
/// swizzle 视图。视图的格式是真的 RGBA8Unorm，Skia 验格式也过得去；采样
/// 出来的颜色是对的；全程不拷贝像素（SPIKE-004 实验台踩过 BGRA 谎报格式的坑）。
void *kk_apple_mtl_texture(void *pixbuf, void *mtl_device, void **keep_out) {
    CVPixelBufferRef pb = pixbuf;
    IOSurfaceRef surface = CVPixelBufferGetIOSurface(pb);
    if (!surface) {
        NSLog(@"pixbuf 没有 IOSurface");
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
        NSLog(@"newTextureWithDescriptor:iosurface: 失败");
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
        NSLog(@"swizzle 视图失败");
        return NULL;
    }
    *keep_out = (void *)CFRetain(pb);
    return (__bridge_retained void *)view;
}


#if TARGET_OS_IPHONE
static EAGLContext *g_gl;
static CVOpenGLESTextureCacheRef g_gl_cache;

/// 建 mpv 专用的 GLES3 上下文并设为当前（只建一次）。Slint 在 iOS 上用 Metal，
/// 没有 GL 上下文可借；mpv 的 render API 在 iOS 上只有 GLES（mpv 0.39）。
int kk_apple_gl_init(void) {
    if (g_gl) return [EAGLContext setCurrentContext:g_gl] ? 0 : -1;
    g_gl = [[EAGLContext alloc] initWithAPI:kEAGLRenderingAPIOpenGLES3];
    if (!g_gl || ![EAGLContext setCurrentContext:g_gl]) {
        g_gl = nil;
        return -1;
    }
    CVReturn r = CVOpenGLESTextureCacheCreate(NULL, NULL, g_gl, NULL, &g_gl_cache);
    if (r != kCVReturnSuccess) return -2;
    NSLog(@"%@", [NSString stringWithFormat:@"GL %s | %s", glGetString(GL_RENDERER), glGetString(GL_VERSION)]);
    return 0;
}

int kk_apple_gl_make_current(void) { return g_gl && [EAGLContext setCurrentContext:g_gl] ? 0 : -1; }

/// mpv 的 get_proc_address：OpenGLES.framework 已链进来，dlsym 就能找到。
void *kk_apple_gl_proc(const char *name) { return dlsym(RTLD_DEFAULT, name); }

typedef struct {
    CVPixelBufferRef pixbuf;
    CVOpenGLESTextureRef gltex;
    GLuint fbo;
} KkTarget;

void kk_apple_target_free(void *target) {
    KkTarget *t = target;
    if (!t) return;
    if (t->fbo) glDeleteFramebuffers(1, &t->fbo);
    if (t->gltex) CFRelease(t->gltex);
    if (t->pixbuf) CFRelease(t->pixbuf);
    free(t);
    if (g_gl_cache) CVOpenGLESTextureCacheFlush(g_gl_cache, 0);
}

/// 建一张 w×h 的零拷贝目标，返回不透明指针；`fbo_out` 给 mpv。须在
/// `kk_apple_gl_init` 之后、上下文为当前时调用。
void *kk_apple_target_create(int w, int h, unsigned *fbo_out) {
    @autoreleasepool {
    if (!g_gl_cache) return NULL;
    NSDictionary *attrs = @{
        (id)kCVPixelBufferIOSurfacePropertiesKey : @{},
        (id)kCVPixelBufferMetalCompatibilityKey : @YES,
        (id)kCVPixelBufferOpenGLESCompatibilityKey : @YES,
    };
    KkTarget *t = calloc(1, sizeof *t);
    CVReturn r = kk_pixel_buffer(w, h, attrs, &t->pixbuf);
    if (r != kCVReturnSuccess) {
        NSLog(@"%@", [NSString stringWithFormat:@"CVPixelBufferCreate %d", r]);
        free(t);
        return NULL;
    }
    // 内部格式 RGBA、外部 BGRA：GLES 上 IOSurface 纹理的固定写法。
    r = CVOpenGLESTextureCacheCreateTextureFromImage(NULL, g_gl_cache, t->pixbuf, NULL, GL_TEXTURE_2D, GL_RGBA, w,
                                                     h, GL_BGRA_EXT, GL_UNSIGNED_BYTE, 0, &t->gltex);
    if (r != kCVReturnSuccess) {
        NSLog(@"%@", [NSString stringWithFormat:@"CVOpenGLESTextureCacheCreateTextureFromImage %d", r]);
        kk_apple_target_free(t);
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
        NSLog(@"%@", [NSString stringWithFormat:@"FBO status 0x%x", status]);
        kk_apple_target_free(t);
        return NULL;
    }
    *fbo_out = t->fbo;
    return t;
    }
}

void *kk_apple_target_pixbuf(void *target) { return ((KkTarget *)target)->pixbuf; }


#else

static CGLContextObj g_gl;
int kk_apple_gl_init(void) {
    CGLPixelFormatAttribute attrs[] = {kCGLPFAOpenGLProfile, (CGLPixelFormatAttribute)kCGLOGLPVersion_3_2_Core,
        kCGLPFAAccelerated, (CGLPixelFormatAttribute)0};
    CGLPixelFormatObj fmt = NULL; GLint count = 0;
    if (CGLChoosePixelFormat(attrs, &fmt, &count) != kCGLNoError || !fmt) return -1;
    CGLError err = CGLCreateContext(fmt, NULL, &g_gl);
    CGLReleasePixelFormat(fmt);
    if (err != kCGLNoError) return -2;
    return CGLSetCurrentContext(g_gl) == kCGLNoError ? 0 : -3;
}
int kk_apple_gl_make_current(void) { return CGLSetCurrentContext(g_gl) == kCGLNoError ? 0 : -1; }
void *kk_apple_gl_proc(const char *name) { return dlsym(RTLD_DEFAULT, name); }
typedef struct { CVPixelBufferRef pixbuf; GLuint texture, fbo; } KkTarget;
void kk_apple_target_free(void *raw) {
    KkTarget *t = raw;
    if (!t) return;
    if (t->fbo) glDeleteFramebuffers(1, &t->fbo);
    if (t->texture) glDeleteTextures(1, &t->texture);
    if (t->pixbuf) CFRelease(t->pixbuf);
    free(t);
}
void *kk_apple_target_create(int w, int h, unsigned *fbo_out) {
    @autoreleasepool {
    KkTarget *t = calloc(1, sizeof *t);
    NSDictionary *attrs = @{(id)kCVPixelBufferIOSurfacePropertiesKey: @{},
        (id)kCVPixelBufferMetalCompatibilityKey: @YES, (id)kCVPixelBufferOpenGLCompatibilityKey: @YES};
    if (kk_pixel_buffer(w, h, attrs, &t->pixbuf) != kCVReturnSuccess) { free(t); return NULL; }
    glGenTextures(1, &t->texture);
    glBindTexture(GL_TEXTURE_RECTANGLE, t->texture);
    if (CGLTexImageIOSurface2D(g_gl, GL_TEXTURE_RECTANGLE, GL_RGBA8, w, h,
        GL_BGRA, GL_UNSIGNED_INT_8_8_8_8_REV, CVPixelBufferGetIOSurface(t->pixbuf), 0) != kCGLNoError) {
        kk_apple_target_free(t); return NULL;
    }
    glGenFramebuffers(1, &t->fbo);
    glBindFramebuffer(GL_FRAMEBUFFER, t->fbo);
    glFramebufferTexture2D(GL_FRAMEBUFFER, GL_COLOR_ATTACHMENT0, GL_TEXTURE_RECTANGLE, t->texture, 0);
    if (glCheckFramebufferStatus(GL_FRAMEBUFFER) != GL_FRAMEBUFFER_COMPLETE) {
        kk_apple_target_free(t); return NULL;
    }
    *fbo_out = t->fbo;
    return t;
    }
}
void *kk_apple_target_pixbuf(void *raw) { return ((KkTarget *)raw)->pixbuf; }

#endif

// 显示时钟在渲染线程上安装。主线程忙时不依赖它派发 tick。
typedef void (*KkTick)(double);
static CFRunLoopRef g_loop;
static CFRunLoopSourceRef g_source;
static KkTick g_tick;
static void kk_noop(void *info) { (void)info; }
void kk_apple_wake(void) {
    if (g_source && g_loop) { CFRunLoopSourceSignal(g_source); CFRunLoopWakeUp(g_loop); }
}
#if TARGET_OS_IPHONE
@interface KkVideoClock : NSObject
@property(nonatomic, strong) CADisplayLink *link;
@end
@implementation KkVideoClock
- (void)tick:(CADisplayLink *)link {
    if (g_tick) g_tick(link.targetTimestamp - link.timestamp);
    kk_apple_wake();
}
@end
static KkVideoClock *g_clock;
#else
static CVDisplayLinkRef g_clock;
static CVReturn kk_tick(CVDisplayLinkRef link, const CVTimeStamp *now, const CVTimeStamp *out,
    CVOptionFlags inFlags, CVOptionFlags *outFlags, void *context) {
    (void)link; (void)now; (void)inFlags; (void)outFlags; (void)context;
    double interval = out->videoTimeScale > 0 ? (double)out->videoRefreshPeriod / out->videoTimeScale : 1.0 / 60;
    if (g_tick) g_tick(interval);
    kk_apple_wake();
    return kCVReturnSuccess;
}
#endif
int kk_apple_clock_init(KkTick tick) {
    g_tick = tick;
    g_loop = (CFRunLoopRef)CFRetain(CFRunLoopGetCurrent());
    CFRunLoopSourceContext ctx = {0}; ctx.perform = kk_noop;
    g_source = CFRunLoopSourceCreate(NULL, 0, &ctx);
    CFRunLoopAddSource(g_loop, g_source, kCFRunLoopDefaultMode);
#if TARGET_OS_IPHONE
    g_clock = [KkVideoClock new];
    g_clock.link = [CADisplayLink displayLinkWithTarget:g_clock selector:@selector(tick:)];
    g_clock.link.paused = YES;
    [g_clock.link addToRunLoop:NSRunLoop.currentRunLoop forMode:NSDefaultRunLoopMode];
#else
    if (CVDisplayLinkCreateWithActiveCGDisplays(&g_clock) != kCVReturnSuccess) return -1;
    CVDisplayLinkSetOutputCallback(g_clock, kk_tick, NULL);
#endif
    return 0;
}
void kk_apple_clock_set(float rate) {
    static float last_rate = -1;
    if (rate == last_rate) return;
    last_rate = rate;
#if TARGET_OS_IPHONE
    g_clock.link.paused = rate <= 0;
    if (rate > 0) g_clock.link.preferredFrameRateRange = CAFrameRateRangeMake(rate, rate, rate);
#else
    if (rate > 0 && !CVDisplayLinkIsRunning(g_clock)) CVDisplayLinkStart(g_clock);
    if (rate <= 0 && CVDisplayLinkIsRunning(g_clock)) CVDisplayLinkStop(g_clock);
#endif
}
void kk_apple_wait(void) {
    @autoreleasepool { CFRunLoopRunInMode(kCFRunLoopDefaultMode, 3600, true); }
}

// 所有几何变更与挂树只在 UI 线程；renderer 的入队不经过主线程。
@protocol KkVideoRenderer <AVQueuedSampleBufferRendering>
@property(nonatomic, readonly) AVQueuedSampleBufferRenderingStatus status;
@end
static AVSampleBufferDisplayLayer *g_video;
static _Atomic(uintptr_t) g_renderer;
static _Atomic(uint64_t) g_seq, g_enqueued;
static uint64_t g_present_seq;
static unsigned g_presents;
static CALayer *g_metal;
static CALayer *kk_find_metal(CALayer *layer) {
    if ([layer isKindOfClass:CAMetalLayer.class]) return layer;
    for (CALayer *child in layer.sublayers) {
        CALayer *found = kk_find_metal(child);
        if (found) return found;
    }
    return nil;
}
int kk_apple_layer_setup(void *raw_view) {
#if TARGET_OS_IPHONE
    UIView *view = (__bridge UIView *)raw_view;
    view.opaque = NO;
    view.backgroundColor = UIColor.clearColor;
#else
    NSView *view = (__bridge NSView *)raw_view;
    view.window.opaque = NO;
    view.window.backgroundColor = NSColor.clearColor;
#endif
    CALayer *metal = kk_find_metal(view.layer);
    if (!metal || !metal.superlayer) return -1;
    metal.opaque = NO;
    if (!g_video) {
        g_video = [AVSampleBufferDisplayLayer layer];
        g_video.videoGravity = AVLayerVideoGravityResize;
        g_video.hidden = YES;
        id renderer;
        if (@available(iOS 17.0, macOS 14.0, *)) renderer = g_video.sampleBufferRenderer;
        else renderer = g_video;
        atomic_store(&g_renderer, (uintptr_t)(__bridge void *)renderer);
    }
    [g_video removeFromSuperlayer];
    [metal.superlayer insertSublayer:g_video below:metal];
    g_metal = metal;
    return 0;
}
void kk_apple_layer_set(uint64_t seq, float x, float y, float w, float h) {
    atomic_store(&g_seq, 0);
    atomic_store(&g_enqueued, 0);
    if (!g_video) return;
    [CATransaction begin]; [CATransaction setDisableActions:YES];
    if (seq) {
        CGRect b = g_metal.bounds;
        CGRect frame = CGRectMake(x, y, w, h);
        // 布局输入从窗口左上起算。macOS 的 CALayer 常用左下原点。
        if (!g_metal.geometryFlipped) frame.origin.y = b.size.height - y - h;
#if TARGET_OS_IPHONE
        frame.origin.y = y;
#endif
        g_video.frame = [g_metal convertRect:frame toLayer:g_metal.superlayer];
        g_video.hidden = NO;
    } else g_video.hidden = YES;
    [CATransaction commit];
    atomic_store(&g_seq, seq);
}
int kk_apple_layer_ready(uint64_t seq) {
    if (!seq || atomic_load(&g_enqueued) != seq) return 0;
    if (@available(iOS 17.4, macOS 14.4, *)) return g_video.readyForDisplay;
    // 老系统没有 readyForDisplay；先确认两次提交且显示队列未失败。
    return g_video.status == AVQueuedSampleBufferRenderingStatusRendering;
}
// 入队调用只来自渲染线程，图层及 renderer 安装后常驻；不写 UI 属性。
void kk_apple_present(void *raw) {
    uint64_t seq = atomic_load(&g_seq);
    id<KkVideoRenderer> renderer = (__bridge id<KkVideoRenderer>)(void *)atomic_load(&g_renderer);
    if (!seq || !renderer) return;
    @autoreleasepool {
        if ([renderer status] == AVQueuedSampleBufferRenderingStatusFailed) [renderer flush];
        if (![renderer isReadyForMoreMediaData]) return;
        CVPixelBufferRef pb = raw;
        CMVideoFormatDescriptionRef fmt = NULL;
        if (CMVideoFormatDescriptionCreateForImageBuffer(NULL, pb, &fmt) != noErr) return;
        CMSampleTimingInfo timing = {kCMTimeInvalid, CMClockGetTime(CMClockGetHostTimeClock()), kCMTimeInvalid};
        CMSampleBufferRef sb = NULL;
        CMSampleBufferCreateReadyWithImageBuffer(NULL, pb, fmt, &timing, &sb);
        CFRelease(fmt);
        if (!sb) return;
        CFArrayRef attachments = CMSampleBufferGetSampleAttachmentsArray(sb, YES);
        CFDictionarySetValue((CFMutableDictionaryRef)CFArrayGetValueAtIndex(attachments, 0),
            kCMSampleAttachmentKey_DisplayImmediately, kCFBooleanTrue);
        [renderer enqueueSampleBuffer:sb];
        CFRelease(sb);
        if (g_present_seq != seq) { g_present_seq = seq; g_presents = 0; }
        if (++g_presents >= 2 && atomic_load(&g_seq) == seq) atomic_store(&g_enqueued, seq);
    }
}
