// Sign in to the board server and read the board (ggtts#725, ggtts#723).
//
// Sign-in follows the server's person sign-in contract (dandelion-love/gtd-dispatch#792): the app opens
// `GET /person/signin?challenge=<S256>&redirect=<app uri>&state=<state>` in the system browser, the person
// signs in with GitHub there, and the server sends the browser back to [redirectUri] with a one-time code.
// `POST /person/token {code, code_verifier, redirect}` turns it into a short-lived token, kept only in the
// [TokenStore]. Tools are called over MCP (`POST /mcp`, JSON-RPC `tools/call`). Any 401 deletes the token.
import 'dart:async';
import 'dart:convert';
import 'dart:io';
import 'dart:math';

import 'package:crypto/crypto.dart';
import 'package:http/http.dart' as http;

import 'token_store.dart';

/// The app's sign-in return address. The server must list it in `PERSON_SIGNIN_APP_REDIRECTS`.
const redirectUri = 'ggtts://board-signin';
const redirectScheme = 'ggtts';

/// Opens [url] in the system browser and returns the URL the browser came back to.
typedef Authenticate = Future<String> Function(Uri url, String callbackScheme);

/// The token is gone (refused by the server, or signed out): show the sign-in prompt.
class BoardSignedOut implements Exception {
  BoardSignedOut(this.reason);
  final String reason;
  @override
  String toString() => reason;
}

/// No network, or the server could not be reached.
class BoardOffline implements Exception {
  @override
  String toString() => 'You are offline, or the board server cannot be reached.';
}

/// The server refused or failed; [reason] is its own words, never a token or a stack trace.
class BoardServerError implements Exception {
  BoardServerError(this.reason);
  final String reason;
  @override
  String toString() => reason;
}

class BoardClient {
  BoardClient({required this.server, required this.tokens, http.Client? httpClient, Random? random})
      : _http = httpClient ?? http.Client(),
        _random = random ?? Random.secure();

  /// `https://host`, as [BoardServerStore] saves it.
  final String server;
  final TokenStore tokens;
  final http.Client _http;
  final Random _random;
  static const _timeout = Duration(seconds: 20);

  Future<bool> get signedIn async => (await _token())?.isNotEmpty == true;

  /// The stored token, or null when secure storage cannot read it (a Keystore failure, or data restored
  /// from a backup on another device): then it is deleted and the person signs in again.
  Future<String?> _token() async {
    try {
      return await tokens.read();
    } on Object {
      try {
        await tokens.delete();
      } on Object {
        // nothing more to do
      }
      return null;
    }
  }

  String _randomText(int bytes) =>
      base64Url.encode(List<int>.generate(bytes, (_) => _random.nextInt(256))).replaceAll('=', '');

  /// The PKCE challenge for [verifier]: base64url(SHA-256), unpadded (43 characters).
  static String challengeFor(String verifier) =>
      base64Url.encode(sha256.convert(ascii.encode(verifier)).bytes).replaceAll('=', '');

  /// Sign in through the system browser; returns the signed-in name from `whoami`.
  Future<String> signIn(Authenticate authenticate) async {
    final verifier = _randomText(48); // 64 characters
    final state = _randomText(16);
    final url = Uri.parse('$server/person/signin').replace(queryParameters: {
      'challenge': challengeFor(verifier),
      'redirect': redirectUri,
      'state': state,
    });
    final String back;
    try {
      back = await authenticate(url, redirectScheme);
    } on Exception {
      throw BoardServerError('Sign-in was cancelled.');
    }
    final Map<String, String> query;
    try {
      query = Uri.parse(back).queryParameters;
    } on FormatException {
      throw BoardServerError('Sign-in failed: the reply could not be read. Try again.');
    }
    if (query['state'] != state) throw BoardServerError('Sign-in failed: the reply did not match. Try again.');
    final code = query['code'];
    if (code == null || code.isEmpty) {
      throw BoardServerError(query['error_description'] ?? query['error'] ?? 'Sign-in was not approved.');
    }
    final out = await _send(() => _http.post(Uri.parse('$server/person/token'),
        headers: {'Content-Type': 'application/json', 'Accept': 'application/json'},
        body: jsonEncode({'code': code, 'code_verifier': verifier, 'redirect': redirectUri})));
    if (out.statusCode != 200) throw BoardServerError(_reason(out, 'Sign-in failed'));
    Object? token;
    try {
      final data = jsonDecode(out.body);
      token = data is Map ? data['access_token'] : null;
    } on FormatException {
      token = null; // never show the body: it may hold the token
    }
    if (token is! String || token.isEmpty) throw BoardServerError('Sign-in failed: no token came back.');
    await tokens.write(token);
    try {
      return await whoami();
    } on Object {
      await tokens.delete(); // a sign-in that cannot be used leaves nothing behind
      rethrow;
    }
  }

