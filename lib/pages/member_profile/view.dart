import 'dart:async';
import 'dart:io' show File;

import 'package:kilikili/common/widgets/image/network_img_layer.dart';
import 'package:kilikili/common/widgets/loading_widget/loading_widget.dart';
import 'package:kilikili/common/widgets/scaffold/simple_scaffold.dart';
import 'package:kilikili/http/loading_state.dart';
import 'package:kilikili/services/rust/rust_user.dart';
import 'package:kilikili/pages/mine/controller.dart';
import 'package:kilikili/services/account_service.dart';
import 'package:kilikili/utils/accounts.dart';
import 'package:kilikili/utils/date_utils.dart';
import 'package:kilikili/utils/extension/file_ext.dart';
import 'package:kilikili/utils/extension/theme_ext.dart';
import 'package:kilikili/utils/page_utils.dart';
import 'package:kilikili/utils/platform_utils.dart';
import 'package:kilikili/utils/storage.dart';
import 'package:kilikili/utils/storage_pref.dart';
import 'package:kilikili/utils/utils.dart';
import 'package:easy_debounce/easy_throttle.dart';
import 'package:flutter/services.dart' show LengthLimitingTextInputFormatter;
import 'package:flutter_smart_dialog/flutter_smart_dialog.dart';
import 'package:get/get.dart';
import 'package:image_cropper/image_cropper.dart';
import 'package:image_picker/image_picker.dart';
import 'package:material_ui/material_ui.dart';
import 'package:mime/mime.dart';

class EditProfilePage extends StatefulWidget {
  const EditProfilePage({super.key});

  @override
  State<EditProfilePage> createState() => _EditProfilePageState();
}

class _EditProfilePageState extends State<EditProfilePage> {
  LoadingState<MyInfo> _loadingState = LoadingState<MyInfo>.loading();
  late final TextEditingController _textController;
  late final _imagePicker = ImagePicker();
  AccountService accountService = Get.find<AccountService>();
  late ThemeData theme;

