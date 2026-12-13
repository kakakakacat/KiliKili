// #784 的原生边界验证：有显示端仍持有的缓冲不能被池复用，池须有上限，
// 且 CGL 写出的 IOSurface 能导入 Metal。只查正确性，不采样性能。
#import <AppKit/AppKit.h>
#import <CoreVideo/CoreVideo.h>
#import <Metal/Metal.h>
#define GL_SILENCE_DEPRECATION
#import <OpenGL/gl3.h>
#include <assert.h>
#include <stdatomic.h>
#include <stdint.h>

extern int kk_apple_gl_init(void);
extern void *kk_apple_target_create(int, int, unsigned *);
extern void *kk_apple_target_pixbuf(void *);
extern void kk_apple_target_free(void *);
extern void *kk_apple_mtl_texture(void *, void *, void **);
extern int kk_apple_clock_init(void (*)(double));
extern void kk_apple_clock_set(float);
extern void kk_apple_wait(void);

static atomic_bool ticked;
static void tick(double interval) { (void)interval; atomic_store(&ticked, true); }
static void check_pixel(CVPixelBufferRef pb, unsigned char b, unsigned char r) {
    CVPixelBufferLockBaseAddress(pb, kCVPixelBufferLock_ReadOnly);
    unsigned char *bytes = CVPixelBufferGetBaseAddress(pb);
    assert(bytes && bytes[0] == b && bytes[1] == 0 && bytes[2] == r && bytes[3] == 255);
    CVPixelBufferUnlockBaseAddress(pb, kCVPixelBufferLock_ReadOnly);
}
int main(void) {
    @autoreleasepool {
        assert(kk_apple_gl_init() == 0);
        unsigned fbo = 0;
        // 4×4 固定测试像素，避开布局和窗口，不要求 SSH 会话能打开原生窗口。
        void *a = kk_apple_target_create(4, 4, &fbo);
        assert(a);
        glBindFramebuffer(GL_FRAMEBUFFER, fbo);
        glClearColor(1, 0, 0, 1); glClear(GL_COLOR_BUFFER_BIT); glFinish();
        CVPixelBufferRef held = CVPixelBufferRetain(kk_apple_target_pixbuf(a));
        check_pixel(held, 0, 255);
        id<MTLDevice> device = MTLCreateSystemDefaultDevice();
        void *keep = NULL;
        id<MTLTexture> texture = CFBridgingRelease(kk_apple_mtl_texture(held, (__bridge void *)device, &keep));
        assert(texture && texture.pixelFormat == MTLPixelFormatRGBA8Unorm && keep);
        kk_apple_target_free(a);
        void *b = kk_apple_target_create(4, 4, &fbo);
        assert(b && kk_apple_target_pixbuf(b) != held);
        glBindFramebuffer(GL_FRAMEBUFFER, fbo);
        glClearColor(0, 0, 1, 1); glClear(GL_COLOR_BUFFER_BIT); glFinish();
        check_pixel(kk_apple_target_pixbuf(b), 255, 0);
        check_pixel(held, 0, 255);
        kk_apple_target_free(b);
        // 仅保留 Metal 导入的 keep，原 GL / UI 引用全部释放后仍不能覆写这张帧。
        CVPixelBufferRelease(held);
        void *slots[7];
        for (int i = 0; i < 7; ++i) { slots[i] = kk_apple_target_create(4, 4, &fbo); assert(slots[i]); }
        assert(kk_apple_target_create(4, 4, &fbo) == NULL);
        check_pixel(keep, 0, 255);
        for (int i = 0; i < 7; ++i) kk_apple_target_free(slots[i]);
        CFRelease(keep);
        puts("PASS: CGL 像素、Metal 导入、缓冲持有期、池上限");
        fflush(stdout);
        if (kk_apple_clock_init(tick) != 0) {
            puts("SKIP: 当前会话没有可用的系统显示时钟");
            return 77;
        }
        kk_apple_clock_set(60);
        while (!atomic_load(&ticked)) kk_apple_wait();
        kk_apple_clock_set(0);
        puts("PASS: 独立显示时钟");
    }
    return 0;
}
