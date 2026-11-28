import 'dart:convert';
import 'dart:io';

import 'package:flutter_test/flutter_test.dart';

/// #150 的一次性对照：旧 `OpusPicModel.fromJson` 对 `src` 的投影与
/// Rust 快照逐项一致。刻意不 import `lib/`，以便未打 SDK 补丁时运行。
/// 样本是手工构造的，只证明字段映射，真实响应仍需补入 #150。
void main() {
  const dir = 'rust/crates/bili-api/tests/fixtures/dyn_pic';

  test('图片 src 与旧解析逐项一致', () {
    final raw = jsonDecode(
      File('$dir/sample.raw.json').readAsStringSync(),
    ) as Map<String, dynamic>;
    final snapshot = jsonDecode(
      File('$dir/sample.rust.json').readAsStringSync(),
    ) as Map<String, dynamic>;
    final oldItems = (raw['data'] as List<dynamic>)
        .map((e) => (e as Map<String, dynamic>)['src'] as String?)
        .toList();
    final rustItems = (snapshot['items'] as List<dynamic>)
        .map((e) => (e as Map<String, dynamic>)['src'] as String)
        .toList();
    expect(rustItems, oldItems);
  });
}
