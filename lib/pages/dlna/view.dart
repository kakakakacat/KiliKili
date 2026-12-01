import 'dart:async';
import 'dart:io' show Platform;

import 'package:kilikili/common/widgets/loading_widget/http_error.dart';
import 'package:kilikili/common/widgets/loading_widget/loading_widget.dart';
import 'package:kilikili/common/widgets/scaffold/simple_scaffold.dart';
import 'package:kilikili/common/widgets/view_sliver_safe_area.dart';
import 'package:kilikili/rust/api/cast.dart' as rust_api;
import 'package:kilikili/utils/device_utils.dart';
import 'package:kilikili/utils/permission_handler.dart';
import 'package:flutter_smart_dialog/flutter_smart_dialog.dart';
import 'package:get/get.dart';
import 'package:material_ui/material_ui.dart';

/// 投屏页。发现与控制都在 Rust（`cast-dlna`，#390），这里只管权限与界面。
class DLNAPage extends StatefulWidget {
  const DLNAPage({super.key});

  @override
  State<DLNAPage> createState() => _DLNAPageState();
}

class _DLNAPageState extends State<DLNAPage> {
  /// 轮询发现快照的间隔。只影响设备出现在列表里的延迟；发 M-SEARCH 的
  /// 节奏与 20 秒后停止都由 Rust 决定。
  static const _pollInterval = Duration(milliseconds: 300);

  late final _url = Get.parameters['url']!;
  late final _title = Get.parameters['title'];

  List<rust_api.DlnaDevice> _devices = const [];
  int? _sessionId;
  Timer? _poller;
  bool _isSearching = false;
  PermissionStatus? _permissionStatus;
  String? _searchError;

  /// 当前在投的设备。换设备时把它的控制地址交给 Rust，由那边顺手暂停。
  String? _currentControlUrl;
  String? _currentKey;

  @override
  void initState() {
    super.initState();
    _onSearch(isInit: true);
  }

  Future<void> _onSearch({bool isInit = false}) async {
    if (_isSearching) return;
    _stopSession();
    setState(() {
      _isSearching = true;
      _permissionStatus = null;
      _searchError = null;
      if (!isInit) _devices = const [];
    });
    // PiliPlus targets API 37; older systems do not require this permission.
    if (Platform.isAndroid && DeviceUtils.sdkInt >= 37) {
      final status = await Permission.accessLocalNetwork.request();
      if (!mounted) return;
      _permissionStatus = status;
      if (!status.isGranted) {
        setState(() => _isSearching = false);
        return;
      }
    }
    final res = await rust_api.dlnaDiscoveryStart();
    final id = res.data;
    if (!mounted) {
      if (id != null) rust_api.dlnaDiscoveryStop(sessionId: id);
      return;
    }
    if (id == null) {
      setState(() {
        _isSearching = false;
        _searchError = '搜索设备失败，请检查网络后重试';
      });
      return;
    }
    _sessionId = id;
    _poller = Timer.periodic(_pollInterval, (_) => _poll());
  }

  void _poll() {
    final id = _sessionId;
    if (id == null || !mounted) return;
    final snapshot = rust_api.dlnaDiscoveryPoll(sessionId: id).data;
    setState(() {
      if (snapshot != null) _devices = snapshot.devices;
      if (snapshot == null || !snapshot.searching) {
        _isSearching = false;
        _poller?.cancel();
        _poller = null;
      }
    });
  }

  void _stopSession() {
    _poller?.cancel();
    _poller = null;
    if (_sessionId case final id?) {
      rust_api.dlnaDiscoveryStop(sessionId: id);
      _sessionId = null;
    }
  }

  Future<void> _cast(rust_api.DlnaDevice device) async {
    final controlUrl = device.avTransportUrl;
    if (controlUrl == null) {
      SmartDialog.showToast('该设备不支持投屏');
      return;
    }
    final previous = _currentControlUrl;
    setState(() {
      _currentControlUrl = controlUrl;
      _currentKey = device.key;
    });
    final res = await rust_api.dlnaCast(
      controlUrl: controlUrl,
      previousControlUrl: previous,
      mediaUrl: _url,
      title: _title ?? '',
    );
    if (res.errorKind == null || !mounted) return;
    // 基线这里的异常没人接，投送失败时界面仍把这台标成「在投」。
    if (_currentKey == device.key) {
      setState(() {
        _currentControlUrl = null;
        _currentKey = null;
      });
    }
    SmartDialog.showToast('投屏失败：${res.errorDetail ?? res.errorKind}');
  }

  @override
  void dispose() {
    _stopSession();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final colorScheme = ColorScheme.of(context);
    return SimpleScaffold(
      appBar: AppBar(
        title: const Text('投屏'),
        actions: [
          IconButton(
            tooltip: '搜索',
            onPressed: _onSearch,
            icon: const Icon(Icons.refresh),
          ),
          const SizedBox(width: 6),
        ],
      ),
      body: CustomScrollView(
        slivers: [
          if (_isSearching) linearLoading,
          ViewSliverSafeArea(sliver: _buildBody(colorScheme)),
        ],
      ),
    );
  }

  Widget _buildBody(ColorScheme colorScheme) {
    if (!_isSearching && _devices.isEmpty) {
      if (_permissionStatus case final status? when !status.isGranted) {
        final permanentlyDenied = status.isPermanentlyDenied;
        return HttpError(
          errMsg: permanentlyDenied
              ? '局域网权限未授权，请在系统设置中允许附近的设备，返回后点击搜索'
              : '需要局域网权限才能搜索投屏设备',
          btnText: permanentlyDenied ? '前往设置' : '授予权限',
          onReload: permanentlyDenied ? openAppSettings : _onSearch,
        );
      }
      return HttpError(
        errMsg: _searchError ?? '没有设备',
        onReload: _onSearch,
      );
    }
    if (_devices.isNotEmpty) {
      return SliverList.builder(
        itemCount: _devices.length,
        itemBuilder: (context, index) {
          final device = _devices[index];
          final isCurr = device.key == _currentKey;
          return ListTile(
            title: Text(
              device.friendlyName,
              style: isCurr ? TextStyle(color: colorScheme.primary) : null,
            ),
            subtitle: Text(device.key),
            onTap: () {
              if (isCurr) return;
              _cast(device);
            },
          );
        },
      );
    }
    return const SliverToBoxAdapter();
  }
}
