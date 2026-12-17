// The Board server setting (ggtts#725 AC1): the board server's address, kept in its own small file next to
// the app's other support files, apart from the engine's options document (settings_store.dart). Empty by
// default; only the person sets it.
import 'dart:convert';
import 'dart:io';

import 'package:path_provider/path_provider.dart';

class BoardServerStore {
  BoardServerStore(this._dir);

  /// The store in the app's support folder.
  static Future<BoardServerStore> open() async =>
      BoardServerStore(await getApplicationSupportDirectory());

  final Directory _dir;

  File get _file => File('${_dir.path}${Platform.pathSeparator}board_server.json');

  /// The saved address, or '' when none is set.
  Future<String> read() async {
    try {
      final data = jsonDecode(await _file.readAsString());
      final url = data is Map ? data['server'] : null;
      return url is String ? url : '';
    } on Object {
      return '';
    }
  }

  /// Save an address after [normalise]; returns the saved value. An empty value clears it.
  Future<String> write(String value) async {
    final url = normalise(value);
    await _dir.create(recursive: true);
    await _file.writeAsString(jsonEncode({'server': url}));
    return url;
  }

  /// `https://host[/path]` without a trailing `/` or `/mcp`. Throws [FormatException] for anything that is
  /// not https (plain http only for a local test server).
  static String normalise(String value) {
    var url = value.trim();
    if (url.isEmpty) return '';
    while (url.endsWith('/')) {
      url = url.substring(0, url.length - 1);
    }
    if (url.endsWith('/mcp')) url = url.substring(0, url.length - 4);
    final uri = Uri.tryParse(url);
    final local = uri != null && (uri.host == 'localhost' || uri.host == '127.0.0.1' || uri.host == '10.0.2.2');
    if (uri == null || uri.host.isEmpty || uri.userInfo.isNotEmpty || uri.hasQuery ||
        !(uri.scheme == 'https' || (uri.scheme == 'http' && local))) {
      throw const FormatException('Enter the board server as https://host');
    }
    return url;
  }
}
