import 'dart:async';

import 'package:kilikili/common/widgets/animated_height.dart';
import 'package:kilikili/common/widgets/draggable_sheet/dyn.dart';
import 'package:kilikili/common/widgets/flutter/text_field/text_field.dart';
import 'package:kilikili/common/widgets/image/network_img_layer.dart';
import 'package:kilikili/common/widgets/scroll_physics.dart'
    show platformClampingPhysics;
import 'package:kilikili/http/loading_state.dart';
import 'package:kilikili/services/rust/rust_dyn_publish.dart';
import 'package:kilikili/services/rust/rust_reply_write.dart';
import 'package:kilikili/models/dynamics/result.dart';
import 'package:kilikili/models_new/dynamic/dyn_mention/item.dart';
import 'package:kilikili/pages/common/publish/common_rich_text_pub_page.dart';
import 'package:kilikili/pages/dynamics_mention/controller.dart';
import 'package:kilikili/pages/emote/controller.dart';
import 'package:kilikili/pages/emote/view.dart';
import 'package:kilikili/utils/request_utils.dart';
import 'package:flutter_smart_dialog/flutter_smart_dialog.dart';
import 'package:get/get.dart';
import 'package:material_ui/material_ui.dart' hide TextField;

class RepostPanel extends CommonRichTextPubPage {
  const RepostPanel({
    super.key,
    this.item,
    this.dynIdStr,
    this.onSuccess,
    // video
    this.rid,
    this.dynType,
    this.pic,
    this.title,
    this.uname,
    // reply
    this.replyInfo,
    // mention
    this.mentionItem,
    super.autofocus = false,
  });

  // video
  final int? rid;
  final int? dynType;
  final String? pic;
  final String? title;
  final String? uname;

  // reply
  final ({int oid, int replyType})? replyInfo;

  // mention
  final MentionItem? mentionItem;

  final DynamicItemModel? item;
  final String? dynIdStr;
  final VoidCallback? onSuccess;

  @override
  State<RepostPanel> createState() => _RepostPanelState();
}

