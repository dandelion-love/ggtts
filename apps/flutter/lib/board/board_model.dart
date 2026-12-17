// The board server's columns view (`app_board`, dandelion-love/gtd-dispatch#793), read for the Board screen
// (ggtts#723). Groups and their order come from the response; nothing here names a column.

class BoardItem {
  BoardItem({
    required this.title,
    required this.url,
    this.repo,
    this.number,
    this.status,
    this.worker,
    this.leaseSecondsLeft,
    this.waitingForYou = false,
  });

  factory BoardItem.fromJson(Map<String, dynamic> j) => BoardItem(
        title: (j['title'] as String?)?.trim().isNotEmpty == true ? j['title'] as String : '(untitled)',
        url: j['url'] as String?,
        repo: j['repo'] as String?,
        number: (j['number'] as num?)?.toInt(),
        status: j['status'] as String?,
        worker: j['worker'] as String?,
        leaseSecondsLeft: (j['lease_seconds_left'] as num?)?.toInt(),
        waitingForYou: j['waiting_for_you'] == true,
      );

  final String title;
  final String? url;
  final String? repo;
  final int? number;
  final String? status;
  final String? worker;
  final int? leaseSecondsLeft;
  final bool waitingForYou;

  /// `owner/repo#12`, or '' when the response has neither.
  String get ref => [?repo, if (number != null) '#$number'].join();

  /// "1 h 5 min left", "4 min left", or null with no claim time.
  String? get timeLeft {
    final s = leaseSecondsLeft;
    if (s == null) return null;
    if (s <= 0) return 'claim ran out';
    final h = s ~/ 3600, m = (s % 3600) ~/ 60;
    if (h > 0) return '$h h ${m.toString()} min left';
    return '${m < 1 ? 1 : m} min left';
  }
}

class BoardGroup {
  BoardGroup(this.key, this.items);
  final String key;
  final List<BoardItem> items;

  /// The response's key made readable: `in_progress` -> `In progress`.
  String get label {
    final words = key.replaceAll('_', ' ').trim();
    return words.isEmpty ? key : words[0].toUpperCase() + words.substring(1);
  }
}

class BoardView {
  BoardView({required this.groups, required this.project, required this.truncated, required this.warnings});

  factory BoardView.fromJson(Map<String, dynamic> j) {
    final cols = j['columns'];
    final groups = <BoardGroup>[];
    if (cols is Map) {
      for (final e in cols.entries) {
        final items = e.value is List
            ? [for (final i in e.value as List) if (i is Map) BoardItem.fromJson(i.cast<String, dynamic>())]
            : <BoardItem>[];
        groups.add(BoardGroup('${e.key}', items));
      }
    }
    return BoardView(
      groups: groups,
      project: j['project'] as String?,
      truncated: j['truncated'] == true,
      warnings: [for (final w in (j['warnings'] as List?) ?? const []) '$w'],
    );
  }

  final List<BoardGroup> groups;
  final String? project;
  final bool truncated;
  final List<String> warnings;

  /// Every item marked as waiting for the signed-in person, once each.
  List<BoardItem> get waitingForMe {
    final seen = <String>{};
    return [
      for (final g in groups)
        for (final i in g.items)
          if (i.waitingForYou && seen.add(i.url ?? '${i.ref}${i.title}')) i
    ];
  }
}
