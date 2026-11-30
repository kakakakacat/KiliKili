import 'dart:convert';
import 'dart:io';

import 'package:flutter_test/flutter_test.dart';

/// 投屏取流（#390）的一次性基线对照，机制见 ADR-011 决策五。
///
/// `VideoHttp.tvPlayUrl` 已随本次迁移删除，没有还活着的基线可借，于是
/// `_baseline` 是迁移前那几行解析的**逐行转写**（取自合并前的
/// `lib/http/video.dart`），刻意不 import `lib/`。转写时不许顺手修正：
/// 备用地址里的空串照留、非字符串元素丢掉、只看第一段 `durl`。
///
/// 快照由 `rust/crates/bili-api/tests/tv_play_url_golden.rs` 冻结；fixture
/// 来源写在那个文件头。
void main() {
  const dir = 'rust/crates/bili-api/tests/fixtures/tv_play_url';

  for (final name in ['ugc', 'backup', 'empty_url']) {
    test('$name：Rust 快照与基线一致', () {
      final raw =
          jsonDecode(File('$dir/$name.raw.json').readAsStringSync())
              as Map<String, dynamic>;
      final snapshot =
          (jsonDecode(File('$dir/$name.rust.json').readAsStringSync()) as List)
              .cast<String>();
      expect(snapshot, _baseline(raw));
    });
  }
}

/// 迁移前 `VideoHttp.tvPlayUrl` 的成功分支（`code == 0`）。
List<String> _baseline(Map<String, dynamic> data) {
  final first = (data['data']?['durl'] as List?)?.firstOrNull;
  if (first == null) return const [];
  return [
    if (first['url'] case final String url when url.isNotEmpty) url,
    ...?(first['backup_url'] as List?)?.whereType<String>(),
  ];
}
