#!/usr/bin/env python3
"""#849 调研探针；不接入应用。标准库 + ffprobe，可选 libmpv 动态库。

只向 stdout 输出结构统计；签名 URL、分片、字幕与详细日志只在自动清理的
临时目录中短暂存在。不要给网络或播放器打开控制台详细日志。
"""

import argparse
import collections
import concurrent.futures
import ctypes as C
import http.server
import json
import pathlib
import re
import subprocess
import tempfile
import threading
import time
import urllib.parse
import urllib.request

H = {"User-Agent": "Mozilla/5.0", "Referer": "https://live.bilibili.com/"}
P = None


def packetbytes(d):
    return bytes.fromhex(
        "".join(
            x.split(": ", 1)[1].split("  ", 1)[0].replace(" ", "")
            for x in d.splitlines()
            if ": " in x
        )
    )


def unescape(b):
    return b.replace(b"\x00\x00\x03", b"\x00\x00")


def sei(b):
    i = 0
    while i < len(b):
        if b[i] == 128 and i == len(b) - 1:
            return
        typ = sz = 0
        while i < len(b) and b[i] == 255:
            typ += 255
            i += 1
        if i >= len(b):
            return
        typ += b[i]
        i += 1
        while i < len(b) and b[i] == 255:
            sz += 255
            i += 1
        if i >= len(b):
            return
        sz += b[i]
        i += 1
        yield typ, b[i : i + sz]
        i += sz


def leb(b, i):
    v = 0
    shift = 0
    while i < len(b):
        x = b[i]
        i += 1
        v |= (x & 127) << shift
        if x < 128:
            return v, i
        shift += 7
    raise ValueError()


def units(b, fmt, codec):
    if codec == "av1":
        i = 0
        while i < len(b):
            h = b[i]
            i += 1
            t = (h >> 3) & 15
            if h & 4:
                i += 1
            if not h & 2:
                break
            sz, i = leb(b, i)
            payload = b[i : i + sz]
            i += sz
            if t == 5:
                mt, j = leb(payload, 0)
                yield f"OBU5/metadata{mt}", payload[j:]
    else:
        if fmt == "ts":
            ns = re.split(b"\x00\x00\x00?\x01", b)[1:]
        else:
            ns = []
            i = 0
            while i + 4 <= len(b):
                n = int.from_bytes(b[i : i + 4], "big")
                i += 4
                ns.append(b[i : i + n])
                i += n
        for n in ns:
            if not n:
                continue
            t = n[0] & 31 if codec == "avc" else (n[0] >> 1) & 63
            if t == (6 if codec == "avc" else 39) or (codec == "hevc" and t == 40):
                for st, p in sei(unescape(n[1 if codec == "avc" else 2 :])):
                    yield f"NAL{t}/SEI{st}", p


def get(u):
    try:
        with urllib.request.urlopen(
            urllib.request.Request(u, headers=H), timeout=15
        ) as r:
            return r.status, r.read(20 * 1024 * 1024)
    except (OSError, TimeoutError) as e:
        return type(e).__name__, b""


def run(item):
    fmt, codec, c = item
    name = fmt + "-" + codec
    out = []
    for hostidx, host in enumerate(c["url_info"]):
        u = host["host"] + c["base_url"] + host["extra"]
        status, b = get(u)
        master_levels = 0
        # 线上同一路线也可能临时返回 master；限深跟随首个 variant，避免把
        # 子清单误当媒体分片。这里只取一种变体，不模拟播放器的自适应选流。
        while b"#EXT-X-STREAM-INF:" in b and master_levels < 3:
            candidates = [
                line
                for line in b.decode(errors="replace").splitlines()
                if line and not line.startswith("#")
            ]
            if not candidates:
                break
            u = urllib.parse.urljoin(u, candidates[0])
            status, b = get(u)
            master_levels += 1
        (P / (name + f"-h{hostidx}.private.m3u8")).write_bytes(b)
        lines = b.decode(errors="replace").splitlines()
        seg = [x for x in lines if x and not x.startswith("#")]
        tags = [x.split(":")[0] for x in lines if x.startswith("#")]
        result = {
            "route": name,
            "host_index": hostidx,
            "playlist_status": status,
            "playlist_bytes": len(b),
            "master_levels": master_levels,
            "tags": sorted(set(tags)),
            "segments": [],
        }
        for i, s in enumerate(seg[-4:]):
            su = urllib.parse.urljoin(u, s)
            st, bb = get(su)
            (P / (name + f"-h{hostidx}-s{i}.private.bin")).write_bytes(bb)
            result["segments"].append(
                {
                    "status": st,
                    "bytes": len(bb),
                    "markers": bb.count(b"BILILIVESUBTITLE"),
                }
            )
        # init 单独下载，不能把签名 URI 写入摘要。
        maps = re.findall(r'#EXT-X-MAP:.*?URI="([^"]+)"', b.decode(errors="replace"))
        if maps:
            st, bb = get(urllib.parse.urljoin(u, maps[-1]))
            (P / (name + f"-h{hostidx}-init.private.bin")).write_bytes(bb)
            result["init"] = {"status": st, "bytes": len(bb)}
        out.append(result)
        if result["segments"] and all(x["bytes"] for x in result["segments"]):
            break
    return out


