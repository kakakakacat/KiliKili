//! libmpv 自定义读流（#843）。每次打开只发一个请求，回调与网络之间用有界队列背压。
//! 不在 mpv 回调里调用播放器，取消也不能等待读锁（stream_cb.h）。

#![allow(unsafe_code)]

use std::ffi::{CStr, c_char, c_int, c_void};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bili_api::live_subtitle::FlvSubtitles;
use bili_core::live_subtitle::Timeline;
use bytes::Bytes;
use tokio::{runtime::Handle, sync::mpsc, task::AbortHandle};

use super::sys::{MpvHandle, MpvLib};

pub type Captions = Arc<Mutex<Timeline>>;

#[repr(C)]
pub(super) struct Info {
    cookie: *mut c_void,
    read: unsafe extern "C" fn(*mut c_void, *mut c_char, u64) -> i64,
    seek: Option<unsafe extern "C" fn(*mut c_void, i64) -> i64>,
    size: Option<unsafe extern "C" fn(*mut c_void) -> i64>,
    close: unsafe extern "C" fn(*mut c_void),
    cancel: unsafe extern "C" fn(*mut c_void),
}
type Open = unsafe extern "C" fn(*mut c_void, *mut c_char, *mut Info) -> c_int;
pub(super) type Register =
    unsafe extern "C" fn(*mut MpvHandle, *const c_char, *mut c_void, Open) -> c_int;

struct Request {
    uri: String,
    url: String,
    rt: Handle,
    captions: Captions,
}

#[derive(Default)]
pub(super) struct Protocol {
    pending: Mutex<Option<Request>>,
}

impl Protocol {
    /// 注册地址必须稳定，且由 MpvCore 持有到 terminate_destroy 返回之后。
    pub(super) unsafe fn register(lib: &MpvLib, handle: *mut MpvHandle) -> Option<Arc<Self>> {
        let register = lib.stream_cb_add_ro?;
        let protocol = Arc::<Self>::default();
        // SAFETY: 调用方保证句柄有效且在销毁前保留 Arc，旧版没有 cancel 字段。
        unsafe {
            if (lib.client_api_version)() < (1 << 16) + 106
                || register(
                    handle,
                    c"kililive".as_ptr(),
                    Arc::as_ptr(&protocol).cast_mut().cast(),
                    open,
                ) < 0
            {
                return None;
            }
        }
        Some(protocol)
    }

    pub(super) fn prepare(&self, rt: &Handle, url: String) -> Option<(String, Captions)> {
        use std::sync::atomic::{AtomicU64, Ordering};
        // 不把签名 URL 暴露给 mpv 的日志。旧 loadfile 迟到时也不能取走下一条请求。
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let uri = format!("kililive://{}.flv", NEXT.fetch_add(1, Ordering::Relaxed));
        let captions = Captions::default();
        *self.pending.lock().ok()? = Some(Request {
            uri: uri.clone(),
            url,
            rt: rt.clone(),
            captions: captions.clone(),
        });
        Some((uri, captions))
    }
}

struct Stream {
    abort: AbortHandle,
    reader: Mutex<Reader>,
}

struct Reader {
    rx: mpsc::Receiver<Result<Bytes, ()>>,
    remaining: Bytes,
}

async fn download(
    url: String,
    captions: Captions,
    tx: &mpsc::Sender<Result<Bytes, ()>>,
) -> Result<(), ()> {
    let headers = bili_api::defaults::media_headers();
    let client = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .read_timeout(Duration::from_secs(20))
        .build()
        .map_err(|_| ())?;
    let mut response = client
        .get(url)
        .header(reqwest::header::USER_AGENT, headers.user_agent)
        .header(reqwest::header::REFERER, headers.referer)
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(|_| ())?;
    let mut parser = FlvSubtitles::default();
    let mut received = false;
    while let Some(chunk) = response.chunk().await.map_err(|_| ())? {
        if chunk.is_empty() {
            continue;
        }
        received = true;
        parser.feed(&chunk, |update| {
            if let Ok(mut timeline) = captions.lock() {
                timeline.push(update);
            }
        });
        if tx.send(Ok(chunk)).await.is_err() {
            break;
        }
    }
    // 空响应可能根本等不到 FILE_LOADED，须走带流身份的失败通知。
    received.then_some(()).ok_or(())
}

