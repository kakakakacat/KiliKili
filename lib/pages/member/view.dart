import 'dart:io' show Platform;
import 'dart:math' as math;

import 'package:kilikili/common/style.dart';
import 'package:kilikili/common/widgets/button/icon_button.dart';
import 'package:kilikili/common/widgets/dialog/report_member.dart';
import 'package:kilikili/common/widgets/dynamic_sliver_app_bar/dynamic_sliver_app_bar.dart';
import 'package:kilikili/common/widgets/gesture/tap_gesture_recognizer.dart';
import 'package:kilikili/common/widgets/loading_widget/loading_widget.dart';
import 'package:kilikili/common/widgets/scroll_behavior.dart'
    show NoOverscrollIndicator;
import 'package:kilikili/common/widgets/scroll_physics.dart' show tabBarView;
import 'package:kilikili/http/loading_state.dart';
import 'package:kilikili/services/rust/rust_live.dart';
import 'package:kilikili/pages/member/reserve_item.dart';
import 'package:kilikili/pages/coin_log/controller.dart';
import 'package:kilikili/pages/exp_log/controller.dart';
import 'package:kilikili/pages/log_table/view.dart';
import 'package:kilikili/pages/login_devices/view.dart';
import 'package:kilikili/pages/login_log/controller.dart';
import 'package:kilikili/pages/member/controller.dart';
import 'package:kilikili/pages/member/widget/medal_wall.dart';
import 'package:kilikili/pages/member/widget/reserve_button.dart';
import 'package:kilikili/pages/member/widget/user_info_card.dart';
import 'package:kilikili/pages/member_cheese/view.dart';
import 'package:kilikili/pages/member_contribute/controller.dart';
import 'package:kilikili/pages/member_contribute/view.dart';
import 'package:kilikili/pages/member_dynamics/view.dart';
import 'package:kilikili/pages/member_favorite/view.dart';
import 'package:kilikili/pages/member_home/view.dart';
import 'package:kilikili/pages/member_pgc/view.dart';
import 'package:kilikili/pages/member_shop/view.dart';
import 'package:kilikili/pages/member_video_web/archive/view.dart';
import 'package:kilikili/pages/member_video_web/season_series/view.dart';
import 'package:kilikili/utils/android/android_helper.dart';
import 'package:kilikili/utils/cache_manager.dart';
import 'package:kilikili/utils/date_utils.dart';
import 'package:kilikili/utils/extension/context_ext.dart';
import 'package:kilikili/utils/extension/string_ext.dart';
import 'package:kilikili/utils/num_utils.dart';
import 'package:kilikili/utils/page_utils.dart';
import 'package:kilikili/utils/platform_utils.dart';
import 'package:kilikili/utils/utils.dart';
import 'package:kilikili/services/rust/rust_relation.dart';
import 'package:kilikili/services/rust/rust_space.dart'
    show SpaceMenuItem, spaceMenuItems;
import 'package:kilikili/services/rust/rust_user.dart';
import 'package:extended_nested_scroll_view/extended_nested_scroll_view.dart';
import 'package:flutter_smart_dialog/flutter_smart_dialog.dart';
import 'package:font_awesome_flutter/font_awesome_flutter.dart';
import 'package:get/get.dart';
import 'package:material_ui/material_ui.dart';

class MemberPage extends StatefulWidget {
  const MemberPage({super.key});

  @override
  State<MemberPage> createState() => _MemberPageState();
}

class _MemberPageState extends State<MemberPage> {
  late final int _mid;
  late final String _heroTag;
  late final MemberController _userController;
  PageController? _headerController;
  PageController getHeaderController() =>
      _headerController ??= PageController();

  @override
  void initState() {
    super.initState();
    _mid = int.tryParse(Get.parameters['mid']!) ?? -1;
    _heroTag = Utils.makeHeroTag(_mid);
    _userController = Get.put(
      MemberController(mid: _mid),
      tag: _heroTag,
    );
  }

