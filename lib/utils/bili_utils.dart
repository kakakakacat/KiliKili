import 'package:kilikili/common/widgets/svg/level_icon.dart';
import 'package:kilikili/services/rust/rust_fav.dart';
import 'package:material_ui/material_ui.dart';

abstract final class BiliUtils {
  /// 收藏夹公开/私密的文案。判定（属性位）在 Rust（#420），这里只给文案。
  static String isPublicFavText(int? attr) {
    if (attr == null) {
      return '';
    }
    return RustFav.isPublicFolder(attr) ? '公开' : '私密';
  }

  // https://s1.hdslb.com/bfs/svg-next/font/2025-10-27/freshspace-zpjpp3aqht.css
  static Widget levelPicture(
    int level, {
    bool isSeniorMember = false,
    double height = 11,
  }) {
    return UserLevel(level, height: height, flash: isSeniorMember);
  }

  static String? pgcType2Label(int? pgcType) => switch (pgcType) {
    -1 => '课程',
    1 => '番剧',
    2 => '电影',
    3 => '纪录片',
    4 => '国创',
    5 => '电视剧',
    6 => '漫画',
    7 => '综艺',
    _ => null,
  };

  static bool isDynOrArticle(Object? type) => switch (type) {
    String() => type == '11' || type == '17' || type == '12',
    int() => type == 11 || type == 17 || type == 12,
    _ => false,
  };
}
