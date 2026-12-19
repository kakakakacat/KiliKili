#!/usr/bin/env python3
"""仅用于 #1041 可重复回归：用本地合成素材比较 libmpv 预读策略。"""
import argparse
import ctypes as c
import json
import pathlib
import re
import socket
import statistics
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
# Debian libmpv 0.40；服务只监听回环端口。
LIB = c.CDLL('libmpv.so.2')
MPV_EVENT_END_FILE = 7
MPV_EVENT_PLAYBACK_RESTART = 21
MPV_FORMAT_FLAG = 3
MPV_FORMAT_DOUBLE = 5
MPV_FORMAT_NODE = 6
MPV_FORMAT_NODE_MAP = 8
MPV_FORMAT_INT64 = 4

class Event(c.Structure):
    _fields_ = [('id', c.c_int), ('error', c.c_int), ('reply_userdata', c.c_uint64), ('data', c.c_void_p)]

class NodeList(c.Structure):
    pass

class NodeData(c.Union):
    _fields_ = [('number', c.c_int64), ('decimal', c.c_double), ('items', c.POINTER(NodeList))]

class Node(c.Structure):
    _fields_ = [('data', NodeData), ('format', c.c_int)]
NodeList._fields_ = [('num', c.c_int), ('values', c.POINTER(Node)), ('keys', c.POINTER(c.c_char_p))]
LIB.mpv_free_node_contents.argtypes = [c.POINTER(Node)]
LIB.mpv_set_property_string.argtypes = [c.c_void_p, c.c_char_p, c.c_char_p]
LIB.mpv_create.restype = c.c_void_p
LIB.mpv_set_option_string.argtypes = [c.c_void_p, c.c_char_p, c.c_char_p]
LIB.mpv_initialize.argtypes = [c.c_void_p]
LIB.mpv_command.argtypes = [c.c_void_p, c.POINTER(c.c_char_p)]
LIB.mpv_wait_event.argtypes = [c.c_void_p, c.c_double]
LIB.mpv_wait_event.restype = c.POINTER(Event)
LIB.mpv_get_property.argtypes = [c.c_void_p, c.c_char_p, c.c_int, c.c_void_p]
LIB.mpv_terminate_destroy.argtypes = [c.c_void_p]
LIB.mpv_terminate_destroy.restype = None
LIB.mpv_free_node_contents.restype = None
MIB = 1048576

def check(status, operation):
    if status < 0:
        raise RuntimeError(f'libmpv {operation}: {status}')

def command(h, *cmd):
    check(LIB.mpv_command(h, (c.c_char_p * (len(cmd) + 1))(*[x.encode() for x in cmd], None)), cmd)

def number(h, key):
    x = c.c_double()
    return x.value if LIB.mpv_get_property(h, key.encode(), MPV_FORMAT_DOUBLE, c.byref(x)) == 0 else None

def cache_integer_fields(h):
    result = Node()
    if LIB.mpv_get_property(h, b'demuxer-cache-state', MPV_FORMAT_NODE, c.byref(result)) != 0:
        return {}
    try:
        if result.format != MPV_FORMAT_NODE_MAP:
            return {}
        items = result.data.items.contents
        return {items.keys[i].decode(): items.values[i].data.number for i in range(items.num) if items.values[i].format == MPV_FORMAT_INT64}
    finally:
        LIB.mpv_free_node_contents(c.byref(result))

def flag(h, key):
    x = c.c_int()
    return x.value if LIB.mpv_get_property(h, key.encode(), MPV_FORMAT_FLAG, c.byref(x)) == 0 else 0

class Fixture(ThreadingHTTPServer):
    daemon_threads = True

    def __init__(self, directory):
        super().__init__(('127.0.0.1', 0), Handler)
        self.files = {f'/{n}': (directory / n).read_bytes() for n in ('prog.mp4', 'video.mp4', 'audio.m4a')}
        self.lock = threading.Lock()
        self.requests = []
        self.blackout_until = 0

