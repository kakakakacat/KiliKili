import 'package:kilikili/common/widgets/video_card/cover_scrim_card.dart';
import 'package:kilikili/common/skeleton/video_card_v.dart';
import 'package:kilikili/common/sliver_single_child_delegate.dart';
import 'package:kilikili/common/style.dart';
import 'package:kilikili/common/widgets/flutter/refresh_indicator.dart';
import 'package:kilikili/common/widgets/loading_widget/http_error.dart';
import 'package:kilikili/common/widgets/scaffold/simple_scaffold.dart';
import 'package:kilikili/http/loading_state.dart';
import 'package:kilikili/services/rust/rust_space.dart';
import 'package:kilikili/pages/member_coin_arc/controller.dart';
import 'package:kilikili/pages/member_coin_arc/widgets/item.dart';
import 'package:kilikili/utils/accounts.dart';
import 'package:kilikili/utils/grid.dart';
import 'package:kilikili/utils/utils.dart';
import 'package:get/get.dart';
import 'package:material_ui/material_ui.dart';

/// 最近投币（[coin] 为真）/ 最近点赞的全量页。两页只差接口与标题，
/// 基线是两份一样的页面，合成一份。
class MemberCoinLikeArcPage extends StatefulWidget {
  const MemberCoinLikeArcPage({
    super.key,
    required this.coin,
    required this.mid,
    this.name,
  });

  final bool coin;
  final dynamic mid;
  final String? name;

  @override
  State<MemberCoinLikeArcPage> createState() => _MemberCoinLikeArcPageState();
}

class _MemberCoinLikeArcPageState extends State<MemberCoinLikeArcPage> {
  late final mid = Accounts.main.mid;
  late final MemberCoinLikeArcController _ctr;

  @override
  void initState() {
    super.initState();
    _ctr = Get.put(
      MemberCoinLikeArcController(coin: widget.coin, mid: widget.mid),
      tag: Utils.makeHeroTag(widget.mid),
    );
  }

  @override
  Widget build(BuildContext context) {
    final padding = MediaQuery.viewPaddingOf(context);
    return SimpleScaffold(
      appBar: AppBar(
        title: Text(
          '${widget.mid == mid ? '我' : '${widget.name}'}'
          '${widget.coin ? '的最近投币' : '的推荐'}',
        ),
      ),
      body: refreshIndicator(
        onRefresh: _ctr.onRefresh,
        child: CustomScrollView(
          physics: const AlwaysScrollableScrollPhysics(),
          slivers: [
            SliverPadding(
              padding: EdgeInsets.only(
                top: 7,
                left: Style.safeSpace + padding.left,
                right: Style.safeSpace + padding.right,
                bottom: padding.bottom + 100,
              ),
              sliver: Obx(() => _buildBody(_ctr.loadingState.value)),
            ),
          ],
        ),
      ),
    );
  }

  late final gridDelegate = SliverGridDelegateWithExtentAndRatio(
    mainAxisSpacing: Style.cardSpace,
    crossAxisSpacing: Style.cardSpace,
    maxCrossAxisExtent: Grid.smallCardWidth,
    childAspectRatio: Style.coverCardRatio,
    mainAxisExtent: CoverScrimCard.textExtent(),
  );

  Widget _buildBody(LoadingState<List<CoinLikeArcItem>?> loadingState) {
    return switch (loadingState) {
      Loading() => SliverGrid(
        gridDelegate: gridDelegate,
        delegate: const SliverSingleChildDelegate(
          count: 16,
          child: VideoCardVSkeleton(),
        ),
      ),
      Success(:final response) =>
        response != null && response.isNotEmpty
            ? SliverGrid.builder(
                gridDelegate: gridDelegate,
                itemCount: response.length,
                itemBuilder: (context, index) {
                  if (index == response.length - 1) {
                    _ctr.onLoadMore();
                  }
                  return MemberCoinLikeItem(item: response[index]);
                },
              )
            : HttpError(onReload: _ctr.onReload),
      Error(:final errMsg) => HttpError(
        errMsg: errMsg,
        onReload: _ctr.onReload,
      ),
    };
  }
}
