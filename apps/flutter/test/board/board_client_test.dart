// ggtts#725 (sign-in, token, 401) and ggtts#723 AC4 (no board argument), against recorded answers in the
// shapes the board server sends (dandelion-love/gtd-dispatch#792, #793).
import 'dart:convert';
import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/board/board_client.dart';
import 'package:ggtts_app/board/board_settings.dart';
import 'package:ggtts_app/board/token_store.dart';
import 'package:http/http.dart' as http;
import 'package:http/testing.dart';

const server = 'https://board.example.org';
const token = 'gtdp_sampletoken';

class MemoryTokens implements TokenStore {
  String? value;
  @override
  Future<String?> read() async => value;
  @override
  Future<void> write(String token) async => value = token;
  @override
  Future<void> delete() async => value = null;
}

class BrokenTokens implements TokenStore {
  bool deleted = false;
  @override
  Future<String?> read() async => throw StateError('keystore unavailable');
  @override
  Future<void> write(String token) async {}
  @override
  Future<void> delete() async => deleted = true;
}

String sampleBoard() => File('test/board/sample_board.json').readAsStringSync();

/// An MCP answer as the server sends it: an event stream with one JSON-RPC message.
http.Response toolAnswer(Map<String, dynamic> structured, {bool isError = false, String? text}) =>
    http.Response(
      'event: message\ndata: ${jsonEncode({
            'jsonrpc': '2.0',
            'id': 1,
            'result': {
              'content': [
                {'type': 'text', 'text': text ?? jsonEncode(structured)}
              ],
              if (!isError) 'structuredContent': structured,
              'isError': isError,
            }
          })}\n\n',
      200,
      headers: {'content-type': 'text/event-stream'},
    );

