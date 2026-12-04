//! WebDAV 客户端对一个最小的本地服务端：认证握手、逐级建目录、备份与恢复。

#![cfg(feature = "reqwest-transport")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

use bili_api::webdav::{WebDavClient, WebDavConfig, WebDavError};

#[derive(Default)]
struct Dav {
    dirs: BTreeSet<String>,
    files: BTreeMap<String, Vec<u8>>,
    log: Vec<String>,
}

/// 只认 Basic `u:p`；MKCOL 父目录不在回 409。每个连接只处理一个请求。
fn serve(dav: Arc<Mutex<Dav>>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { return };
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            let mut parts = line.split_whitespace();
            let method = parts.next().unwrap_or_default().to_owned();
            let path = parts.next().unwrap_or_default().to_owned();
            let mut len = 0;
            let mut auth = String::new();
            loop {
                let mut h = String::new();
                reader.read_line(&mut h).unwrap();
                if h.trim().is_empty() {
                    break;
                }
                let (k, v) = h.split_once(':').unwrap();
                match k.to_ascii_lowercase().as_str() {
                    "content-length" => len = v.trim().parse().unwrap(),
                    "authorization" => auth = v.trim().to_owned(),
                    _ => {}
                }
            }
            let mut body = vec![0; len];
            reader.read_exact(&mut body).unwrap();
            let path = path.strip_prefix("/dav").unwrap_or(&path).to_owned();
            let mut d = dav.lock().unwrap();
            d.log.push(format!("{method} {path}"));
            let (status, out): (&str, Vec<u8>) = if auth != "Basic dTpw" {
                (
                    "401 Unauthorized\r\nWWW-Authenticate: Basic realm=\"t\"",
                    vec![],
                )
            } else {
                let parent = |p: &str| {
                    let t = p.trim_end_matches('/');
                    t[..=t.rfind('/').unwrap()].to_owned()
                };
                match method.as_str() {
                    "MKCOL" if d.dirs.contains(&path) => ("405 Method Not Allowed", vec![]),
                    "MKCOL" if d.dirs.contains(&parent(&path)) => {
                        d.dirs.insert(path);
                        ("201 Created", vec![])
                    }
                    "MKCOL" => ("409 Conflict", vec![]),
                    "OPTIONS" => ("200 OK", vec![]),
                    "DELETE" => match d.files.remove(&path) {
                        Some(_) => ("204 No Content", vec![]),
                        None => ("404 Not Found", vec![]),
                    },
                    "PUT" => {
                        d.files.insert(path, body);
                        ("201 Created", vec![])
                    }
                    "GET" => match d.files.get(&path) {
                        Some(f) => ("200 OK", f.clone()),
                        None => ("404 Not Found", vec![]),
                    },
                    _ => ("400 Bad Request", vec![]),
                }
            };
            drop(d);
            let head = format!(
                "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                out.len()
            );
            stream.write_all(head.as_bytes()).unwrap();
            stream.write_all(&out).unwrap();
        }
    });
    format!("http://{addr}/dav")
}

fn config(uri: String, password: &str) -> WebDavConfig {
    WebDavConfig {
        uri,
        username: "u".to_owned(),
        password: password.to_owned(),
        directory: "/a/b".to_owned(),
    }
}

#[tokio::test]
async fn connect_backup_restore() {
    let dav = Arc::new(Mutex::new(Dav::default()));
    dav.lock().unwrap().dirs.insert("/".to_owned());
    let uri = serve(dav.clone());

    let client = WebDavClient::connect(&config(uri.clone(), "p"))
        .await
        .unwrap();
    assert_eq!(client.dir(), "/a/b/KiliKili");
    {
        let d = dav.lock().unwrap();
        // 第一次不带认证被拒，换 Basic 重发；整条建不了（409）再逐级建。
        assert_eq!(
            d.log[..3],
            ["MKCOL /a/b/KiliKili/", "MKCOL /a/b/KiliKili/", "MKCOL /a/"]
        );
        assert!(d.dirs.contains("/a/b/KiliKili/"));
    }

    client
        .backup("kilikili_settings_desktop.json", b"{}".to_vec())
        .await
        .unwrap();
    client
        .backup("kilikili_settings_desktop.json", b"{\"v\":1}".to_vec())
        .await
        .unwrap();
    assert_eq!(
        client
            .restore("kilikili_settings_desktop.json")
            .await
            .unwrap(),
        b"{\"v\":1}"
    );
    assert_eq!(
        client.restore("kilikili_settings_pad.json").await,
        Err(WebDavError::Status(404))
    );

    // 密码错：Basic 重发后仍 401，报 401。
    assert_eq!(
        WebDavClient::connect(&config(uri, "x")).await.unwrap_err(),
        WebDavError::Status(401)
    );
    assert!(matches!(
        WebDavClient::connect(&config(String::new(), "p")).await,
        Err(WebDavError::BadUri(_))
    ));
}