class Handler(BaseHTTPRequestHandler):
    protocol_version = 'HTTP/1.1'

    def setup(self):
        self.request.setsockopt(socket.SOL_SOCKET, socket.SO_SNDBUF, 16 * 1024)
        super().setup()

    def log_message(self, *_):
        pass

    def do_GET(self):
        d = self.server.files.get(self.path)
        if d is None:
            self.send_error(404)
            return
        hdr = self.headers.get('Range', '')
        m = re.fullmatch('bytes=(\\d+)-(\\d*)', hdr)
        start = int(m[1]) if m else 0
        end = min(int(m[2]), len(d) - 1) if m and m[2] else len(d) - 1
        if start > end:
            self.send_response(416)
            self.send_header('Content-Range', f'bytes */{len(d)}')
            self.send_header('Content-Length', '0')
            self.end_headers()
            return
        self.send_response(206 if m else 200)
        self.send_header('Content-Type', 'audio/mp4' if self.path.endswith('.m4a') else 'video/mp4')
        self.send_header('Accept-Ranges', 'bytes')
        self.send_header('Content-Length', str(end - start + 1))
        if m:
            self.send_header('Content-Range', f'bytes {start}-{end}/{len(d)}')
        self.end_headers()
        row = [self.path, start, start]
        with self.server.lock:
            self.server.requests.append(row)
        try:
            for i in range(start, end + 1, 32 * 1024):
                while time.monotonic() < self.server.blackout_until:
                    time.sleep(0.005)
                chunk = d[i:min(i + 32 * 1024, end + 1)]
                self.wfile.write(chunk)
                with self.server.lock:
                    row[2] += len(chunk)
                time.sleep(len(chunk) / (5 * MIB))
        except (BrokenPipeError, ConnectionResetError):
            pass

def stats(rows):
    transferred = sum((b - a for _, a, b in rows))
    unique = 0
    for path in {p for p, _, _ in rows}:
        stop = 0
        for a, b in sorted(((a, b) for p, a, b in rows if p == path)):
            unique += max(0, b - max(a, stop))
            stop = max(stop, b)
    return (len(rows), round(transferred / MIB, 3), round((transferred - unique) / MIB, 3))

