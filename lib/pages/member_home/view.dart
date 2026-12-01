import 'package:kilikili/common/widgets/video_card/cover_scrim_card.dart';
import 'package:kilikili/common/style.dart';
import 'package:kilikili/common/widgets/button/more_btn.dart';
import 'package:kilikili/common/widgets/loading_widget/loading_widget.dart';
import 'package:kilikili/common/widgets/scroll_physics.dart'
    show platformAlwaysClampingPhysics;
import 'package:kilikili/http/loading_state.dart';
import 'package:kilikili/models_new/space/space_archive/item.dart';
import 'package:kilikili/services/rust/rust_space.dart' as rust;
import 'package:kilikili/pages/member/controller.dart';
import 'package:kilikili/pages/member_article/widget/item.dart';
import 'package:kilikili/pages/member_audio/widgets/item.dart';
import 'package:kilikili/pages/member_coin_arc/view.dart';
import 'package:kilikili/pages/member_comic/widgets/item.dart';
import 'package:kilikili/pages/member_contribute/controller.dart';
import 'package:kilikili/pages/member_home/widgets/fav_item.dart';
import 'package:kilikili/pages/member_home/widgets/video_card_v_member_home.dart';
import 'package:kilikili/pages/member_opus/widgets/opus_grid.dart';
import 'package:kilikili/pages/member_pgc/widgets/pgc_card_v_member_pgc.dart';
import 'package:kilikili/utils/grid.dart';
import 'package:kilikili/utils/page_utils.dart';
import 'package:flutter/rendering.dart'
    show BoxHitTestEntry, BoxHitTestResult, RenderObjectWithChildMixin;
import 'package:flutter/services.dart'
    show
        MouseTrackerAnnotation,
        PointerEnterEventListener,
        PointerExitEventListener;
import 'package:flutter_smart_dialog/flutter_smart_dialog.dart';
import 'package:get/get.dart';
import 'package:material_ui/material_ui.dart';

part 'package:kilikili/pages/member_home/widgets/live_item.dart';

class MemberHome extends StatefulWidget {
  const MemberHome({super.key, this.heroTag});

  final String? heroTag;

  @override
  State<MemberHome> createState() => _MemberHomeState();
}