def route_files(name):
    # 按 CDN 尝试顺序选完整样本；h0 为空不能掩盖备用 CDN 的有效响应。
    for playlist in sorted(P.glob(name + "-h*.private.m3u8")):
        prefix = playlist.name.removesuffix(".private.m3u8")
        parts = sorted(P.glob(prefix + "-s*.private.bin"))
        init = P / (prefix + "-init.private.bin")
        if not parts or not all(part.stat().st_size for part in parts):
            continue
        if name.startswith("fmp4") and (not init.exists() or not init.stat().st_size):
            continue
        return playlist, init, parts
    return None


def analyze():
    analysis = []
    for fmt, codec in [
        ("ts", "avc"),
        ("ts", "hevc"),
        ("fmp4", "avc"),
        ("fmp4", "hevc"),
        ("fmp4", "av1"),
    ]:
        name = fmt + "-" + codec
        files = route_files(name)
        if files is None:
            analysis.append({"route": name, "status": "no_complete_sample"})
            continue
        _, init, parts = files
        media = P / (name + ".private.media")
        media.write_bytes(
            (init.read_bytes() if init.exists() else b"")
            + b"".join(x.read_bytes() for x in parts)
        )
        probe = subprocess.run(
            [
                "ffprobe",
                "-v",
                "error",
                "-show_streams",
                "-show_packets",
                "-show_data",
                "-of",
                "json",
                str(media),
            ],
            capture_output=True,
            check=False,
            timeout=30,
        )

        if probe.returncode:
            analysis.append({"route": name, "status": "demux_failed"})
            continue
        d = json.loads(probe.stdout)
        (P / (name + ".private.probe.json")).write_bytes(probe.stdout)
        video = next(s for s in d.get("streams", []) if s["codec_type"] == "video")
        rows = []
        enc = collections.Counter()
        markers = 0
        for pkt in d.get("packets", []):
            if pkt["stream_index"] != video["index"]:
                continue
            b = packetbytes(pkt.get("data", ""))
            markers += b.count(b"BILILIVESUBTITLE")
            for kind, p in units(b, fmt, codec):
                k = p.find(b"BILILIVESUBTITLE")
                if k < 0:
                    continue
                # 只保留已观察到的短长度前缀，未知元数据前缀可能包含正文。
                enc[(kind, k, p[:k].hex() if k <= 8 else "omitted")] += 1
                # AV1 的尾部位不属于 JSON，不能把它算成文本损坏。
                s = p[k + 16 :].decode(errors="replace")
                arr, _end = json.JSONDecoder().raw_decode(s)
                for u in arr:
                    rows.append(
                        {
                            "pts": float(pkt["pts_time"]) * 1000,
                            "dts": float(pkt["dts_time"]) * 1000,
                            **u,
                        }
                    )
        ids = collections.defaultdict(list)
        for u in rows:
            ids[u["sub_id"]].append(u)

        def ran(v):
            return [round(min(v), 3), round(max(v), 3)] if v else []

        metrics = {
            "route": name,
            "status": "valid_media_with_updates"
            if rows
            else "valid_media_no_updates_in_window",
            "segments": len(parts),
            "bytes": media.stat().st_size,
            "video_codec": video["codec_name"],
            "time_base": video["time_base"],
            "packets_markers": markers,
            "updates": len(rows),
            "ids": len(ids),
            "encoding": [
                {"kind": k[0], "marker_offset": k[1], "prefix_hex": k[2], "count": v}
                for k, v in enc.items()
            ],
            "types": dict(collections.Counter(u["type"] for u in rows)),
            "pts_minus_dts_ms": ran([u["pts"] - u["dts"] for u in rows]),
            "offset_ms": ran([u["ot_ms"] for u in rows]),
            "duration_ms": ran([u["dt_ms"] for u in rows]),
            "offset_plus_duration_ms": ran([u["ot_ms"] + u["dt_ms"] for u in rows]),
            "same_id_start_drift_ms": ran(
                [
                    max(u["pts"] + u["ot_ms"] for u in v)
                    - min(u["pts"] + u["ot_ms"] for u in v)
                    for v in ids.values()
                    if len(v) > 1
                ]
            ),
            "revision_patterns": dict(
                collections.Counter(
                    ",".join(str(u["type"]) for u in v) for v in ids.values()
                )
            ),
            "stream_types": [s["codec_type"] for s in d.get("streams", [])],
        }
        analysis.append(metrics)
        (P / (name + ".private.rows.json")).write_text(json.dumps(rows))

    return analysis


