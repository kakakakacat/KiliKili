import 'package:kilikili/http/constants.dart';
import 'package:kilikili/utils/accounts/account.dart';
import 'package:kilikili/utils/accounts/account_manager/account_mgr.dart';

/// Rust 取数路径共用的请求头与 Cookie 取法。
///
/// 这些值的真相源是 Dart 的账号体系；Rust 不保存任何凭据，每次请求由
/// 这里取出、用完即弃（RFC-0001 §2.2）。两条取数路径（详情、取流）各抄
/// 一遍的话，账号头一旦变化就会只改一处。
abstract final class RustRequest {
  /// 账号头 + 拦截器会补上的那几条。
  static List<(String, String)> headersFor(
    Account account, {
    String referer = HttpString.baseUrl,
    String userAgent = 'Dart/3.6 (dart:io)',
  }) => [
    ...account.headers.entries.map((e) => (e.key, e.value)),
    // 拦截器对未显式设置 referer 的请求补这一条
    // （lib/utils/accounts/account_manager/account_mgr.dart）。
    ('referer', referer),
    // 基线 BaseOptions 里带的两条。Http2Adapter 不会自动补 UA。
    ('user-agent', userAgent),
    ('accept-encoding', 'br,gzip'),
  ];

  /// 按接口路径选账号。
  ///
  /// 与拦截器的选法必须一致，否则 Rust 路径与基线用的是**不同账号**
  /// ——这不会报错，只会悄悄换一批结果（接口表里就写着「不同账号搜索结果
  /// 可能不一样」）。所以直接调拦截器同一个函数，表在 `bili_domain::account`
  /// （#406）。
  ///
  /// S10 的八条接口横跨两个桶（索引与排行归 recommend，时间表/评论/追番
  /// 状态落 main），S11a 的直播接口横跨三个桶（分区与推荐归 recommend，H5
  /// 房间信息归 heartbeat，收藏分区与关注的直播落 main）——查表而不是在
  /// 各自的服务里硬编码，就是为了不错这一个。
  static Account accountFor(String path) => AccountManager.findAccount(path);

  /// 取某条接口对应的 Cookie 头。未登录时为 null。
  ///
  /// [endpoint] 可以是相对路径（拼到 `api.bilibili.com`），也可以是完整
  /// URL——直播接口挂在 `api.live.bilibili.com`，`Api.live*` 常量本身
  /// 就是完整 URL。按错主机取 Cookie 不会报错，只会少带几条。
  static Future<String?> cookieFor(Account account, String endpoint) async {
    if (account is NoAccount) return null;
    final uri = Uri.parse(
      endpoint.startsWith('http')
          ? endpoint
          : '${HttpString.apiBaseUrl}$endpoint',
    );
    final cookies = await account.cookieJar.loadForRequest(uri);
    final value = AccountManager.getCookies(cookies);
    return value.isEmpty ? null : value;
  }

  /// 取某个账号的 CSRF token（cookie 里的 `bili_jct`），**只有写操作要传**。
  ///
  /// 未登录、或 cookie 里根本没有 `bili_jct` 时返回 null——此时不伪造一个
  /// 空串：带着空 csrf 发出去，服务端返回的是 `-111`（校验失败），看起来
  /// 像协议问题；不带则是 `-101`（未登录），那才是真实原因。
  ///
  /// `LoginAccount.csrf` 的实现是一串 `!`，cookie 缺了会抛；这里兜住它，
  /// 让「没有 csrf」是一个值而不是一次崩溃。
  static String? csrfFor(Account account) {
    if (account is NoAccount) return null;
    try {
      final value = account.csrf;
      return value.isEmpty ? null : value;
    } catch (_) {
      return null;
    }
  }
}
