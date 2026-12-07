"""生成 Flutter 0.1.0 Hive 目录的脱敏 fixture（#451）。

照 hive_ce 2.23 的 `BinaryWriterImpl` 独立实现一遍写法（与 Rust 测试里的
编码器互为对照），数据全部是假值：mid 用 1000000x / 2000000x，cookie、token、
buvid 都是 REDACTED / FAKE 占位。盒子、键名、值的类型照 0.1.0 实际写入的
形状（`lib/utils/storage.dart`、`storage_key.dart`、各适配器）。

用法：在本目录运行 `python gen_fixture.py`，会覆盖同目录的 *.hive。
"""

import os
import struct
import zlib

HERE = os.path.dirname(os.path.abspath(__file__))

NULL, INT, DOUBLE, BOOL, STRING = 0, 1, 2, 3, 4
INT_LIST, DOUBLE_LIST, STRING_LIST, LIST, MAP = 6, 7, 9, 10, 11
BYTE_LIST, INT_SET = 5, 13
# 自定义适配器：typeId + 32。
COOKIE_JAR, LOGIN_ACCOUNT, ACCOUNT_TYPE, RULE_FILTER = 40, 41, 42, 44


def u32(n):
    return struct.pack('<I', n)


def f64(x):
    return struct.pack('<d', float(x))


def string_body(s):
    b = s.encode('utf-8')
    return u32(len(b)) + b


class Doubles(list):
    pass


class Strings(list):
    pass


class Ints(list):
    pass


class IntSet(list):
    pass


class Dynamic(list):
    pass


class Bytes(bytes):
    pass


class Slot(int):
    """AccountType 枚举。"""


def value(v):
    if v is None:
        return bytes([NULL])
    if isinstance(v, bool):
        return bytes([BOOL, 1 if v else 0])
    if isinstance(v, Slot):
        return bytes([ACCOUNT_TYPE, int(v)])
    if isinstance(v, int):
        # Hive 把 int 按 f64 存。
        return bytes([INT]) + f64(v)
    if isinstance(v, float):
        return bytes([DOUBLE]) + f64(v)
    if isinstance(v, str):
        return bytes([STRING]) + string_body(v)
    if isinstance(v, Bytes):
        return bytes([BYTE_LIST]) + u32(len(v)) + bytes(v)
    if isinstance(v, Ints):
        return bytes([INT_LIST]) + u32(len(v)) + b''.join(f64(x) for x in v)
    if isinstance(v, IntSet):
        return bytes([INT_SET]) + u32(len(v)) + b''.join(f64(x) for x in v)
    if isinstance(v, Doubles):
        return bytes([DOUBLE_LIST]) + u32(len(v)) + b''.join(f64(x) for x in v)
    if isinstance(v, Strings):
        return bytes([STRING_LIST]) + u32(len(v)) + b''.join(string_body(x) for x in v)
    if isinstance(v, Dynamic):
        return bytes([LIST]) + u32(len(v)) + b''.join(value(x) for x in v)
    if isinstance(v, dict):
        out = bytes([MAP]) + u32(len(v))
        for k, x in v.items():
            out += value(k) + value(x)
        return out
    raise TypeError(type(v))


def cookie_jar(cookies):
    # BiliCookieJarAdapter：writeMap(toJson())，不带外层 MAP 类型号。
    out = bytes([COOKIE_JAR]) + u32(len(cookies))
    for k, x in cookies.items():
        out += value(k) + value(x)
    return out


def login_account(cookies, access_key, refresh, slots, buvid):
    out = bytes([LOGIN_ACCOUNT, 5])
    out += bytes([0]) + cookie_jar(cookies)
    out += bytes([1]) + value(access_key)
    out += bytes([2]) + value(refresh)
    out += bytes([3]) + value(Dynamic(Slot(s) for s in slots))
    out += bytes([4]) + value(buvid)
    return out


def rule_filter(keywords, patterns, users):
    out = bytes([RULE_FILTER])
    for lst in (keywords, patterns, users):
        out += u32(len(lst)) + b''.join(string_body(s) for s in lst)
    return out


def frame(key, raw_value):
    k = key.encode('utf-8')
    body = bytes([1, len(k)]) + k + (raw_value or b'')
    head = u32(len(body) + 8) + body
    return head + u32(zlib.crc32(head) & 0xFFFFFFFF)


def write_box(name, frames):
    with open(os.path.join(HERE, name + '.hive'), 'wb') as f:
        for key, raw in frames:
            f.write(frame(key, raw))


def main():
    write_box('setting', [
        ('themeMode', value(0)),
        ('defaultVideoQa', value(80)),
        ('enableHA', value(False)),
        ('recordSearchHistory', value(True)),
        ('saveReply', value(True)),
        ('preferCodecs', value(Strings(['HEVC', 'AVC']))),
        ('mineTabs', value(Dynamic([0, 2]))),
        ('uiScale', value(1.25)),
        ('buvid', value('XY0000000000000000000000000000000FAKE')),
        ('windowSize', value(Doubles([1280.0, 800.0]))),
        ('oldRemovedKey', value(True)),
        ('enableLog', value(True)),
        # 后写覆盖先写；只有键的帧是删除。
        ('themeMode', value(1)),
        ('enableLog', None),
    ])
    write_box('video', [
        ('playRepeat', value(2)),
        ('speedsList', value(Doubles([0.5, 1.0, 1.5, 2.0]))),
    ])
    write_box('localcache', [
        ('historyPause', value(True)),
        ('blackMids', value(IntSet([20000001, 20000002]))),
        ('danmakuFilterRules', rule_filter(['剧透'], ['^测试.*$'], ['FAKEHASH'])),
        ('mixinKey', value('FAKE-MIXIN-KEY')),
        ('timeStamp', value(1700000000000)),
    ])
    write_box('historyword', [
        ('cacheList', value(Strings(['测试关键词', 'keyword']))),
    ])
    write_box('watchprogress', [
        ('30000001', value(12345)),
        ('30000002', value(0)),
    ])
    write_box('reply', [
        ('40000001', value(Bytes(b'\x08\x01'))),
    ])
    write_box('account', [
        ('10000001', login_account(
            {
                'DedeUserID': '10000001',
                'DedeUserID__ckMd5': 'REDACTED-MD5-1',
                'SESSDATA': 'REDACTED-SESSDATA-1',
                'bili_jct': 'REDACTED-JCT-1',
                'sid': 'REDACTED-SID-1',
                'buvid3': 'REDACTED-BUVID3-1infoc',
            },
            'REDACTED-ACCESS-KEY-1',
            'REDACTED-REFRESH-1',
            [0, 1, 3],
            'XY000000000000000000000000000000000001',
        )),
        ('10000002', login_account(
            {
                'DedeUserID': '10000002',
                'SESSDATA': 'REDACTED-SESSDATA-2',
                'bili_jct': 'REDACTED-JCT-2',
            },
            None,
            None,
            [2],
            None,
        )),
    ])
    write_box('userinfojson', [
        ('userInfoCache', value('{"mid":10000001,"uname":"FAKE-USER"}')),
    ])


if __name__ == '__main__':
    main()