def run(directory, kind, forward, back, cut, outage, seek):
    srv = Fixture(directory)
    thread = threading.Thread(target=srv.serve_forever, daemon=True)
    thread.start()
    root = f'http://127.0.0.1:{srv.server_address[1]}'
    urls = (f'{root}/video.mp4', f'{root}/audio.m4a')
    url = f'{root}/prog.mp4' if kind == 'progressive' else f'edl://!no_chapters;%{len(urls[0])}%{urls[0]};!new_stream;!no_chapters;%{len(urls[1])}%{urls[1]}'
    h = LIB.mpv_create()
    if not h:
        raise RuntimeError('mpv_create failed')
    host_options = {'config': 'no', 'vo': 'null', 'ao': 'null', 'hwdec': 'no', 'terminal': 'no', 'osc': 'no'}
    file_options = {'cache': 'yes', 'cache-secs': '16', 'demuxer-hysteresis-secs': '10.667', 'demuxer-max-bytes': str(forward * MIB), 'demuxer-max-back-bytes': str(back * MIB)}
    for k, v in host_options.items():
        check(LIB.mpv_set_option_string(h, k.encode(), v.encode()), k)
    check(LIB.mpv_initialize(h), 'initialize')
    for k, v in file_options.items():
        check(LIB.mpv_set_property_string(h, k.encode(), v.encode()), k)
    start = time.monotonic()
    command(h, 'loadfile', url)
    began = None
    marked = False
    stalled_since = None
    stall_spans = []
    dur_peak = 0.0
    bytes_peak = 0
    total_peak = 0
    buf_at_cut = None
    pos_at_cut = None
    seek_from = None
    seek_ms = None
    requests_before_seek = None
    before_seek = None
    cache_sample_at = 0.0
    try:
        while time.monotonic() - start < 32:
            ev = LIB.mpv_wait_event(h, 0.009).contents
            now = time.monotonic()
            if ev.id == MPV_EVENT_END_FILE:
                raise RuntimeError('media ended before test completion')
            if ev.id == MPV_EVENT_PLAYBACK_RESTART and began is None:
                began = now
            pos = number(h, 'time-pos')
            dur = number(h, 'demuxer-cache-duration') or 0.0
            if now >= cache_sample_at:
                ca = cache_integer_fields(h)
                bytes_peak = max(bytes_peak, ca.get('fw-bytes', 0))
                total_peak = max(total_peak, ca.get('total-bytes', 0))
                cache_sample_at = now + 0.025
            dur_peak = max(dur_peak, dur)
            if began is None or pos is None:
                continue
            if not marked and pos >= cut:
                marked = True
                pos_at_cut = pos
                buf_at_cut = dur
                srv.blackout_until = now + outage
            if marked and seek_from is None:
                buffering = flag(h, 'paused-for-cache')
                if buffering and stalled_since is None:
                    stalled_since = now
                elif not buffering and stalled_since is not None:
                    stall_spans.append(now - stalled_since)
                    stalled_since = None
            if marked and pos >= cut + 4.5 and (seek_from is None):
                if not seek:
                    break
                with srv.lock:
                    before_seek = [r[:] for r in srv.requests]
                seek_from = now
                requests_before_seek = len(before_seek)
                command(h, 'seek', '-1.50', 'relative+exact')
            elif seek_from is not None and ev.id == MPV_EVENT_PLAYBACK_RESTART and (seek_ms is None):
                seek_ms = (now - seek_from) * 1000
            elif seek_ms is not None and now - seek_from > 0.6:
                break
        else:
            raise RuntimeError('playback test timed out')
        with srv.lock:
            rows = [r[:] for r in srv.requests]
        n, total, duplicate = stats(rows)
        if before_seek is not None:
            n_before, total_before, duplicate_before = stats(before_seek)
        else:
            n_before, total_before, duplicate_before = (n, total, duplicate)
        return {'kind': kind, 'forward': forward, 'back': back, 'cut_pos_s': round(pos_at_cut, 3), 'ahead_at_cut_s': round(buf_at_cut, 3), 'ahead_peak_s': round(dur_peak, 3), 'fw_bytes_peak_mib': round(bytes_peak / MIB, 3) if bytes_peak else None, 'packet_cache_peak_mib': round(total_peak / MIB, 3) if total_peak else None, 'startup_ms': round((began - start) * 1000, 1), 'stall_count': len(stall_spans), 'stall_ms': round(sum(stall_spans) * 1000, 1), 'requests_before_seek': n_before, 'transfer_mib_before_seek': total_before, 'overlap_mib_before_seek': duplicate_before, 'seek_restart_ms': round(seek_ms, 1) if seek_ms is not None else None, 'seek_new_requests': n - requests_before_seek if requests_before_seek is not None else None, 'range_starts': [[p, a] for p, a, _ in rows]}
    finally:
        LIB.mpv_terminate_destroy(h)
        srv.shutdown()
        srv.server_close()
if __name__ == '__main__':
    p = argparse.ArgumentParser()
    p.add_argument('--kind', choices=['progressive', 'dash', 'both'], default='both')
    p.add_argument('--outage', type=float, default=4.2)
    p.add_argument('--cuts', type=float, nargs='+', default=[4.4, 5.0, 5.6])
    p.add_argument('--seek', action='store_true')
    p.add_argument('--directory', type=pathlib.Path, default=pathlib.Path('.'))
    args = p.parse_args()
    for kind in ['progressive', 'dash'] if args.kind == 'both' else [args.kind]:
        rows = []
        for i, cut in enumerate(args.cuts):
            for f, b in [(4, 4), (6, 2)] if i % 2 == 0 else [(6, 2), (4, 4)]:
                row = run(args.directory, kind, f, b, cut, args.outage, args.seek)
                rows.append(row)
                print(json.dumps(row), flush=True)
        for f in (4, 6):
            rs = [r for r in rows if r['forward'] == f]
            print(json.dumps({'summary': kind, 'forward': f, 'n': len(rs), 'startup_ms_median': statistics.median((r['startup_ms'] for r in rs)), 'stall_ms_median': statistics.median((r['stall_ms'] for r in rs)), 'stall_count_total': sum((r['stall_count'] for r in rs)), 'ahead_at_cut_s_median': statistics.median((r['ahead_at_cut_s'] for r in rs)), 'transfer_mib_before_seek_median': statistics.median((r['transfer_mib_before_seek'] for r in rs)), 'seek_extra_requests_sum': sum((r['seek_new_requests'] or 0 for r in rs))}), flush=True)