def probe(mpv_lib):
    requests = []

    class HTTP(http.server.BaseHTTPRequestHandler):
        def log_message(self, *a):
            pass

        def do_GET(self):
            path = urllib.parse.urlparse(self.path).path
            requests.append(
                {
                    "path": path,
                    "ua": self.headers.get("User-Agent"),
                    "referer": self.headers.get("Referer"),
                    "range": self.headers.get("Range"),
                }
            )
            b = resources.get(path)
            if b is None:
                self.send_error(404)
                return
            self.send_response(200)
            self.send_header("Content-Length", str(len(b)))
            self.end_headers()
            try:
                self.wfile.write(b)
            except (BrokenPipeError, ConnectionResetError):
                pass

    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), HTTP)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    base = f"http://127.0.0.1:{server.server_port}"
    resources = {}
    lib = C.CDLL(mpv_lib)
    lib.mpv_client_api_version.restype = C.c_ulong
    if lib.mpv_client_api_version() < (1 << 16) + 106:
        raise ValueError("API 版本不含 cancel 字段")
    lib.mpv_create.restype = C.c_void_p
    lib.mpv_initialize.argtypes = [C.c_void_p]
    lib.mpv_set_option_string.argtypes = [C.c_void_p, C.c_char_p, C.c_char_p]
    lib.mpv_command.argtypes = [C.c_void_p, C.POINTER(C.c_char_p)]
    lib.mpv_get_property_string.argtypes = [C.c_void_p, C.c_char_p]
    lib.mpv_get_property_string.restype = C.c_void_p
    lib.mpv_free.argtypes = [C.c_void_p]
    lib.mpv_terminate_destroy.argtypes = [C.c_void_p]
    READ = C.CFUNCTYPE(C.c_int64, C.c_void_p, C.c_void_p, C.c_uint64)
    SEEK = C.CFUNCTYPE(C.c_int64, C.c_void_p, C.c_int64)
    SIZE = C.CFUNCTYPE(C.c_int64, C.c_void_p)
    CLOSE = C.CFUNCTYPE(None, C.c_void_p)

    class Info(C.Structure):
        _fields_ = [
            ("cookie", C.c_void_p),
            ("read", READ),
            ("seek", SEEK),
            ("size", SIZE),
            ("close", CLOSE),
            ("cancel", CLOSE),
        ]

    OPEN = C.CFUNCTYPE(C.c_int, C.c_void_p, C.c_char_p, C.POINTER(Info))
    lib.mpv_stream_cb_add_ro.argtypes = [C.c_void_p, C.c_char_p, C.c_void_p, OPEN]

    def prop(h, k):
        p = lib.mpv_get_property_string(h, k.encode())
        if not p:
            return None
        s = C.string_at(p).decode()
        lib.mpv_free(p)
        return s

    out = []
    for route, mode in [
        ("fmp4-avc", "http-children"),
        ("fmp4-avc", "custom-children"),
        ("ts-avc", "http-children"),
    ]:
        fmt = route.split("-")[0]
        files = route_files(route)
        if files is None:
            out.append({"route": route, "mode": mode, "status": "no_complete_sample"})
            continue
        playlist_file, init, parts = files
        orig = playlist_file.read_text()
        dur = re.findall(r"#EXTINF:([^,\n]+)", orig)[-4:]
        prefix = base if mode == "http-children" else "probe://child"
        lines = [
            "#EXTM3U",
            "#EXT-X-VERSION:7",
            "#EXT-X-TARGETDURATION:3",
            "#EXT-X-MEDIA-SEQUENCE:0",
        ]
        if fmt == "fmp4":
            resources["/init.mp4"] = init.read_bytes()
            lines.append(f'#EXT-X-MAP:URI="{prefix}/init.mp4"')
        for i, p in enumerate(parts):
            ext = "m4s" if fmt == "fmp4" else "ts"
            path = f"/s{i}.{ext}"
            resources[path] = p.read_bytes()
            lines.extend(["#EXTINF:" + dur[i] + ",", prefix + path])
        lines.append("#EXT-X-ENDLIST")
        playlist = ("\n".join(lines) + "\n").encode()
        offset = {}
        opens = []

        @READ
        def read(cookie, buf, n, offset=offset):
            key = int(cookie)
            data = offset[key][0]
            pos = offset[key][1]
            part = data[pos : pos + n]
            C.memmove(buf, part, len(part))
            offset[key][1] += len(part)
            return len(part)

        @CLOSE
        def close(cookie):
            pass

        @OPEN
        def open_(ctx, uri, info, opens=opens, playlist=playlist, offset=offset):
            u = uri.decode()
            opens.append(u)
            data = (
                playlist
                if u == "probe://main.m3u8"
                else resources.get(urllib.parse.urlparse(u).path)
            )
            if data is None:
                return -13
            key = len(offset) + 1
            offset[key] = [data, 0]
            info[0] = Info(key, read, SEEK(), SIZE(), close, close)
            return 0

        h = lib.mpv_create()
        for k, v in {
            "vo": "null",
            "ao": "null",
            "hwdec": "no",
            "terminal": "no",
            "config": "no",
            "audio": "no",
            "speed": "1",
            "user-agent": "KiliKili-849-probe",
            "referrer": "https://live.bilibili.com/",
            "cache": "yes",
            "log-file": str(P / (route + "-" + mode + ".log")),
            "msg-level": "all=trace",
        }.items():
            lib.mpv_set_option_string(h, k.encode(), v.encode())
        lib.mpv_initialize(h)
        reg = lib.mpv_stream_cb_add_ro(h, b"probe", None, open_)
        requests.clear()
        args = (C.c_char_p * 3)(b"loadfile", b"probe://main.m3u8", None)
        cmd = lib.mpv_command(h, args)
        clock = []
        t = time.monotonic()
        while time.monotonic() - t < 7:
            row = {
                k: prop(h, k)
                for k in [
                    "time-pos",
                    "demuxer-start-time",
                    "video-pts",
                    "eof-reached",
                    "idle-active",
                ]
            }
            if row["time-pos"] is not None:
                clock.append(row)
            if clock and row["idle-active"] == "yes":
                break
            time.sleep(0.05)
        result = {
            "route": route,
            "mode": mode,
            "register": reg,
            "command": cmd,
            "callback_opens": opens,
            "http_requests": list(requests),
            "first_clock": clock[0] if clock else None,
            "last_clock": clock[-1] if clock else None,
            "clock_samples": len(clock),
            "track_types": re.findall(
                r"\"type\":\"([^\"]+)", prop(h, "track-list") or ""
            ),
        }
        lib.mpv_terminate_destroy(h)
        out.append(result)
    server.shutdown()
    return out