class _MemberHomeState extends State<MemberHome>
    with AutomaticKeepAliveClientMixin {
  @override
  bool get wantKeepAlive => true;

  late final _ctr = Get.find<MemberController>(tag: widget.heroTag);

  late bool isVertical;
  late ColorScheme colorScheme;

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    colorScheme = ColorScheme.of(context);
    isVertical = MediaQuery.widthOf(context) < 600;
  }

  @override
  Widget build(BuildContext context) {
    super.build(context);
    return _buildBody(_ctr.loadingState.value);
  }

  late final gridDelegateV = OpusGridDelegate(
    mainAxisSpacing: Style.cardSpace,
    crossAxisSpacing: Style.cardSpace,
    maxCrossAxisExtent: Grid.smallCardWidth,
    childAspectRatio: Style.coverCardRatio,
    mainAxisExtent: CoverScrimCard.textExtent(),
  );

  late final gridDelegateH = OpusGridDelegateFixedMainAxisExtent(
    mainAxisSpacing: 2,
    mainAxisExtent: 110,
    maxCrossAxisExtent: Grid.smallCardWidth * 2,
  );

  late final gridDelegatePgc = OpusGridDelegate(
    mainAxisSpacing: Style.cardSpace,
    crossAxisSpacing: Style.cardSpace,
    maxCrossAxisExtent: Grid.smallCardWidth * 0.6,
    childAspectRatio: 0.75,
    mainAxisExtent: CoverScrimCard.textExtent(),
  );

  Widget _buildBody(LoadingState<rust.SpacePage?> loadingState) {
    switch (loadingState) {
      case Loading():
        return m3eLoading;
      case Success(:final response):
        if (response == null) return scrollableError;

        // 摆哪几块、顺序、数量、眼睛与「查看更多」去哪都由 Rust 定
        // （`space_rules::space_home_sections`），这里只按块画。
        return CustomScrollView(
          physics: platformAlwaysClampingPhysics,
          slivers: [
            for (final section in response.homeSections)
              ..._buildSection(response, section),
            if (response.liveHint) _buildLiveItem,
            SliverToBoxAdapter(
              child: SizedBox(
                height: 100 + MediaQuery.viewPaddingOf(context).bottom,
              ),
            ),
          ],
        );
      case Error(:final errMsg):
        return scrollErrorWidget(errMsg: errMsg);
    }
  }

  Iterable<Widget> _buildSection(
    rust.SpacePage page,
    rust.SpaceHomeSection section,
  ) {
    return switch (section.block) {
      rust.SpaceHomeBlock.archive => _buildArchive(
        section,
        page.archive!.items,
      ),
      rust.SpaceHomeBlock.favourite => _buildFavourite(
        section,
        page.favourite!.items,
      ),
      rust.SpaceHomeBlock.coinArchive => _buildRecent(
        section,
        '最近投币的视频',
        page.coinArchive!.items,
      ),
      rust.SpaceHomeBlock.likeArchive => _buildRecent(
        section,
        '最近点赞的视频',
        page.likeArchive!.items,
      ),
      rust.SpaceHomeBlock.article => _buildArticle(
        section,
        page.article!.items,
      ),
      rust.SpaceHomeBlock.audio => _buildAudio(section, page.audio!.items),
      rust.SpaceHomeBlock.comic => _buildComic(section, page.comic!.items),
      rust.SpaceHomeBlock.season => _buildSeason(
        section,
        page.season!.items,
      ),
    };
  }

  Widget get _buildLiveItem {
    final live = _ctr.live;
    return SliverToBoxAdapter(
      child: Padding(
        padding: const .only(top: 20),
        child: _LiveItem(
          color: colorScheme.surfaceContainerHigh,
          child: GestureDetector(
            behavior: .opaque,
            onTap: () => PageUtils.toLiveRoom(live?.roomId?.toInt()),
            child: Padding(
              padding: const .symmetric(vertical: 11),
              child: Text.rich(
                TextSpan(
                  children: [
                    WidgetSpan(
                      alignment: .middle,
                      child: Icon(
                        size: 18,
                        Icons.bar_chart_rounded,
                        color: colorScheme.onSurfaceVariant,
                      ),
                    ),
                    const TextSpan(text: ' TA现在并没有直播，去TA直播间'),
                  ],
                ),
                textAlign: .center,
                style: TextStyle(color: colorScheme.onSurfaceVariant),
              ),
            ),
          ),
        ),
      ),
    );
  }

  void _onMore(rust.SpaceHomeSection section) {
    switch (section.more) {
      case rust.SpaceHomeMoreKind.tab:
        final subIndex = section.subIndex?.toInt();
        if (subIndex != null) {
          try {
            final contributeCtr = Get.find<MemberContributeCtr>(
              tag: widget.heroTag,
            );
            if (contributeCtr.tabController?.index != subIndex) {
              contributeCtr.tabController?.index = subIndex;
            }
          } catch (e) {
            _ctr.contributeInitialIndex.value = subIndex;
          }
        }
        _ctr.tabController?.animateTo(section.tabIndex.toInt());
      case rust.SpaceHomeMoreKind.coinArchive:
        Get.to(
          MemberCoinLikeArcPage(coin: true, mid: _ctr.mid, name: _ctr.username),
        );
      case rust.SpaceHomeMoreKind.likeArchive:
        Get.to(
          MemberCoinLikeArcPage(
            coin: false,
            mid: _ctr.mid,
            name: _ctr.username,
          ),
        );
      case rust.SpaceHomeMoreKind.unsupported:
        SmartDialog.showToast('view ${section.block.name}');
    }
  }

  Widget _header(rust.SpaceHomeSection section, String title) {
    final outline = colorScheme.outline;
    final visible = section.visible;
    return SliverToBoxAdapter(
      child: Padding(
        padding: const .symmetric(horizontal: 16, vertical: 12),
        child: Row(
          mainAxisAlignment: .spaceBetween,
          children: [
            Text.rich(
              TextSpan(
                children: [
                  TextSpan(text: '$title '),
                  TextSpan(
                    text: section.count.toString(),
                    style: TextStyle(fontSize: 13, color: outline),
                  ),
                  if (visible != null)
                    WidgetSpan(
                      alignment: .middle,
                      child: Padding(
                        padding: const .only(left: 10),
                        child: Icon(
                          visible ? Icons.visibility : Icons.visibility_off,
                          size: 17,
                          color: outline,
                        ),
                      ),
                    ),
                ],
              ),
            ),
            moreTextButton(onTap: () => _onMore(section), color: outline),
          ],
        ),
      ),
    );
  }

  Iterable<Widget> _buildArchive(
    rust.SpaceHomeSection section,
    List<rust.SpaceArchiveItem> archives,
  ) sync* {
    yield _header(section, '视频');
    yield SliverToBoxAdapter(
      child: Padding(
        padding: const .symmetric(horizontal: Style.safeSpace),
        child: OpusGridBuilder(
          childCount: archives.length,
          gridDelegate: gridDelegateV,
          builder: (context, opusGridInfo) => archives
              .take(
                isVertical
                    ? opusGridInfo.crossAxisCount * 2
                    : opusGridInfo.crossAxisCount,
              )
              .map(SpaceArchiveItem.fromRust)
              .map(VideoCardVMemberHome.new)
              .toList(),
        ),
      ),
    );
  }

  Iterable<Widget> _buildFavourite(
    rust.SpaceHomeSection section,
    List<rust.SpaceFavItem> favourites,
  ) sync* {
    yield _header(section, '收藏');
    yield SliverToBoxAdapter(
      child: OpusGridBuilder(
        gridDelegate: gridDelegateH,
        childCount: favourites.length,
        builder: (context, opusGridInfo) => favourites
            .take(opusGridInfo.crossAxisCount)
            .map(
              (e) => MemberFavItem(
                mediaId: e.mediaId?.toInt(),
                title: e.title,
                cover: e.cover,
                count: e.count?.toInt(),
                isPublic: e.isPublic?.toInt(),
              ),
            )
            .toList(),
      ),
    );
  }

  Iterable<Widget> _buildRecent(
    rust.SpaceHomeSection section,
    String title,
    List<rust.SpaceArchiveItem> items,
  ) sync* {
    yield _header(section, title);
    yield SliverToBoxAdapter(
      child: Padding(
        padding: const .symmetric(horizontal: Style.safeSpace),
        child: OpusGridBuilder(
          gridDelegate: gridDelegateV,
          childCount: items.length,
          builder: (context, opusGridInfo) => items
              .take(opusGridInfo.crossAxisCount)
              .map(SpaceArchiveItem.fromRust)
              .map(VideoCardVMemberHome.new)
              .toList(),
        ),
      ),
    );
  }

  Iterable<Widget> _buildArticle(
    rust.SpaceHomeSection section,
    List<rust.SpaceArticleItem> articles,
  ) sync* {
    yield _header(section, '图文');
    yield SliverToBoxAdapter(
      child: OpusGridBuilder(
        gridDelegate: gridDelegateH,
        childCount: articles.length,
        builder: (context, opusGridInfo) => articles
            .take(opusGridInfo.crossAxisCount)
            .map(
              (e) => MemberArticleItem(
                title: e.title,
                cover: e.cover,
                publishTimeText: e.publishTimeText,
                view: e.view?.toInt(),
                reply: e.reply?.toInt(),
                uri: e.uri,
              ),
            )
            .toList(),
      ),
    );
  }

  Iterable<Widget> _buildAudio(
    rust.SpaceHomeSection section,
    List<rust.SpaceAudioItem> audios,
  ) sync* {
    yield _header(section, '音频');
    yield SliverToBoxAdapter(
      child: OpusGridBuilder(
        gridDelegate: gridDelegateH,
        childCount: audios.length,
        builder: (context, opusGridInfo) => audios
            .take(opusGridInfo.crossAxisCount)
            // 这条接口的 `ctime` 已经是秒，不像音频列表页那条是毫秒。
            .map(
              (e) => MemberAudioItem(
                id: e.id?.toInt(),
                uid: e.uid?.toInt(),
                title: e.title,
                cover: e.cover,
                ctime: e.ctime?.toInt(),
              ),
            )
            .toList(),
      ),
    );
  }

  Iterable<Widget> _buildComic(
    rust.SpaceHomeSection section,
    List<rust.SpaceArchiveItem> comics,
  ) sync* {
    yield _header(section, '漫画');
    yield SliverToBoxAdapter(
      child: OpusGridBuilder(
        gridDelegate: gridDelegateH,
        childCount: comics.length,
        builder: (context, opusGridInfo) => comics
            .take(opusGridInfo.crossAxisCount)
            .map(SpaceArchiveItem.fromRust)
            .map(MemberComicItem.new)
            .toList(),
      ),
    );
  }

  Iterable<Widget> _buildSeason(
    rust.SpaceHomeSection section,
    List<rust.SpaceArchiveItem> seasons,
  ) sync* {
    yield _header(section, '追番');
    yield SliverToBoxAdapter(
      child: Padding(
        padding: const .symmetric(horizontal: Style.safeSpace),
        child: OpusGridBuilder(
          gridDelegate: gridDelegatePgc,
          childCount: seasons.length,
          builder: (context, opusGridInfo) => seasons
              .take(opusGridInfo.crossAxisCount)
              .map(SpaceArchiveItem.fromRust)
              .map(PgcCardVMemberPgc.new)
              .toList(),
        ),
      ),
    );
  }
}
