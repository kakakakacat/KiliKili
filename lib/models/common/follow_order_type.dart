/// 关注列表的排序。接口的 `order_type` 取值在 Rust
/// （`bili_domain::user_list::follow_order_type`，#429），这里只留文案；
/// 枚举的下标存进了设置（`SettingBoxKey.followOrderType`），顺序别动。
enum FollowOrderType {
  def('最近关注'),
  attention('最常访问'),
  ;

  final String title;

  const FollowOrderType(this.title);
}
