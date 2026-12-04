import 'package:kilikili/common/widgets/message_unread.dart';
import 'package:kilikili/common/skeleton/msg_feed_sys_msg_.dart';
import 'package:kilikili/common/sliver_single_child_delegate.dart';
import 'package:kilikili/common/widgets/dialog/dialog.dart';
import 'package:kilikili/common/widgets/flutter/list_tile.dart';
import 'package:kilikili/common/widgets/flutter/refresh_indicator.dart';
import 'package:kilikili/common/widgets/gesture/tap_gesture_recognizer.dart';
import 'package:kilikili/common/widgets/loading_widget/http_error.dart';
import 'package:kilikili/common/widgets/scaffold/simple_scaffold.dart';
import 'package:kilikili/http/loading_state.dart';
import 'package:kilikili/services/rust/rust_msg.dart';
import 'package:kilikili/pages/msg_feed_top/sys_msg/controller.dart';
import 'package:kilikili/utils/app_scheme.dart';
import 'package:kilikili/utils/page_utils.dart';
import 'package:kilikili/utils/platform_utils.dart';
import 'package:flutter_smart_dialog/flutter_smart_dialog.dart';
import 'package:get/get.dart';
import 'package:material_ui/material_ui.dart' hide ListTile;

class SysMsgPage extends StatefulWidget {
  const SysMsgPage({super.key});

  @override
  State<SysMsgPage> createState() => _SysMsgPageState();
}

class _SysMsgPageState extends State<SysMsgPage> {
  final _sysMsgController = Get.put(SysMsgController());

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    return SimpleScaffold(
      appBar: AppBar(title: const Text('系统通知')),
      body: refreshIndicator(
        onRefresh: _sysMsgController.onRefresh,
        child: CustomScrollView(
          physics: const AlwaysScrollableScrollPhysics(),
          slivers: [
            SliverPadding(
              padding: EdgeInsets.only(
                bottom: MediaQuery.viewPaddingOf(context).bottom + 100,
              ),
              sliver: Obx(
                () => _buildBody(theme, _sysMsgController.loadingState.value),
              ),
            ),
          ],
        ),
      ),
    );
  }

  Widget _buildBody(
    ThemeData theme,
    LoadingState<List<SysMsgItem>?> loadingState,
  ) {
    switch (loadingState) {
      case Loading():
        return const SliverSafeArea(
          top: false,
          bottom: false,
          sliver: SliverPrototypeExtentList(
            prototypeItem: MsgFeedSysMsgSkeleton(),
            delegate: SliverSingleChildDelegate(
              count: 12,
              child: MsgFeedSysMsgSkeleton(),
            ),
          ),
        );
      case Success(:final response):
        if (response != null && response.isNotEmpty) {
          final divider = Divider(
            indent: 72,
            endIndent: 20,
            height: 6,
            color: Colors.grey.withValues(alpha: 0.1),
          );
          return SliverList.separated(
            itemCount: response.length,
            itemBuilder: (context, int index) {
              if (index == response.length - 1) {
                _sysMsgController.onLoadMore();
              }
              final item = response[index];
              void onLongPress() => showConfirmDialog(
                context: context,
                title: const Text('确定删除该通知?'),
                onConfirm: () => _sysMsgController.onRemove(item.id, index),
              );
              return ListTile(
                safeArea: true,
                onLongPress: onLongPress,
                onSecondaryTap: PlatformUtils.isMobile ? null : onLongPress,
                title: Text(
                  "${item.title}",
                  style: theme.textTheme.titleMedium,
                ),
                subtitle: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    if (_sysMsgController.unread.ids.contains(item.id))
                      const MessageUnreadLabel(),
                    const SizedBox(height: 4),
                    Text.rich(
                      _buildContent(theme, item.content ?? ''),
                      style: TextStyle(
                        fontSize: 14,
                        color: theme.colorScheme.onSurface.withValues(
                          alpha: 0.85,
                        ),
                      ),
                    ),
                    const SizedBox(height: 5),
                    Align(
                      alignment: Alignment.centerRight,
                      child: Text(
                        "${item.timeAt}",
                        maxLines: 1,
                        overflow: TextOverflow.ellipsis,
                        style: theme.textTheme.bodyMedium!.copyWith(
                          fontSize: 13,
                          color: theme.colorScheme.outline,
                        ),
                      ),
                    ),
                  ],
                ),
              );
            },
            separatorBuilder: (context, index) => divider,
          );
        }
        return HttpError(onReload: _sysMsgController.onReload);
      case Error(:final errMsg):
        return HttpError(
          errMsg: errMsg,
          onReload: _sysMsgController.onReload,
        );
    }
  }

  /// 正文切段与每段去哪由 Rust 给（`RustMsg.sysMsgSegments`，#551），
  /// 这里只按种类上色、接点击。
  InlineSpan _buildContent(ThemeData theme, String content) {
    final linkStyle = TextStyle(color: theme.colorScheme.primary);
    return TextSpan(
      children: [
        for (final seg in RustMsg.sysMsgSegments(content))
          switch (seg.kind) {
            SysMsgSegmentKind.plain => TextSpan(text: seg.text),
            SysMsgSegmentKind.url => TextSpan(
              text: seg.text,
              style: linkStyle,
              recognizer: NoDeadlineTapGestureRecognizer()
                ..onTap = () {
                  try {
                    PiliScheme.routePushFromUrl(seg.url!);
                  } catch (err) {
                    SmartDialog.showToast(err.toString());
                  }
                },
            ),
            SysMsgSegmentKind.video => TextSpan(
              text: seg.text,
              style: linkStyle,
              recognizer: NoDeadlineTapGestureRecognizer()
                ..onTap = () => PiliScheme.videoPush(seg.aid!, seg.bvid!),
            ),
            SysMsgSegmentKind.dynamicId => TextSpan(
              text: seg.text,
              style: linkStyle,
              recognizer: NoDeadlineTapGestureRecognizer()
                ..onTap = () {
                  PageUtils.pushDynFromId(id: seg.dynId!).catchError(
                    (err) => SmartDialog.showToast(err.toString()),
                  );
                },
            ),
          },
      ],
    );
  }
}