unsafe extern "C" fn open(ctx: *mut c_void, uri: *mut c_char, info: *mut Info) -> c_int {
    // SAFETY: stream_cb.h 保证 URI 和输出指针在 open 期间有效，协议与 mpv 同寿命。
    let (protocol, uri) = unsafe { (&*ctx.cast::<Protocol>(), CStr::from_ptr(uri)) };
    let Ok(mut pending) = protocol.pending.lock() else {
        return -13;
    };
    let Some(request) = pending.take_if(|r| r.uri.as_bytes() == uri.to_bytes()) else {
        return -13;
    };
    drop(pending);
    let (tx, rx) = mpsc::channel(8);
    let task = request.rt.spawn(async move {
        if download(request.url, request.captions.clone(), &tx)
            .await
            .is_err()
        {
            let _ =
                slint::invoke_from_event_loop(move || super::live_read_failed(request.captions));
            let _ = tx.send(Err(())).await;
        }
    });
    let stream = Box::new(Stream {
        abort: task.abort_handle(),
        reader: Mutex::new(Reader {
            rx,
            remaining: Bytes::new(),
        }),
    });
    // SAFETY: 仅成功时移交所有权，mpv 在最后一次回调后调用 close。
    unsafe {
        info.write(Info {
            cookie: Box::into_raw(stream).cast(),
            read,
            seek: None,
            size: None,
            close,
            cancel,
        })
    };
    0
}

unsafe extern "C" fn read(cookie: *mut c_void, buf: *mut c_char, n: u64) -> i64 {
    // SAFETY: mpv 在 close 前持有 cookie，读与取消可并发。
    let stream = unsafe { &*cookie.cast::<Stream>() };
    let Ok(mut reader) = stream.reader.lock() else {
        return -1;
    };
    if reader.remaining.is_empty() {
        reader.remaining = match reader.rx.blocking_recv() {
            Some(Ok(b)) => b,
            Some(Err(())) => return -1,
            None => return 0,
        };
    }
    let size = reader.remaining.len().min(n as usize);
    let part = reader.remaining.split_to(size);
    // SAFETY: mpv 提供 n 字节独占缓冲，part 指向独立的网络块。
    unsafe { std::ptr::copy_nonoverlapping(part.as_ptr(), buf.cast(), size) };
    size as i64
}

unsafe extern "C" fn cancel(cookie: *mut c_void) {
    // SAFETY: close 前 cookie 有效。中断 send / 连接 / 下载，发送端释放即可唤醒读线程。
    unsafe { (&*cookie.cast::<Stream>()).abort.abort() };
}

