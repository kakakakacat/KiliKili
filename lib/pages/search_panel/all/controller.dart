import 'package:kilikili/http/loading_state.dart';
import 'package:kilikili/models/search/result.dart';
import 'package:kilikili/services/rust/rust_misc.dart' show MatchContest;
import 'package:kilikili/pages/search_panel/video/controller.dart';
import 'package:kilikili/services/rust/rust_search.dart';
import 'package:kilikili/services/rust/rust_search_filter.dart';

class SearchAllController extends SearchVideoController with SearchVideoMixin {
  SearchAllController({
    required super.keyword,
    required super.searchType,
    required super.tag,
  });

  List<SearchUserCard>? searchUser;
  List<SearchPgcItem>? searchMedia;
  List<SearchActivityItem>? searchActivity;
  List<MatchContest>? searchEsports;

  @override
  bool customHandleResponse(bool isRefresh, Success<SearchVideoData> response) {
    final res = response.response;
    if (isRefresh) {
      searchType_ = .video;
      searchUser = res.searchUser;
      searchMedia = res.searchMedia;
      searchActivity = res.searchActivity;
      searchEsports = res.searchEsports;
    }
    return super.customHandleResponse(isRefresh, response);
  }

  @override
  late var searchType_ = searchType;

  void _computeActualSearchType() {
    if (order.isNotEmpty ||
        videoDuration != RustSearchFilter.tables.videoDurations.firstOrNull ||
        videoZone != RustSearchFilter.tables.videoZones.firstOrNull ||
        pubBegin != null ||
        pubEnd != null) {
      searchType_ = .video;
      return;
    }
    searchType_ = .all;
  }

  @override
  Future<void> onRefresh() {
    _computeActualSearchType();
    searchUser = null;
    searchMedia = null;
    searchActivity = null;
    searchEsports = null;
    return super.onRefresh();
  }
}