void main() {
  late MemoryTokens tokens;
  late List<http.Request> sent;

  setUp(() {
    tokens = MemoryTokens();
    sent = [];
  });

  BoardClient client(Future<http.Response> Function(http.Request) answer) => BoardClient(
        server: server,
        tokens: tokens,
        httpClient: MockClient((r) {
          sent.add(r);
          return answer(r);
        }),
      );

  test('AC2: sign-in opens the server page, trades the code and names the person', () async {
    Uri? opened;
    final c = client((r) async {
      if (r.url.path == '/person/token') {
        final body = jsonDecode(r.body) as Map;
        expect(body['redirect'], redirectUri);
        expect(BoardClient.challengeFor(body['code_verifier'] as String),
            opened!.queryParameters['challenge']);
        expect(body['code'], 'one-time');
        return http.Response(jsonEncode({'access_token': token, 'expires_in': 28800}), 200);
      }
      expect(r.headers['Authorization'], 'Bearer $token');
      return toolAnswer({'principal': 'person:sample-person', 'kind': 'person'});
    });
    final name = await c.signIn((url, scheme) async {
      opened = url;
      expect(scheme, 'ggtts');
      expect(url.path, '/person/signin');
      expect(url.queryParameters['redirect'], redirectUri);
      expect(url.queryParameters['challenge'], hasLength(43));
      return '$redirectUri?code=one-time&state=${url.queryParameters['state']}';
    });
    expect(name, 'sample-person');
    expect(tokens.value, token);
  });

  test('a reply with the wrong state or no code stores no token', () async {
    final c = client((r) async => fail('nothing should be sent'));
    await expectLater(c.signIn((url, s) async => '$redirectUri?code=x&state=forged'),
        throwsA(isA<BoardServerError>()));
    await expectLater(
        c.signIn((url, s) async => '$redirectUri?error=access_denied&state=${url.queryParameters['state']}'),
        throwsA(isA<BoardServerError>().having((e) => e.reason, 'reason', 'access_denied')));
    await expectLater(c.signIn((url, s) async => throw const SocketException('closed')),
        throwsA(isA<BoardServerError>()));
    expect(tokens.value, isNull);
  });

  test('AC3: sign-out deletes the token and revokes it on the server', () async {
    tokens.value = token;
    final c = client((r) async => http.Response('', 204));
    await c.signOut();
    expect(tokens.value, isNull);
    expect(sent.single.url.path, '/person/revoke');
    expect(sent.single.headers['Authorization'], 'Bearer $token');
  });

  test('sign-out still deletes the token when the server cannot be reached', () async {
    tokens.value = token;
    final c = client((r) async => throw http.ClientException('offline'));
    await c.signOut();
    expect(tokens.value, isNull);
  });

  test('AC4 (#725): a 401 deletes the token and asks to sign in again, naming no secret', () async {
    tokens.value = token;
    final c = client((r) async => http.Response('{"error":"invalid_token"}', 401));
    final err = await c.appBoard().then<Object>((_) => fail('expected a refusal'), onError: (Object e) => e);
    expect(err, isA<BoardSignedOut>());
    expect('$err', isNot(contains(token)));
    expect(tokens.value, isNull);
  });

  test('#723 AC4: the board read sends no board argument', () async {
    tokens.value = token;
    final c = client((r) async => toolAnswer(jsonDecode(sampleBoard()) as Map<String, dynamic>));
    final board = await c.appBoard();
    expect((board['columns'] as Map).keys, contains('in_progress'));
    final rpc = jsonDecode(sent.single.body) as Map;
    expect(rpc['method'], 'tools/call');
    expect(rpc['params'], {'name': 'app_board', 'arguments': {}});
  });

  test('a tool refusal shows the server reason; a plain JSON answer is read too', () async {
    tokens.value = token;
    var c = client((r) async => toolAnswer({}, isError: true, text: 'app_board: no default board is set'));
    await expectLater(c.appBoard(),
        throwsA(isA<BoardServerError>().having((e) => e.reason, 'reason', 'app_board: no default board is set')));
    c = client((r) async => http.Response(
        jsonEncode({'jsonrpc': '2.0', 'id': 1, 'result': {'content': [], 'structuredContent': {'principal': 'person:p'}}}),
        200,
        headers: {'content-type': 'application/json'}));
    expect(await c.whoami(), 'p');
  });

  test('no network is offline, not an error', () async {
    tokens.value = token;
    final c = client((r) async => throw http.ClientException('no route'));
    await expectLater(c.appBoard(), throwsA(isA<BoardOffline>()));
    expect(tokens.value, token);
  });

  test('a token answer that is not JSON shows no part of the body', () async {
    final c = client((r) async => http.Response('access_token=$token oops', 200));
    final err = await c
        .signIn((url, s) async => '$redirectUri?code=c&state=${url.queryParameters['state']}')
        .then<Object>((_) => fail('expected a refusal'), onError: (Object e) => e);
    expect(err, isA<BoardServerError>());
    expect('$err', isNot(contains(token)));
    expect(tokens.value, isNull);
  });

  test('a sign-in whose whoami is refused leaves no token behind', () async {
    final c = client((r) async => r.url.path == '/person/token'
        ? http.Response(jsonEncode({'access_token': token}), 200)
        : http.Response('', 401));
    await expectLater(c.signIn((url, s) async => '$redirectUri?code=c&state=${url.queryParameters['state']}'),
        throwsA(isA<BoardSignedOut>()));
    expect(tokens.value, isNull);
  });

  test('a token secure storage cannot read counts as signed out and is deleted', () async {
    final broken = BrokenTokens();
    final c = BoardClient(server: server, tokens: broken, httpClient: MockClient((r) async => fail('no call')));
    expect(await c.signedIn, isFalse);
    expect(broken.deleted, isTrue);
    await expectLater(c.appBoard(), throwsA(isA<BoardSignedOut>()));
  });

  group('AC1: the Board server setting', () {
    late Directory dir;
    setUp(() => dir = Directory.systemTemp.createTempSync('board_settings'));
    tearDown(() => dir.deleteSync(recursive: true));

    test('is empty by default and keeps what the person saves', () async {
      final store = BoardServerStore(dir);
      expect(await store.read(), '');
      expect(await store.write(' https://board.example.org/mcp/ '), 'https://board.example.org');
      expect(await BoardServerStore(dir).read(), 'https://board.example.org');
      expect(await store.write(''), '');
      expect(await store.read(), '');
    });

    test('refuses anything but https (http only for a local test server)', () {
      for (final bad in ['http://board.example.org', 'ftp://x', 'board', 'https://u:p@host', 'https://h?x=1']) {
        expect(() => BoardServerStore.normalise(bad), throwsFormatException, reason: bad);
      }
      expect(BoardServerStore.normalise('http://10.0.2.2:8080'), 'http://10.0.2.2:8080');
    });
  });
}