  @override
  void initState() {
    super.initState();
    _textController = TextEditingController();
    _getInfo();
  }

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    theme = Theme.of(context);
  }

  @override
  void dispose() {
    _textController.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    return SimpleScaffold(
      appBar: AppBar(title: const Text('账号资料')),
      body: _buildBody(),
    );
  }

  Future<void> _getInfo() async {
    final res = await RustUser.myInfo();
    if (!mounted) return;
    setState(() {
      _loadingState = res;
      if (res case Success(:final response)) {
        accountService.face.value = response.face!;
        _updateCachedProfile(uname: response.name, face: response.face);
      }
    });
  }

  Widget _buildBody() {
    late final divider = Divider(
      height: 1,
      color: theme.dividerColor.withValues(alpha: 0.1),
    );

    late final divider1 = Divider(
      thickness: 16,
      color: theme.dividerColor.withValues(alpha: 0.1),
    );

    return switch (_loadingState) {
      Loading() => m3eLoading,
      Success(:final response) => ListView(
        padding: EdgeInsets.only(
          bottom: MediaQuery.viewPaddingOf(context).bottom + 25,
        ),
        children: [
          divider1,
          _item(
            title: '头像',
            widget: Padding(
              padding: const EdgeInsets.symmetric(vertical: 5),
              child: NetworkImgLayer(
                width: 55,
                height: 55,
                type: .avatar,
                src: response.face,
              ),
            ),
            onTap: () => EasyThrottle.throttle(
              'imagePicker',
              const Duration(milliseconds: 500),
              _pickImg,
            ),
          ),
          divider,
          _item(
            title: '昵称',
            text: response.name,
            onTap: () {
              if (!RustUser.canRename(response.coins)) {
                SmartDialog.showToast('硬币不足');
              } else {
                _editDialog(
                  type: ProfileField.uname,
                  title: '昵称',
                  text: response.name!,
                );
              }
            },
          ),
          divider,
          _item(
            title: '性别',
            text: _sex(response.sex!.toInt()),
            onTap: () => showDialog(
              context: context,
              builder: (context_) => _sexDialog(response.sex!.toInt()),
            ),
          ),
          divider,
          _item(
            title: '出生年月',
            text: response.birthday,
            onTap: () =>
                showDatePicker(
                  context: context,
                  initialDate: DateTime.parse(response.birthday!),
                  firstDate: DateTime(0001, 1, 1),
                  lastDate: DateTime.now(),
                ).then((res) {
                  if (res != null) {
                    _update(
                      type: ProfileField.birthday,
                      datum: DateFormatUtils.longFormat.format(res),
                    );
                  }
                }),
          ),
          divider,
          _item(
            title: '个性签名',
            text: response.sign,
            onTap: () => _editDialog(
              type: ProfileField.sign,
              title: '个性签名',
              text: response.sign ?? '',
            ),
          ),
          divider1,
          _item(
            title: '头像挂件',
            onTap: () => PageUtils.inAppWebview(
              'https://www.bilibili.com/h5/mall/pendant/home',
            ),
          ),
          divider1,
          _item(
            title: 'UID',
            needIcon: false,
            text: response.mid.toString(),
            onTap: () => Utils.copyText(response.mid.toString()),
          ),
          divider1,
          _item(
            title: '哔哩哔哩认证',
            onTap: () => PageUtils.inAppWebview(
              'https://account.bilibili.com/official/mobile/home',
            ),
          ),
          divider1,
        ],
      ),
      Error(:final errMsg) => scrollErrorWidget(
        errMsg: errMsg,
        onReload: _getInfo,
      ),
    };
  }

  Widget _sexDialog(int current) {
    return SimpleDialog(
      clipBehavior: Clip.hardEdge,
      contentPadding: const EdgeInsets.symmetric(vertical: 12),
      children: [
        _sexDialogItem(1, current, '男'),
        _sexDialogItem(0, current, '保密'),
        _sexDialogItem(2, current, '女'),
      ],
    );
  }

  Widget _sexDialogItem(
    int sex,
    int current,
    String text,
  ) {
    return ListTile(
      dense: true,
      enabled: current != sex,
      title: Padding(
        padding: const EdgeInsets.only(left: 10),
        child: Text(
          text,
          style: const TextStyle(fontSize: 14),
        ),
      ),
      trailing: current == sex ? const Icon(size: 22, Icons.check) : null,
      onTap: () {
        Get.back();
        _update(type: ProfileField.sex, datum: sex.toString());
      },
    );
  }

  void _editDialog({
    required ProfileField type,
    required String title,
    required String text,
  }) {
    _textController.text = text;
    final lines = type == ProfileField.uname ? 1 : 4;
    showDialog(
      context: context,
      builder: (BuildContext context) {
        final theme = Theme.of(context);
        return AlertDialog(
          title: Text('修改$title'),
          content: TextField(
            controller: _textController,
            minLines: lines,
            maxLines: lines,
            autofocus: true,
            style: const TextStyle(fontSize: 14),
            textInputAction: type == ProfileField.sign
                ? TextInputAction.newline
                : null,
            inputFormatters: [
              LengthLimitingTextInputFormatter(RustUser.maxChars(type)),
            ],
            decoration: InputDecoration(
              hintText: text,
              hintStyle: TextStyle(
                fontSize: 14,
                color: theme.colorScheme.outline,
              ),
            ),
          ),
          actions: [
            TextButton(
              onPressed: Get.back,
              child: Text(
                '取消',
                style: TextStyle(color: theme.colorScheme.outline),
              ),
            ),
            TextButton(
              onPressed: () {
                if (_textController.text == text) {
                  SmartDialog.showToast('与原$title相同');
                } else {
                  _update(type: type);
                }
              },
              child: const Text('确定'),
            ),
          ],
        );
      },
    ).whenComplete(_textController.clear);
  }

  /// [datum] 是性别、生日这两项的新值；昵称、签名取输入框。
  Future<void> _update({
    required ProfileField type,
    String? datum,
  }) async {
    final accessKey = Accounts.main.accessKey;
    if (accessKey == null || accessKey.isEmpty) {
      SmartDialog.showToast('请退出账号后重新登录');
      return;
    }
    final value = switch (type) {
      ProfileField.uname || ProfileField.sign => _textController.text,
      ProfileField.sex || ProfileField.birthday => datum!,
    };
    final res = await RustUser.updateProfile(
      accessKey: accessKey,
      field: type,
      value: value,
    );
    if (res case Error(:final errMsg)) {
      SmartDialog.showToast(errMsg ?? '修改失败');
      return;
    }
    if (_loadingState case Success(:final response)) {
      _loadingState = Success(RustUser.afterUpdate(response, type, value));
    }
    if (type == ProfileField.uname) {
      _updateCachedProfile(uname: value);
    }
    SmartDialog.showToast('修改成功');
    if (mounted) {
      setState(() {});
    }
    if (type == ProfileField.uname || type == ProfileField.sign) {
      Get.back();
    }
  }

  String _sex(int sex) {
    return switch (sex) {
      0 => '保密',
      1 => '男',
      2 => '女',
      _ => '未知',
    };
  }

  Widget _item({
    required String title,
    Widget? widget,
    String? text,
    GestureTapCallback? onTap,
    bool needIcon = true,
  }) {
    return ListTile(
      onTap: onTap,
      dense: title != '头像',
      leading: Text(
        title,
        style: const TextStyle(
          fontSize: 14,
          fontWeight: FontWeight.normal,
        ),
      ),
      title: Row(
        mainAxisAlignment: MainAxisAlignment.end,
        children: [
          if (text != null)
            Flexible(
              child: Text(
                text,
                maxLines: 1,
                overflow: TextOverflow.ellipsis,
                style: TextStyle(
                  fontSize: 14,
                  fontWeight: FontWeight.normal,
                  color: theme.colorScheme.outline,
                ),
              ),
            )
          else
            ?widget,
          if (needIcon)
            Icon(
              Icons.keyboard_arrow_right,
              color: theme.colorScheme.outline,
            )
          else
            const SizedBox(width: 24),
        ],
      ),
    );
  }

  Future<void> _pickImg() async {
    try {
      final pickedFile = await _imagePicker.pickImage(
        source: ImageSource.gallery,
        imageQuality: 100,
        requestFullMetadata: false,
      );
      if (pickedFile != null && mounted) {
        String? imagePath = pickedFile.path;
        String? mimeType = (pickedFile.mimeType ?? lookupMimeType(imagePath))
            ?.split('/')
            .elementAtOrNull(1);
        if (mimeType == 'gif') {
          SmartDialog.showToast('不能选GIF');
          return;
        }
        if (PlatformUtils.isMobile) {
          final croppedFile = await ImageCropper.platform.cropImage(
            sourcePath: imagePath,
            uiSettings: [
              AndroidUiSettings(
                toolbarTitle: '裁剪',
                toolbarColor: theme.colorScheme.secondaryContainer,
                toolbarWidgetColor: theme.colorScheme.onSecondaryContainer,
                statusBarLight: theme.isLight,
                aspectRatioPresets: const [CropAspectRatioPresetCustom()],
                lockAspectRatio: true,
                hideBottomControls: true,
                cropStyle: CropStyle.circle,
                initAspectRatio: const CropAspectRatioPresetCustom(),
              ),
              IOSUiSettings(
                title: '裁剪',
                aspectRatioPresets: const [CropAspectRatioPresetCustom()],
                cropStyle: CropStyle.circle,
                aspectRatioLockEnabled: true,
                resetAspectRatioEnabled: false,
                aspectRatioPickerButtonHidden: true,
              ),
            ],
          );
          File(imagePath).tryDel();
          imagePath = croppedFile?.path;
        }
        if (imagePath != null) {
          final res = await RustUser.uploadFace(imagePath);
          if (res case Error(:final errMsg)) {
            SmartDialog.showToast(errMsg ?? '上传失败');
          } else {
            SmartDialog.showToast('修改成功');
            Timer(const Duration(milliseconds: 500), () {
              if (mounted) {
                _getInfo();
              }
            });
          }
          if (PlatformUtils.isMobile) {
            File(imagePath).tryDel();
          }
        }
      }
    } catch (e) {
      SmartDialog.showToast(e.toString());
    }
  }

  /// 改名/换头像之后同步本地缓存与「我的」页。
  ///
  /// Rust 的 `UserInfo` 不可变，所以是「读出来 → 换两个字段 → 写回去」，
  /// 换字段由 `RustUser.withProfile` 做——让这里自己 `UserInfo(...)` 重建
  /// 要填齐全部字段，加字段时一定漏，而漏掉的会悄悄从缓存里消失。
  void _updateCachedProfile({String? uname, String? face}) {
    final cached = Pref.userInfoCache;
    if (cached != null) {
      final updated = RustUser.withProfile(cached, uname: uname, face: face);
      final json = RustUser.cacheUserInfo(updated);
      if (json != null) {
        GStorage.userInfo.put('userInfoCache', json);
      }
    }
    try {
      final ctr = Get.find<MineController>();
      ctr.userInfo
        ..value = RustUser.withProfile(ctr.userInfo.value, uname: uname, face: face)
        ..refresh();
    } catch (_) {}
  }

}

class CropAspectRatioPresetCustom implements CropAspectRatioPresetData {
  const CropAspectRatioPresetCustom();

  @override
  (int, int) get data => const (1, 1);

  @override
  String get name => '1x1 (customized)';
}
