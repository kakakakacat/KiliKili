/// 设置页「用户页默认展示TAB」的选项表。
///
/// 只剩设置页的静态选项与文案：哪些标签认识、「小店」开关、初始标签怎么
/// 选，都已下沉到 `bili_domain::space_rules`（#457），空间页把 [name]
/// 原样交给 Rust。这张表留在宿主是因为它绑着 `Pref.memberTab` 存的下标
/// 与设置页的单选框，随设置页迁到 Slint 时删（EPIC #352 之后的设置模块）。
enum MemberTabType {
  def('默认'),
  home('主页'),
  dynamic('动态'),
  contribute('投稿'),
  favorite('收藏'),
  bangumi('番剧'),
  cheese('课堂'),
  shop('小店'),
  ;

  final String title;
  const MemberTabType(this.title);
}