  @override
  void dispose() {
    _headerController?.dispose();
    _headerController = null;
    _cacheFollowTime = null;
    _cacheMedalData = null;
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context).colorScheme;
    final padding = MediaQuery.viewPaddingOf(context);
    return Material(
      color: theme.surface,
      child: Obx(
        () => switch (_userController.loadingState.value) {
          Loading() => m3eLoading,
          Success(:final response) => ExtendedNestedScrollView(
            onlyOneScrollInBody: true,
            key: _userController.scrollKey,
            scrollBehavior: const NoOverscrollIndicator(),
            pinnedHeaderSliverHeightBuilder: () =>
                kToolbarHeight + MediaQuery.viewPaddingOf(context).top,
            headerSliverBuilder: (context, innerBoxIsScrolled) {
              if (response != null) {
                return [
                  DynamicSliverAppBar.medium(
                    actions: _actions(theme),
                    title: Text(_userController.username ?? ''),
                    flexibleSpace: Obx(
                      () => UserInfoCard(
                        isOwner:
                            _userController.mid == _userController.account.mid,
                        relation: _userController.relation.value,
                        card: response.card!,
                        images: response.images!,
                        onFollow: () => _userController.onFollow(context),
                        live: _userController.live,
                        silence: _userController.silence,
                        headerControllerBuilder: getHeaderController,
                        showLiveMedalWall: _showLiveMedalWall,
                        charges: _userController.charges,
                        chargeCount: _userController.chargeCount,
                        guards: _userController.guards,
                        guardCount: _userController.guardCount,
                        hasMedal: _userController.medal == 1,
                      ),
                    ),
                  ),
                  _profileErrorSliver,
                ];
              }
              return [
                SliverAppBar(
                  pinned: true,
                  actions: _actions(theme),
                  title: Text(_userController.username ?? '用户空间'),
                ),
                _profileErrorSliver,
              ];
            },
            body: _userController.tab2?.isNotEmpty == true
                ? Padding(
                    padding: .only(left: padding.left, right: padding.right),
                    child: Column(
                      children: [
                        if ((_userController.tab2?.length ?? 0) > 1)
                          SizedBox(
                            height: 45,
                            child: TabBar(
                              labelPadding: .zero,
                              controller: _userController.tabController,
                              tabs: _userController.tabs,
                              onTap: _userController.onTapTab,
                              dividerColor: theme.outline.withValues(
                                alpha: 0.2,
                              ),
                            ),
                          ),
                        Expanded(child: _buildBody),
                      ],
                    ),
                  )
                : scrollableError,
          ),
          Error(:final errMsg) => scrollErrorWidget(
            errMsg: errMsg,
            onReload: _userController.onReload,
          ),
        },
      ),
    );
  }

  Widget get _profileErrorSliver => SliverToBoxAdapter(
    child: Obx(() {
      final error = _userController.profileError.value;
      if (error == null) return const SizedBox.shrink();
      return MaterialBanner(
        content: Text('空间资料加载失败：$error'),
        actions: [
          TextButton(
            onPressed: _userController.onReload,
            child: const Text('重试'),
          ),
        ],
      );
    }),
  );

  Widget _reserveBtn(List<MemberReserveItem> list, ColorScheme theme) {
    return IconButton(
      tooltip: '预约',
      onPressed: () => _showReserveList(list),
      icon: ReserveButton(
        count: list.length,
        color: theme.onSurfaceVariant,
        child: const Icon(Icons.notifications_none),
      ),
    );
  }

  void _showReserveList(List<MemberReserveItem> list) {
    showModalBottomSheet(
      context: context,
      useSafeArea: true,
      isScrollControlled: true,
      constraints: BoxConstraints(
        maxWidth: math.min(640, context.mediaQueryShortestSide),
      ),
      builder: (context) {
        final scheme = ColorScheme.of(context);
        return Padding(
          padding: .only(bottom: MediaQuery.viewPaddingOf(context).bottom + 30),
          child: Column(
            mainAxisSize: .min,
            children: [
              InkWell(
                onTap: Get.back,
                borderRadius: Style.bottomSheetRadius,
                child: SizedBox(
                  height: 35,
                  child: Center(
                    child: Container(
                      width: 32,
                      height: 3,
                      decoration: BoxDecoration(
                        color: scheme.outline,
                        borderRadius: const .all(.circular(1.5)),
                      ),
                    ),
                  ),
                ),
              ),
              ...list.map((e) {
                return Builder(
                  builder: (context) {
                    Widget trailing = FilledButton.tonal(
                      onPressed: () async {
                        final isFollow = e.isFollow;
                        final res = await RustUser.spaceReserve(
                          sid: e.sid!,
                          isFollow: isFollow,
                        );
                        if (res.isSuccess) {
                          e
                            ..total += isFollow ? -1 : 1
                            ..isFollow = !isFollow;
                          if (!context.mounted) return;
                          (context as Element).markNeedsBuild();
                        } else {
                          res.toast();
                        }
                      },
                      style: FilledButton.styleFrom(
                        backgroundColor: e.isFollow
                            ? scheme.onInverseSurface
                            : null,
                        foregroundColor: e.isFollow ? scheme.outline : null,
                        tapTargetSize: .shrinkWrap,
                        minimumSize: const Size(68, 40),
                        padding: const .symmetric(horizontal: 10),
                        visualDensity: const .new(horizontal: -2, vertical: -3),
                        shape: const RoundedRectangleBorder(
                          borderRadius: .all(.circular(6)),
                        ),
                      ),
                      child: Text(
                        '${e.isFollow ? '已' : ''}预约',
                        style: const TextStyle(fontSize: 13),
                      ),
                    );
                    if (e.dynamicId?.isNotEmpty ?? false) {
                      trailing = Row(
                        spacing: 8,
                        mainAxisSize: .min,
                        children: [
                          iconButton(
                            tooltip: '预约动态',
                            size: 32,
                            iconSize: 20,
                            iconColor: scheme.outline,
                            icon: const Icon(Icons.open_in_browser),
                            onPressed: () => PageUtils.pushDynFromId(
                              id: e.dynamicId,
                            ),
                          ),
                          trailing,
                        ],
                      );
                    }
                    return ListTile(
                      dense: true,
                      title: Text(
                        e.name!,
                        style: const TextStyle(fontSize: 14),
                      ),
                      subtitle: Padding(
                        padding: const .only(top: 2.0),
                        child: Text.rich(
                          style: TextStyle(fontSize: 12, color: scheme.outline),
                          TextSpan(
                            children: [
                              TextSpan(
                                text:
                                    '${e.descText == null ? '' : '${e.descText}  '}'
                                    '${NumUtils.numFormat(e.total)}人预约',
                              ),
                              if (e.lottery case final lottery?) ...[
                                const TextSpan(text: '\n'),
                                WidgetSpan(
                                  alignment: .middle,
                                  child: Icon(
                                    size: 15,
                                    Icons.card_giftcard,
                                    color: scheme.primary,
                                  ),
                                ),
                                TextSpan(
                                  text: ' ${lottery.text}',
                                  style: TextStyle(
                                    fontSize: 12,
                                    color: scheme.primary,
                                  ),
                                  recognizer:
                                      lottery.jumpUrl?.isNotEmpty == true
                                      ? (NoDeadlineTapGestureRecognizer()
                                          ..onTap = () => Get.toNamed(
                                            '/webview',
                                            parameters: {
                                              'url': lottery.jumpUrl!,
                                            },
                                          ))
                                      : null,
                                ),
                              ],
                            ],
                          ),
                        ),
                      ),
                      trailing: trailing,
                    );
                  },
                );
              }),
            ],
          ),
        );
      },
    );
  }

  List<Widget> _actions(ColorScheme theme) => [
    if (_userController.reserves?.isNotEmpty ?? false)
      _reserveBtn(_userController.reserves!, theme),
    IconButton(
      tooltip: '搜索',
      onPressed: () => Get.toNamed(
        '/memberSearch?mid=$_mid&uname=${_userController.username}',
      ),
      icon: const Icon(Icons.search_outlined),
    ),
    PopupMenuButton(
      icon: const Icon(Icons.more_vert),
      itemBuilder: (_) => _menuEntries(theme),
    ),
    const SizedBox(width: 4),
  ];

  PopupMenuItem _menuItem(
    VoidCallback onTap,
    IconData icon,
    String text, {
    double size = 19,
    Color? color,
  }) => PopupMenuItem(
    onTap: onTap,
    child: Row(
      mainAxisSize: MainAxisSize.min,
      children: [
        Icon(icon, size: size, color: color),
        const SizedBox(width: 10),
        Text(text, style: color == null ? null : TextStyle(color: color)),
      ],
    ),
  );

  /// 有哪几项、按什么顺序由 Rust 定（`bili_domain::space_rules`，#460），
  /// 这里只给每一项配文案、图标与动作。
  List<PopupMenuEntry> _menuEntries(ColorScheme theme) {
    final account = _userController.account;
    final owner = account.mid == _mid;
    final items = spaceMenuItems(
      owner: owner,
      loggedIn: account.isLogin,
      relation: _userController.relation.value,
      followedMe: _userController.isFollowed == 1,
      vip:
          (_userController.loadingState.value.dataOrNull?.card?.vipStatus ??
              0) >
          0,
      shortcut: PlatformUtils.isMobile,
      webArchive: Get.isRegistered<MemberContributeCtr>(tag: _heroTag),
    );
    return [
      for (final item in items) ...switch (item) {
        SpaceMenuItem.block => [
          _menuItem(
            () => _userController.blockUser(context),
            Icons.block,
            !_userController.isBlocked ? '加入黑名单' : '移除黑名单',
          ),
        ],
        SpaceMenuItem.removeFan => [
          _menuItem(
            _userController.onRemoveFan,
            Icons.remove_circle_outline_outlined,
            '移除粉丝',
          ),
        ],
        SpaceMenuItem.share => [
          _menuItem(
            _userController.shareUser,
            Icons.share_outlined,
            owner ? '分享我的主页' : '分享UP主',
          ),
        ],
        SpaceMenuItem.shortcut => [
          _menuItem(_createShortcut, Icons.add_box_outlined, '添加至桌面'),
        ],
        SpaceMenuItem.webArchive => [
          _menuItem(_toWebArchive, Icons.extension_outlined, '网页投稿'),
        ],
        SpaceMenuItem.vipExp => [
          _menuItem(
            _userController.vipExpAdd,
            Icons.upcoming_outlined,
            '大会员经验',
          ),
        ],
        SpaceMenuItem.loginDevices => [
          _menuItem(
            () => Get.to(const LoginDevicesPage()),
            Icons.devices,
            '登录设备',
            size: 18,
          ),
        ],
        SpaceMenuItem.loginLog => [
          _menuItem(
            () => Get.to(const LogPage(), arguments: LoginLogController()),
            Icons.login,
            '登录记录',
            size: 18,
          ),
        ],
        SpaceMenuItem.coinLog => [
          _menuItem(
            () => Get.to(const LogPage(), arguments: CoinLogController()),
            FontAwesomeIcons.b,
            '硬币记录',
            size: 16,
          ),
        ],
        SpaceMenuItem.expLog => [
          _menuItem(
            () => Get.to(const LogPage(), arguments: ExpLogController()),
            Icons.linear_scale,
            '经验记录',
            size: 18,
          ),
        ],
        SpaceMenuItem.spaceSetting => [
          _menuItem(
            () => Get.toNamed('/spaceSetting'),
            Icons.settings_outlined,
            '空间设置',
          ),
        ],
        SpaceMenuItem.followTime => [
          _menuItem(_showFollowTime, Icons.more_time_outlined, '关注时间'),
        ],
        SpaceMenuItem.report => [
          const PopupMenuDivider(),
          _menuItem(
            () => showMemberReportDialog(
              context,
              name: _userController.username,
              mid: _mid,
            ),
            Icons.error_outline,
            '举报',
            color: theme.error,
          ),
        ],
      },
    ];
  }

  Widget get _buildBody => tabBarView(
    hitTestBehavior: .translucent,
    controller: _userController.tabController,
    children: _userController.tab2!.map((item) {
      return switch (item.param!) {
        'home' => MemberHome(heroTag: _heroTag),
        'dynamic' => MemberDynamicsPage(mid: _mid),
        'contribute' => Obx(
          () => MemberContribute(
            heroTag: _heroTag,
            initialIndex: _userController.contributeInitialIndex.value,
            mid: _mid,
          ),
        ),
        'bangumi' => MemberBangumi(
          heroTag: _heroTag,
          mid: _mid,
        ),
        'favorite' => MemberFavorite(
          heroTag: _heroTag,
          mid: _mid,
        ),
        'cheese' => MemberCheese(
          heroTag: _heroTag,
          mid: _mid,
        ),
        'shop' => MemberShop(
          heroTag: _heroTag,
          mid: _mid,
        ),
        _ => Center(child: Text(item.title ?? '')),
      };
    }).toList(),
  );

  String? _cacheFollowTime;
  Future<void> _showFollowTime() async {
    void onShow() {
      if (!mounted) return;
      showDialog(
        context: context,
        builder: (context) => AlertDialog(
          title: Text(_userController.username ?? ''),
          content: Text(_cacheFollowTime!),
          actions: [
            TextButton(
              onPressed: Get.back,
              child: Text(
                '关闭',
                style: TextStyle(color: ColorScheme.of(context).outline),
              ),
            ),
          ],
        ),
      );
    }

    if (_cacheFollowTime != null) {
      onShow();
      return;
    }
    final res = await RustRelation.userRelation(_mid);
    if (res case Success(:final response)) {
      if (response.mtime == null) return;
      _cacheFollowTime =
          '关注时间: ${DateFormatUtils.longFormatDs.format(
            DateTime.fromMillisecondsSinceEpoch(response.mtime! * 1000),
          )}';
      onShow();
    } else {
      res.toast();
    }
  }

  LiveMedalWall? _cacheMedalData;
  Future<void> _showLiveMedalWall() async {
    void onShow() {
      if (!mounted) return;
      showDialog(
        context: context,
        builder: (context) => MedalWall(response: _cacheMedalData!),
      );
    }

    if (_cacheMedalData != null) {
      onShow();
      return;
    }
    SmartDialog.showLoading();
    final res = await RustLive.medalWall(mid: _mid);
    SmartDialog.dismiss();
    if (res case Success(:final response)) {
      _cacheMedalData = response;
      onShow();
    } else {
      res.toast();
    }
  }

  void _toWebArchive() {
    try {
      final ctr = Get.find<MemberContributeCtr>(tag: _heroTag);
      final item = ctr.items?[ctr.tabController?.index ?? 0];
      if (item != null) {
        final id = (item.seasonId ?? item.seriesId)?.toInt();
        if (id != null) {
          MemberSSWeb.toMemberSSWeb(
            type: item.seasonId != null ? .season : .series,
            id: id,
            mid: _mid,
            name: _userController.username ?? '',
          );
          return;
        }
      }
      MemberVideoWeb.toMemberVideoWeb(
        mid: _mid,
        name: _userController.username ?? '',
      );
    } catch (e) {
      SmartDialog.showToast(e.toString());
    }
  }

  void _createShortcut() {
    if (Platform.isIOS) {
      PageUtils.launchURL(
        'https://www.bilibili.com/blackboard/disablelink/go-to-up-space.html?mid=$_mid',
      );
    } else if (Platform.isAndroid) {
      _createShortcutAndroid();
    }
  }

  Future<void> _createShortcutAndroid() async {
    try {
      SmartDialog.showLoading();
      final file = (await CacheManager.manager.getSingleFile(
        '${_userController.userAvatar!}@200w_200h.webp'.http2https,
      ));
      SmartDialog.dismiss();
      PiliAndroidHelper.createShortcut(
        _userController.mid.toString(),
        'bilibili://space/${_userController.mid}',
        _userController.username!,
        file.path,
      );
    } catch (e) {
      SmartDialog.showToast(e.toString());
    }
  }
}
