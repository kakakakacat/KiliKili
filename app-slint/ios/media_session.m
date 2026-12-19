// #976：系统界面借用 Rust 当前播放会话，只发布媒体信息，不创建另一台播放器。
#import <AVFoundation/AVFoundation.h>
#import <MediaPlayer/MediaPlayer.h>
#import <UIKit/UIKit.h>
#include <stdint.h>
#include <math.h>

typedef void (*KkMediaCommand)(uint64_t, int, double);
static KkMediaCommand command;
static uint64_t session;
static NSMutableDictionary *info;
static BOOL seekable;
static uint64_t interruptionSession;

static void sendCommand(uint64_t token, int kind, double value) {
    // MPRemoteCommand 的处理队列不保证为主线程。Rust 再核对会话，避免延迟命令
    // 对切换后的视频生效。token 在接收命令时捕获，而非在执行时重新读取。
    if (token && command) command(token, kind, value);
}

static MPRemoteCommandHandlerStatus remote(MPRemoteCommandEvent *event, int kind) {
    MPNowPlayingInfoCenter *center = MPNowPlayingInfoCenter.defaultCenter;
    // nowPlayingInfo 是 MediaPlayer 的线程安全快照，标识与显示内容同批发布。
    uint64_t token = [center.nowPlayingInfo[MPNowPlayingInfoPropertyExternalContentIdentifier] longLongValue];
    if (!token) return MPRemoteCommandHandlerStatusNoSuchContent;
    double position = 0;
    if (kind == 3) {
        if (![event isKindOfClass:MPChangePlaybackPositionCommandEvent.class])
            return MPRemoteCommandHandlerStatusCommandFailed;
        position = ((MPChangePlaybackPositionCommandEvent *)event).positionTime;
        if (!isfinite(position) || position < 0) return MPRemoteCommandHandlerStatusCommandFailed;
    }
    dispatch_async(dispatch_get_main_queue(), ^{ sendCommand(token, kind, position); });
    return MPRemoteCommandHandlerStatusSuccess;
}

void kk_media_init(KkMediaCommand callback) {
    if (command) return;
    command = callback;
    MPRemoteCommandCenter *c = MPRemoteCommandCenter.sharedCommandCenter;
    NSArray<MPRemoteCommand *> *commands = @[c.playCommand, c.pauseCommand,
        c.togglePlayPauseCommand, c.changePlaybackPositionCommand];
    [commands enumerateObjectsUsingBlock:^(MPRemoteCommand *cmd, NSUInteger idx, BOOL *stop) {
        [cmd addTargetWithHandler:^MPRemoteCommandHandlerStatus(MPRemoteCommandEvent *event) {
            return remote(event, (int)idx);
        }];
        cmd.enabled = NO;
    }];
    [NSNotificationCenter.defaultCenter addObserverForName:AVAudioSessionInterruptionNotification
        object:AVAudioSession.sharedInstance queue:NSOperationQueue.mainQueue usingBlock:^(NSNotification *n) {
        if ([n.userInfo[AVAudioSessionInterruptionTypeKey] unsignedIntegerValue] == AVAudioSessionInterruptionTypeBegan) {
            interruptionSession = session;
            sendCommand(interruptionSession, 4, 0);
        } else {
            uint64_t token = interruptionSession;
            interruptionSession = 0;
            BOOL resume = ([n.userInfo[AVAudioSessionInterruptionOptionKey] unsignedIntegerValue]
                           & AVAudioSessionInterruptionOptionShouldResume) != 0;
            sendCommand(token, 5, resume);
        }
    }];
}

// 在开播 / 系统允许恢复时才激活，不在启动或每个快照上抢其它 app 的声音。
int kk_media_activate(void) {
    AVAudioSession *audio = AVAudioSession.sharedInstance;
    NSError *error = nil;
    if (![audio.category isEqualToString:AVAudioSessionCategoryPlayback] &&
        ![audio setCategory:AVAudioSessionCategoryPlayback error:&error]) {
        NSLog(@"[iOS] 播放音频会话配置失败：%@", error.localizedDescription);
        return 0;
    }
    if (![audio setActive:YES error:&error]) {
        NSLog(@"[iOS] 播放音频会话激活失败：%@", error.localizedDescription);
        return 0;
    }
    return 1;
}

int kk_media_has_session(void) { return session != 0; }

void kk_media_clear(void) {
    if (!session) return;
    session = 0; seekable = NO; info = nil;
    MPNowPlayingInfoCenter.defaultCenter.nowPlayingInfo = nil;
    MPRemoteCommandCenter *c = MPRemoteCommandCenter.sharedCommandCenter;
    c.playCommand.enabled = NO; c.pauseCommand.enabled = NO;
    c.togglePlayPauseCommand.enabled = NO; c.changePlaybackPositionCommand.enabled = NO;
    // 不抢先 deactivate：音频页和 mpv 输出后端也使用共享 AVAudioSession。
}

void kk_media_update(uint64_t token, const char *title, double elapsed,
                     double duration, double rate, int live) {
    if (!token || !title) return;
    MPRemoteCommandCenter *c = MPRemoteCommandCenter.sharedCommandCenter;
    if (session != token || !info) {
        session = token;
        info = [NSMutableDictionary dictionary];
        c.playCommand.enabled = YES; c.pauseCommand.enabled = YES; c.togglePlayPauseCommand.enabled = YES;
    }
    seekable = !live && duration > 0;
    c.changePlaybackPositionCommand.enabled = seekable;
    info[MPNowPlayingInfoPropertyExternalContentIdentifier] = [@(token) stringValue];
    info[MPMediaItemPropertyTitle] = [NSString stringWithUTF8String:title] ?: @"KiliKili";
    info[MPNowPlayingInfoPropertyIsLiveStream] = @(live != 0);
    if (seekable) info[MPMediaItemPropertyPlaybackDuration] = @(duration);
    else [info removeObjectForKey:MPMediaItemPropertyPlaybackDuration];
    info[MPNowPlayingInfoPropertyElapsedPlaybackTime] = @(elapsed);
    info[MPNowPlayingInfoPropertyPlaybackRate] = @(rate);
    MPNowPlayingInfoCenter.defaultCenter.nowPlayingInfo = [info copy];
}

// 像素复用详情页已经解码且通过请求代际检查的封面，不额外下载，也不传账号。
void kk_media_art(uint64_t token, const uint8_t *bytes, uint32_t w, uint32_t h) {
    if (!session || session != token) return;
    [info removeObjectForKey:MPMediaItemPropertyArtwork];
    if (bytes && w && h) {
        NSData *data = [NSData dataWithBytes:bytes length:(size_t)w * h * 4];
        CGDataProviderRef provider = CGDataProviderCreateWithCFData((__bridge CFDataRef)data);
        CGColorSpaceRef color = CGColorSpaceCreateDeviceRGB();
        CGImageRef cg = CGImageCreate(w, h, 8, 32, (size_t)w * 4, color,
            kCGImageAlphaLast | kCGBitmapByteOrder32Big, provider, NULL, YES, kCGRenderingIntentDefault);
        if (cg) {
            UIImage *image = [UIImage imageWithCGImage:cg];
            info[MPMediaItemPropertyArtwork] = [[MPMediaItemArtwork alloc]
                initWithBoundsSize:image.size requestHandler:^UIImage *(CGSize size) { return image; }];
            CGImageRelease(cg);
        }
        CGColorSpaceRelease(color); CGDataProviderRelease(provider);
    }
    MPNowPlayingInfoCenter.defaultCenter.nowPlayingInfo = [info copy];
}