def main():
    global P
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--room-id", type=int, default=6)
    parser.add_argument(
        "--mpv-lib", help="可选的 libmpv 动态库路径；回放仅绑定本机环回地址"
    )
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="kilikili-hls-research-") as directory:
        P = pathlib.Path(directory)
        query = urllib.parse.urlencode(
            {
                "room_id": args.room_id,
                "protocol": "0,1",
                "format": "0,1,2",
                "codec": "0,1,2",
                "platform": "web",
                "ptype": "8",
                "qn": "10000",
            }
        )
        status, body = get(
            "https://api.live.bilibili.com/xlive/web-room/v2/index/getRoomPlayInfo?"
            + query
        )
        data = json.loads(body)
        streams = (
            data.get("data", {})
            .get("playurl_info", {})
            .get("playurl", {})
            .get("stream", [])
        )
        items = [
            (f["format_name"], c["codec_name"], c)
            for s in streams
            if s["protocol_name"] == "http_hls"
            for f in s["format"]
            for c in f["codec"]
        ]
        with concurrent.futures.ThreadPoolExecutor(max_workers=5) as executor:
            samples = list(executor.map(run, items))
        report = {
            "api_status": status,
            "api_code": data.get("code"),
            "samples": samples,
        }
        report["analysis"] = analyze()
        if args.mpv_lib:
            report["mpv"] = probe(args.mpv_lib)
        print(json.dumps(report, ensure_ascii=False, indent=2))


if __name__ == "__main__":
    try:
        main()
    except Exception as error:  # noqa: BLE001 — 阻止异常字符串泄露签名与正文
        # 异常字符串可能含签名地址或字幕，故只报告类型。
        raise SystemExit("调研未完成：" + type(error).__name__) from None