  /// The signed-in person's name, from the server's `whoami`.
  Future<String> whoami() async {
    final me = await callTool('whoami');
    final who = me['principal'] ?? me['login'] ?? me['name'];
    final name = who is String ? who : 'you';
    return name.startsWith('person:') ? name.substring(7) : name;
  }

  /// The server's default board in columns. No board argument: the server picks (ggtts#723 AC4).
  Future<Map<String, dynamic>> appBoard() => callTool('app_board');

  /// Revoke the token on the server (best effort) and delete it here.
  Future<void> signOut() async {
    final token = await _token();
    try {
      await tokens.delete();
    } on Object {
      // the token cannot be read back either; revoke it on the server below
    }
    if (token == null || token.isEmpty) return;
    try {
      await _http
          .post(Uri.parse('$server/person/revoke'), headers: {'Authorization': 'Bearer $token'})
          .timeout(_timeout);
    } on Object {
      // The token is already gone here; it also runs out on its own.
    }
  }

  /// Call one MCP tool and return its structured result.
  Future<Map<String, dynamic>> callTool(String name, [Map<String, dynamic> arguments = const {}]) async {
    final token = await _token();
    if (token == null || token.isEmpty) throw BoardSignedOut('Sign in to see your board.');
    final out = await _send(() => _http.post(Uri.parse('$server/mcp'),
        headers: {
          'Content-Type': 'application/json',
          'Accept': 'application/json, text/event-stream',
          'Authorization': 'Bearer $token',
        },
        body: jsonEncode({
          'jsonrpc': '2.0',
          'id': 1,
          'method': 'tools/call',
          'params': {'name': name, 'arguments': arguments},
        })));
    if (out.statusCode == 401) {
      await tokens.delete();
      throw BoardSignedOut('Your sign-in ran out or was revoked. Sign in again.');
    }
    if (out.statusCode != 200) throw BoardServerError(_reason(out, 'The board server answered ${out.statusCode}'));
    final message = _rpcMessage(out);
    final error = message['error'];
    if (error is Map) throw BoardServerError('${error['message'] ?? 'The board server refused the call.'}');
    final result = message['result'];
    if (result is! Map) throw BoardServerError('The board server sent an answer the app cannot read.');
    final text = [
      for (final c in (result['content'] as List?) ?? const [])
        if (c is Map && c['type'] == 'text') '${c['text']}'
    ].join('\n');
    if (result['isError'] == true) {
      throw BoardServerError(text.isEmpty ? 'The board server refused the call.' : text);
    }
    final structured = result['structuredContent'];
    if (structured is Map) return structured.cast<String, dynamic>();
    try {
      final decoded = jsonDecode(text);
      if (decoded is Map) return decoded.cast<String, dynamic>();
    } on FormatException {
      // fall through
    }
    throw BoardServerError('The board server sent an answer the app cannot read.');
  }

  Future<http.Response> _send(Future<http.Response> Function() request) async {
    try {
      return await request().timeout(_timeout);
    } on SocketException {
      throw BoardOffline();
    } on TimeoutException {
      throw BoardOffline();
    } on http.ClientException {
      throw BoardOffline();
    }
  }

  /// The JSON-RPC message of a plain JSON or an event-stream answer.
  static Map<String, dynamic> _rpcMessage(http.Response out) {
    final type = out.headers['content-type'] ?? '';
    final body = utf8.decode(out.bodyBytes);
    try {
      if (type.contains('text/event-stream')) {
        for (final line in const LineSplitter().convert(body)) {
          if (!line.startsWith('data:')) continue;
          final data = jsonDecode(line.substring(5).trim());
          if (data is Map && (data.containsKey('result') || data.containsKey('error'))) {
            return data.cast<String, dynamic>();
          }
        }
        return const {};
      }
      final data = jsonDecode(body);
      return data is Map ? data.cast<String, dynamic>() : const {};
    } on FormatException {
      return const {};
    }
  }

  /// The server's own reason from an error answer, else [fallback].
  static String _reason(http.Response out, String fallback) {
    try {
      final data = jsonDecode(out.body);
      if (data is Map) {
        final why = data['error_description'] ?? data['error'] ?? data['detail'];
        if (why is String && why.isNotEmpty) return why;
      }
    } on FormatException {
      // not JSON
    }
    return fallback;
  }
}