class _RepostPanelState extends CommonRichTextPubPageState<RepostPanel>
    with SingleTickerProviderStateMixin {
  bool _expanded = false;

  late final String? _pic;
  late final String _text;
  late final String? _uname;

  late final RxBool _reply = false.obs;

  static const _durtion = Duration(milliseconds: 300);

  @override
  void initState() {
    super.initState();
    // 预览取图 / 取字的回退链、转发的转发接原文、「同时评论」的目标，Slint 用
    // 的是 Rust 版（`bili_domain::dyn_compose::repost_preview` 等，#497，吃
    // `DynCard`）。这里吃的还是 Dart 的 `DynamicItemModel`，随它删除（#150 的
    // 卡片切片）时改接 Rust，删掉这段。
    late final modules = widget.item?.modules;
    late final moduleDynamic = modules?.moduleDynamic;
    late final major = moduleDynamic?.major;

    _pic =
        widget.pic ??
        major?.archive?.cover ??
        major?.pgc?.cover ??
        major?.opus?.pics?.firstOrNull?.url;

    _text =
        widget.title ??
        major?.opus?.summary?.text ??
        major?.archive?.title ??
        major?.pgc?.title ??
        moduleDynamic?.desc?.text ??
        '';

    _uname = widget.uname ?? modules?.moduleAuthor?.name;
  }

  @override
  void dispose() {
    Get
      ..delete<EmotePanelController>()
      ..delete<DynMentionController>();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    Widget page([ScrollController? scrollController]) => Column(
      crossAxisAlignment: .start,
      mainAxisSize: _expanded ? .max : .min,
      children: [
        if (!_expanded) const SizedBox(height: 10),
        _buildAppBar(),
        if (_expanded) ...[
          Expanded(
            child: ListView(
              padding: EdgeInsets.zero,
              controller: scrollController,
              physics: platformClampingPhysics,
              children: _buildEditPanel(),
            ),
          ),
          _buildToolbar,
          buildPanelContainer(Colors.transparent),
        ] else ...[
          ..._buildEditPanel(),
          ..._buildDismiss(),
        ],
      ],
    );

    return AnimatedHeight(
      vsync: this,
      expand: _expanded,
      curve: Curves.ease,
      duration: _durtion,
      child: _expanded
          ? DynDraggableScrollableSheet(
              snap: true,
              expand: false,
              minChildSize: 0,
              maxChildSize: 1,
              initialChildSize: 1,
              snapSizes: const [1],
              builder: (context, scrollController) => page(scrollController),
            )
          : page(),
    );
  }

  List<Widget> _buildEditPanel() => [
    Padding(
      padding: const .symmetric(horizontal: 16),
      child: _expanded
          ? _buildEditWidget()
          : DecoratedBox(
              decoration: BoxDecoration(
                border: Border(
                  left: BorderSide(
                    width: 2,
                    color: theme.colorScheme.primary,
                  ),
                ),
              ),
              child: _buildEditPlaceHolder(),
            ),
    ),
    const SizedBox(height: 10),
    _buildRefWidget(),
  ];

  Widget _buildRefWidget() => Card(
    margin: const EdgeInsets.symmetric(horizontal: 16),
    shape: const RoundedRectangleBorder(
      borderRadius: BorderRadius.all(Radius.circular(12)),
    ),
    child: Padding(
      padding: const EdgeInsets.all(10),
      child: Row(
        children: [
          if (_pic != null) ...[
            NetworkImgLayer(
              width: 40,
              height: 40,
              src: _pic,
              borderRadius: const BorderRadius.all(
                Radius.circular(6),
              ),
            ),
            const SizedBox(width: 10),
          ],
          Expanded(
            child: Column(
              mainAxisSize: MainAxisSize.min,
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                if (_uname?.isNotEmpty == true)
                  Text(
                    '@$_uname',
                    style: TextStyle(
                      color: theme.colorScheme.primary,
                      fontSize: 13,
                    ),
                  ),
                Text(
                  _text,
                  maxLines: 2,
                  overflow: TextOverflow.ellipsis,
                ),
              ],
            ),
          ),
        ],
      ),
    ),
  );

  Widget _buildEditPlaceHolder() => GestureDetector(
    behavior: HitTestBehavior.opaque,
    onTap: () {
      setState(() => _expanded = true);
      Timer(_durtion, () {
        if (mounted) {
          focusNode.requestFocus();
        }
      });
    },
    child: SizedBox(
      width: double.infinity,
      child: Text(
        '说点什么吧',
        style: TextStyle(
          height: 1.75,
          fontSize: 15,
          color: theme.colorScheme.outline,
        ),
      ),
    ),
  );

  Widget _buildEditWidget() => RichTextField(
    key: key,
    controller: editController,
    minLines: 4,
    maxLines: null,
    autofocus: false,
    focusNode: focusNode,
    onSubmitted: onSubmitted,
    decoration: InputDecoration(
      hintText: '说点什么吧',
      hintStyle: TextStyle(color: theme.colorScheme.outline),
      border: const OutlineInputBorder(
        borderSide: BorderSide.none,
        gapPadding: 0,
      ),
      contentPadding: EdgeInsets.zero,
    ),
    // inputFormatters: [LengthLimitingTextInputFormatter(1000)],
  );

  Widget _buildAppBar() => !_expanded
      ? Row(
          children: [
            const SizedBox(width: 16),
            Text(
              widget.rid != null ? '分享至动态' : '转发动态',
              style: const TextStyle(fontWeight: FontWeight.bold),
            ),
            const Spacer(),
            TextButton(
              onPressed: onPublishThrottle,
              style: TextButton.styleFrom(
                padding: const EdgeInsets.symmetric(
                  horizontal: 20,
                  vertical: 10,
                ),
                visualDensity: VisualDensity.compact,
              ),
              child: Text(widget.rid != null ? '立即发布' : '立即转发'),
            ),
            const SizedBox(width: 16),
          ],
        )
      : Container(
          height: 66,
          padding: const EdgeInsets.all(16),
          child: Stack(
            clipBehavior: Clip.none,
            children: [
              Align(
                alignment: Alignment.centerLeft,
                child: SizedBox(
                  width: 34,
                  height: 34,
                  child: IconButton(
                    tooltip: '返回',
                    style: ButtonStyle(
                      padding: const WidgetStatePropertyAll(EdgeInsets.zero),
                      backgroundColor: WidgetStatePropertyAll(
                        theme.colorScheme.secondaryContainer,
                      ),
                    ),
                    onPressed: Get.back,
                    icon: Icon(
                      Icons.arrow_back_outlined,
                      size: 18,
                      color: theme.colorScheme.onSecondaryContainer,
                    ),
                  ),
                ),
              ),
              Center(
                child: Text(
                  widget.rid != null ? '分享至动态' : '转发动态',
                  style: const TextStyle(
                    fontSize: 15,
                    fontWeight: FontWeight.bold,
                  ),
                ),
              ),
              Align(
                alignment: Alignment.centerRight,
                child: FilledButton.tonal(
                  onPressed: onPublishThrottle,
                  style: FilledButton.styleFrom(
                    tapTargetSize: MaterialTapTargetSize.shrinkWrap,
                    padding: const EdgeInsets.symmetric(
                      horizontal: 20,
                      vertical: 10,
                    ),
                    visualDensity: VisualDensity.compact,
                  ),
                  child: Text(widget.rid != null ? '发布' : '转发'),
                ),
              ),
            ],
          ),
        );

  Widget get _buildToolbar => Padding(
    padding: const EdgeInsets.symmetric(horizontal: 16, vertical: 8),
    child: Row(
      children: [
        emojiBtn,
        const SizedBox(width: 16),
        atBtn,
        const Spacer(),
        if (widget.replyInfo != null) replyBtn,
      ],
    ),
  );

  Widget get replyBtn {
    return Obx(() {
      final reply = _reply.value;
      final color = reply
          ? theme.colorScheme.primary
          : theme.colorScheme.outline;
      return GestureDetector(
        onTap: _reply.toggle,
        behavior: .translucent,
        child: SizedBox(
          height: 36,
          child: Row(
            spacing: 4,
            mainAxisSize: .min,
            children: [
              reply
                  ? Icon(Icons.check_box_outlined, color: color, size: 20)
                  : Icon(
                      Icons.check_box_outline_blank_outlined,
                      color: color,
                      size: 20,
                    ),
              Text(
                '同时评论',
                style: TextStyle(color: color, height: 1),
                strutStyle: const StrutStyle(leading: 0, height: 1),
              ),
            ],
          ),
        ),
      );
    });
  }

  List<Widget> _buildDismiss() => [
    const SizedBox(height: 10),
    Divider(
      height: 1,
      color: theme.colorScheme.outline.withValues(alpha: 0.1),
    ),
    ListTile(
      dense: true,
      onTap: Get.back,
      title: Center(
        child: Text(
          '取消',
          style: TextStyle(color: theme.colorScheme.outline),
        ),
      ),
    ),
    SizedBox(height: 10 + MediaQuery.viewPaddingOf(context).bottom),
  ];

  @override
  Widget? get customPanel => EmotePanel(onChoose: onChooseEmote);

  /// 转发一条转发时，被转那条的作者与正文节点；`//@作者:原文` 由 Rust 拼
  /// （`bili_domain::dyn_publish::repost_nodes`）。缺作者或正文时不接。
  DynRepostSource? _repostSource(DynamicItemModel item) {
    final author = item.modules.moduleAuthor;
    final nodes = item.modules.moduleDynamic?.desc?.richTextNodes;
    final name = author?.name;
    final mid = author?.mid;
    if (name == null || mid == null || nodes == null) return null;
    return DynRepostSource(
      authorName: name,
      authorMid: mid,
      nodes: [
        for (final e in nodes)
          DynRepostNode(
            nodeType: e.type ?? '',
            origText: e.origText ?? '',
            rid: e.rid,
          ),
      ],
    );
  }

  Future<void> _replyIfNeeded() async {
    final replyInfo = widget.replyInfo;
    if (replyInfo == null || !_reply.value || editController.items.isEmpty) {
      return;
    }
    final Map<String, int> atNameToMid = {};
    for (final e in editController.items) {
      if (e.type == .at) {
        atNameToMid[e.rawText] ??= int.parse(e.id!);
      }
    }
    final message = editController.rawText;
    final res = await RustReplyWrite.add(
      type: replyInfo.replyType,
      oid: replyInfo.oid,
      message: message,
      atNameToMid: atNameToMid,
    );
    if (res is! Success) {
      SmartDialog.showToast('评论失败: $res');
    }
  }

  @override
  Future<void> onCustomPublish({List? pictures}) async {
    SmartDialog.showLoading();
    _replyIfNeeded();
    final item = widget.item;
    final res = await RustDynPublish.create(
      draft: DynPublishDraft(
        text: editController.text,
        items: dynEditItems,
        repostSource: item?.orig != null ? _repostSource(item!) : null,
        privatePub: false,
      ),
      repost: DynRepostTarget(
        dynIdStr: item?.idStr ?? widget.dynIdStr,
        rid: widget.rid,
        dynType: widget.dynType,
      ),
    );
    SmartDialog.dismiss();
    if (res case Success(:final response)) {
      hasPub = true;
      Get.back();
      SmartDialog.showToast('转发成功');
      widget.onSuccess?.call();
      final id = response.dynId;
      RequestUtils.insertCreatedDyn(id);
      RequestUtils.checkCreatedDyn(
        id: id,
        dynText: editController.rawText,
      );
    } else {
      res.toast();
    }
  }

  @override
  void onSave() {}

  @override
  MentionItem? get topMentionItem => widget.mentionItem;
}
