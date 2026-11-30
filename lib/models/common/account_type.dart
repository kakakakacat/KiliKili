import 'package:kilikili/rust/api/account.dart' show AccountSlot;

/// 账号槽位。顺序（下标）存进了 Hive，与 Rust `AccountSlot` 一一对应，
/// 哪个接口用哪个槽位由 Rust 判定（#406）。这里只留名称文案。
enum AccountType {
  main('主账号'),
  heartbeat('记录观看'),
  recommend('推荐'),
  video('视频取流'),
  ;

  final String title;
  const AccountType(this.title);

  static AccountType fromSlot(AccountSlot slot) => switch (slot) {
    AccountSlot.main => main,
    AccountSlot.heartbeat => heartbeat,
    AccountSlot.recommend => recommend,
    AccountSlot.video => video,
  };

  AccountSlot get slot => switch (this) {
    main => AccountSlot.main,
    heartbeat => AccountSlot.heartbeat,
    recommend => AccountSlot.recommend,
    video => AccountSlot.video,
  };
}
