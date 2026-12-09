// ggtts#723: the Board screen against a recorded columns view of a sample board.
import 'dart:convert';
import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/board/board_client.dart';
import 'package:ggtts_app/board/board_page.dart';
import 'package:ggtts_app/board/board_settings.dart';
import 'package:material_ui/material_ui.dart';

import 'board_client_test.dart' show MemoryTokens;

/// A client that answers from a queue of results: a board map, or an exception to throw.
class FakeClient extends BoardClient {
  FakeClient(this.answers, MemoryTokens tokens) : super(server: 'https://board.example.org', tokens: tokens);
  final List<Object> answers;
  int boardReads = 0;

  @override
  Future<String> whoami() async => 'sample-person';

  @override
  Future<Map<String, dynamic>> appBoard() async {
    boardReads++;
    final next = answers.length > 1 ? answers.removeAt(0) : answers.first;
    if (next is Exception) {
      if (next is BoardSignedOut) await tokens.delete();
      throw next;
    }
    return next as Map<String, dynamic>;
  }
}

/// The Board server setting in memory: real file reads never finish inside a widget test's fake clock.
class MemoryServers extends BoardServerStore {
  MemoryServers(this.value) : super(Directory.systemTemp);
  String value;
  @override
  Future<String> read() async => value;
  @override
  Future<String> write(String v) async => value = BoardServerStore.normalise(v);
}

Map<String, dynamic> sample() =>
    jsonDecode(File('test/board/sample_board.json').readAsStringSync()) as Map<String, dynamic>;

void main() {
  late MemoryServers servers;
  late MemoryTokens tokens;
  late List<Uri> opened;

  setUp(() {
    servers = MemoryServers('https://board.example.org');
    tokens = MemoryTokens()..value = 'gtdp_sample';
    opened = [];
  });

  /// Let the screen's futures run: a few frames, never pumpAndSettle (a spinner never settles).
  Future<void> frames(WidgetTester tester) async {
    for (var i = 0; i < 6; i++) {
      await tester.pump(const Duration(milliseconds: 50));
    }
  }

  Future<FakeClient> pump(WidgetTester tester, List<Object> answers) async {
    final client = FakeClient(answers, tokens);
    // A tall screen, so the list builds every group (a ListView builds only what is on screen).
    tester.view.physicalSize = const Size(1080, 4000);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(MaterialApp(
      home: BoardPage(
        deps: BoardDeps(
          servers: Future.value(servers),
          tokens: tokens,
          client: (_, _) => client,
          openUrl: (url) async => opened.add(url),
          now: () => DateTime(2026, 12, 8, 9, 30),
        ),
      ),
    ));
    await frames(tester);
    return client;
  }

  testWidgets('AC1: every group the response returns, with titles, workers and time left', (tester) async {
    await pump(tester, [sample()]);
    for (final label in ['Waiting (1)', 'Ready (1)', 'In progress (1)', 'Needs you (0)', 'Done (0)', 'Other (1)']) {
      expect(find.text(label), findsOneWidget, reason: label);
    }
    expect(find.text('Speed up the first load'), findsOneWidget);
    expect(find.text('sample-org/app#9 · agent:laptop-2 · 1 h 5 min left'), findsOneWidget);
    expect(find.text('Signed in as sample-person'), findsOneWidget);
    expect(find.text('Last loaded 09:30'), findsOneWidget);
  });

  testWidgets('a group the app has never seen is still shown, labelled from the response', (tester) async {
    final board = sample();
    (board['columns'] as Map)['blocked_upstream'] = [
      {'title': 'Wait for the vendor', 'url': 'https://github.com/sample-org/app/issues/20'}
    ];
    await pump(tester, [board]);
    expect(find.text('Blocked upstream (1)'), findsOneWidget);
  });

  testWidgets('AC2: Waiting for me lists marked items and opens one in the browser', (tester) async {
    await pump(tester, [sample()]);
    expect(find.text('Waiting for me (1)'), findsOneWidget);
    await tester.tap(find.byKey(const Key('waiting-sample-org/app#12')));
    expect(opened, [Uri.parse('https://github.com/sample-org/app/issues/12')]);
  });

  testWidgets('AC2: an empty list says nothing is waiting', (tester) async {
    final board = sample();
    (board['columns'] as Map)['waiting'] = [];
    await pump(tester, [board]);
    expect(find.text('Nothing is waiting for you'), findsOneWidget);
  });

  testWidgets('AC3: offline keeps the last view, marked with its time', (tester) async {
    final client = await pump(tester, [sample(), BoardOffline()]);
    await tester.tap(find.byTooltip('Refresh'));
    await frames(tester);
    expect(client.boardReads, 2);
    expect(find.text('Offline. Showing the board as of 09:30.'), findsOneWidget);
    expect(find.text('Speed up the first load'), findsOneWidget);
  });

  testWidgets('AC3: a server error shows its reason', (tester) async {
    await pump(tester, [BoardServerError('app_board: no default board is set')]);
    expect(find.text('app_board: no default board is set'), findsOneWidget);
  });

  testWidgets('AC3: a 401 hands over to the sign-in prompt', (tester) async {
    await pump(tester, [BoardSignedOut('Your sign-in ran out or was revoked. Sign in again.')]);
    expect(find.text('Sign in with GitHub'), findsOneWidget);
    expect(find.text('Your sign-in ran out or was revoked. Sign in again.'), findsOneWidget);
    expect(tokens.value, isNull);
  });

  testWidgets('with no server set, the screen asks for one', (tester) async {
    servers.value = '';
    await pump(tester, [sample()]);
    expect(find.byKey(const Key('board-server-field')), findsOneWidget);
  });

  testWidgets('sign-out clears the board and the token', (tester) async {
    await pump(tester, [sample()]);
    await tester.tap(find.byType(PopupMenuButton<String>));
    await frames(tester);
    await tester.tap(find.text('Sign out'));
    await frames(tester);
    expect(find.text('Sign in with GitHub'), findsOneWidget);
    expect(find.text('Speed up the first load'), findsNothing);
    expect(tokens.value, isNull);
  });

  testWidgets('a new board server forgets the old token', (tester) async {
    await pump(tester, [sample()]);
    await tester.tap(find.byType(PopupMenuButton<String>));
    await frames(tester);
    await tester.tap(find.text('Change board server'));
    await frames(tester);
    await tester.enterText(find.byKey(const Key('board-server-field')), 'https://other.example.org');
    await tester.tap(find.text('Save'));
    await frames(tester);
    expect(servers.value, 'https://other.example.org');
    expect(tokens.value, isNull);
    expect(find.text('Sign in with GitHub'), findsOneWidget);
  });

  testWidgets('an item link that is not http(s) is never opened', (tester) async {
    final board = sample();
    ((board['columns'] as Map)['waiting'] as List).first['url'] = 'intent://evil';
    await pump(tester, [board]);
    await tester.tap(find.byKey(const Key('waiting-sample-org/app#12')));
    expect(opened, isEmpty);
  });
}