unsafe extern "C" fn close(cookie: *mut c_void) {
    // SAFETY: mpv 已结束该流的其他回调，只在此处收回一次。
    let stream = unsafe { Box::from_raw(cookie.cast::<Stream>()) };
    stream.abort.abort();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reconnect_parses_new_stream_with_media_headers() -> Result<(), Box<dyn std::error::Error>> {
        use std::io::{BufRead, BufReader, Write};
        use std::net::TcpListener;

        let server = TcpListener::bind("127.0.0.1:0")?;
        let url = format!("http://{}/live.flv", server.local_addr()?);
        let rt = tokio::runtime::Runtime::new()?;
        let protocol = Protocol::default();
        let responder = std::thread::spawn(move || -> std::io::Result<()> {
            for text in ["old", "new"] {
                let (mut socket, _) = server.accept()?;
                let request = BufReader::new(&socket)
                    .lines()
                    .take_while(|l| l.as_ref().is_ok_and(|v| !v.is_empty()))
                    .collect::<Result<Vec<_>, _>>()?;
                let headers = bili_api::defaults::media_headers();
                for (key, value) in [
                    ("user-agent", headers.user_agent),
                    ("referer", headers.referer),
                ] {
                    assert!(
                        request
                            .iter()
                            .any(|line| line.eq_ignore_ascii_case(&format!("{key}: {value}")))
                    );
                }
                // 首次故意截断响应体，第二次从 FLV 文件头重新开始。
                let payload = format!(
                    r#"BILILIVESUBTITLE[{{"type":1,"sub_id":1,"sub":"{text}","ot_ms":-987,"dt_ms":520}}]"#
                );
                let len = payload.len() as u8;
                let mut body = b"FLV\x01\x05\0\0\0\x09\0\0\0\0".to_vec();
                body.extend([9, 0, 0, len + 13, 0, 0, 0, 0, 0, 0, 0]);
                body.extend([0x27, 1, 0, 0, 0, 0, 0, 0, len + 4, 6, 5, len]);
                body.extend(payload.as_bytes());
                body.extend([128, 0, 0, 0, len + 24]);
                let declared = body.len() + usize::from(text == "old");
                write!(
                    socket,
                    "HTTP/1.1 200 OK\r\nContent-Length: {declared}\r\nConnection: close\r\n\r\n"
                )?;
                socket.write_all(&body)?;
            }
            Ok(())
        });
        let mut previous = None;
        for expected in ["old", "new"] {
            let (uri, captions) = protocol
                .prepare(rt.handle(), url.clone())
                .ok_or("请求创建失败")?;
            let request = protocol
                .pending
                .lock()
                .map_err(|_| "请求锁失败")?
                .take()
                .ok_or("请求丢失")?;
            assert_eq!(uri, request.uri);
            let (tx, mut rx) = mpsc::channel(8);
            let task = rt.spawn(async move { download(request.url, request.captions, &tx).await });
            let mut bytes = Vec::new();
            while let Some(Ok(chunk)) = rx.blocking_recv() {
                bytes.extend(chunk);
            }
            assert_eq!(rt.block_on(task)?.is_err(), expected == "old");
            assert!(bytes.starts_with(b"FLV"));
            assert_eq!(captions.lock().map_err(|_| "字幕锁失败")?.at(0), expected);
            if let Some(old) = previous {
                assert!(!Arc::ptr_eq(&old, &captions));
            }
            previous = Some(captions);
        }
        responder.join().map_err(|_| "响应线程失败")??;
        Ok(())
    }

    #[test]
    fn short_reads_preserve_every_byte() {
        let (tx, rx) = mpsc::channel(2);
        assert!(tx.try_send(Ok(Bytes::from_static(b"abc"))).is_ok());
        assert!(tx.try_send(Ok(Bytes::from_static(b"de"))).is_ok());
        drop(tx);
        let Ok(rt) = tokio::runtime::Runtime::new() else {
            panic!("无法创建运行时")
        };
        let stream = Box::new(Stream {
            abort: rt.spawn(async {}).abort_handle(),
            reader: Mutex::new(Reader {
                rx,
                remaining: Bytes::new(),
            }),
        });
        let cookie = Box::into_raw(stream).cast();
        let mut buf = [0_u8; 2];
        let mut output = Vec::new();
        // SAFETY: 使用与 open 相同的所有权约定，读缓冲大小为两个字节。
        unsafe {
            for size in [2, 1, 2, 0] {
                assert_eq!(read(cookie, buf.as_mut_ptr().cast(), 2), size);
                output.extend_from_slice(&buf[..size as usize]);
            }
            close(cookie);
        }
        assert_eq!(output, b"abcde");
    }

    #[test]
    fn cancellation_wakes_pending_reader() {
        let Ok(rt) = tokio::runtime::Runtime::new() else {
            panic!("无法创建运行时")
        };
        let (tx, rx) = mpsc::channel(1);
        let task = rt.spawn(async move { tx.closed().await });
        let stream = Stream {
            abort: task.abort_handle(),
            reader: Mutex::new(Reader {
                rx,
                remaining: Bytes::new(),
            }),
        };
        let (done, wait) = std::sync::mpsc::channel();
        std::thread::scope(|scope| {
            scope.spawn(|| {
                let mut buf = [0u8; 1];
                // SAFETY: scope 等待读线程退出后才释放 stream。
                let n = unsafe {
                    read(
                        std::ptr::from_ref(&stream).cast_mut().cast(),
                        buf.as_mut_ptr().cast(),
                        1,
                    )
                };
                let _ = done.send(n);
            });
            // SAFETY: 取消与读可并发，均借用同一条流。
            unsafe { cancel(std::ptr::from_ref(&stream).cast_mut().cast()) };
            let result = wait.recv_timeout(Duration::from_secs(3));
            task.abort();
            assert_eq!(result, Ok(0));
        });
    }
}
