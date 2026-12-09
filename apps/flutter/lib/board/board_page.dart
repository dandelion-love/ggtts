// The Board screen (ggtts#723) with its sign-in (ggtts#725): the board server's columns and the items
// waiting for the signed-in person. Read-only; the app holds no GitHub or cloud credential.
import 'package:material_ui/material_ui.dart';
import 'package:flutter_web_auth_2/flutter_web_auth_2.dart';
import 'package:url_launcher/url_launcher.dart';

import 'board_client.dart';
import 'board_model.dart';
import 'board_settings.dart';
import 'token_store.dart';

/// Everything the screen talks to, so tests can replace each one.
class BoardDeps {
  BoardDeps({
    required this.servers,
    required this.tokens,
    Authenticate? authenticate,
    Future<void> Function(Uri url)? openUrl,
    BoardClient Function(String server, TokenStore tokens)? client,
    DateTime Function()? now,
  })  : authenticate = authenticate ??
            ((url, scheme) => FlutterWebAuth2.authenticate(url: url.toString(), callbackUrlScheme: scheme)),
        openUrl = openUrl ?? ((url) => launchUrl(url, mode: LaunchMode.externalApplication)),
        client = client ?? ((server, tokens) => BoardClient(server: server, tokens: tokens)),
        now = now ?? DateTime.now;

  final Future<BoardServerStore> servers;
  final TokenStore tokens;
  final Authenticate authenticate;
  final Future<void> Function(Uri url) openUrl;
  final BoardClient Function(String server, TokenStore tokens) client;
  final DateTime Function() now;

  static BoardDeps live() => BoardDeps(servers: BoardServerStore.open(), tokens: SecureTokenStore());
}

class BoardPage extends StatefulWidget {
  const BoardPage({super.key, this.deps});
  final BoardDeps? deps;

  @override
  State<BoardPage> createState() => _BoardPageState();
}

enum _Stage { starting, needServer, needSignIn, board }

class _BoardPageState extends State<BoardPage> {
  late final BoardDeps _deps = widget.deps ?? BoardDeps.live();
  final _serverField = TextEditingController();
  _Stage _stage = _Stage.starting;
  String _server = '';
  BoardClient? _client;
  String? _who;
  BoardView? _view;
  DateTime? _loadedAt;
  bool _offline = false;
  bool _busy = false;
  String? _message;

  @override
  void initState() {
    super.initState();
    _start();
  }

  @override
  void dispose() {
    _serverField.dispose();
    super.dispose();
  }

  Future<void> _start() async {
    _server = await (await _deps.servers).read();
    _serverField.text = _server;
    if (_server.isEmpty) return _go(_Stage.needServer);
    _client = _deps.client(_server, _deps.tokens);
    if (!await _client!.signedIn) return _go(_Stage.needSignIn);
    _go(_Stage.board);
    await _load(firstLoad: true);
  }

  void _go(_Stage stage, {String? message}) {
    if (!mounted) return;
    setState(() {
      _stage = stage;
      _message = message;
    });
  }

  Future<void> _saveServer() async {
    try {
      final saved = await (await _deps.servers).write(_serverField.text);
      if (saved != _server) await _deps.tokens.delete(); // a token belongs to one server
      _server = saved;
      _client = saved.isEmpty ? null : _deps.client(saved, _deps.tokens);
      _view = null;
      _go(saved.isEmpty ? _Stage.needServer : _Stage.needSignIn);
    } on FormatException catch (e) {
      _go(_Stage.needServer, message: e.message);
    }
  }

  Future<void> _signIn() async {
    setState(() => _busy = true);
    try {
      _who = await _client!.signIn(_deps.authenticate);
      _go(_Stage.board);
      await _load();
    } on BoardOffline catch (e) {
      _go(_Stage.needSignIn, message: '$e');
    } on BoardServerError catch (e) {
      _go(_Stage.needSignIn, message: e.reason);
    } on BoardSignedOut catch (e) {
      _go(_Stage.needSignIn, message: e.reason);
    } finally {
      if (mounted) setState(() => _busy = false);
    }
  }

  Future<void> _signOut() async {
    await _client?.signOut();
    _view = null;
    _who = null;
    _go(_Stage.needSignIn, message: 'Signed out.');
  }

  Future<void> _load({bool firstLoad = false}) async {
    final client = _client;
    if (client == null) return;
    try {
      _who ??= await client.whoami();
      final view = BoardView.fromJson(await client.appBoard());
      if (!mounted) return;
      setState(() {
        _view = view;
        _loadedAt = _deps.now();
        _offline = false;
        _message = null;
      });
    } on BoardSignedOut catch (e) {
      _view = null;
      _go(_Stage.needSignIn, message: e.reason);
    } on BoardOffline {
      if (mounted) setState(() => _offline = true);
    } on BoardServerError catch (e) {
      if (mounted) setState(() => _message = e.reason);
    }
  }

  Future<void> _open(BoardItem item) async {
    final url = item.url == null ? null : Uri.tryParse(item.url!);
    if (url == null || !(url.scheme == 'https' || url.scheme == 'http')) return;
    await _deps.openUrl(url);
  }

  String _time(DateTime t) =>
      '${t.hour.toString().padLeft(2, '0')}:${t.minute.toString().padLeft(2, '0')}';

  @override
  Widget build(BuildContext context) {
    return Scaffold(
      appBar: AppBar(
        title: const Text('Board'),
        actions: [
          if (_stage == _Stage.board)
            IconButton(tooltip: 'Refresh', icon: const Icon(Icons.refresh), onPressed: _load),
          if (_stage == _Stage.board || _stage == _Stage.needSignIn)
            PopupMenuButton<String>(
              onSelected: (v) => v == 'out' ? _signOut() : _go(_Stage.needServer),
              itemBuilder: (_) => [
                const PopupMenuItem(value: 'server', child: Text('Change board server')),
                if (_stage == _Stage.board) const PopupMenuItem(value: 'out', child: Text('Sign out')),
              ],
            ),
        ],
      ),
      body: switch (_stage) {
        _Stage.starting => const Center(child: CircularProgressIndicator()),
        _Stage.needServer => _serverForm(),
        _Stage.needSignIn => _signInPrompt(),
        _Stage.board => _board(),
      },
    );
  }

  Widget _serverForm() => ListView(padding: const EdgeInsets.all(16), children: [
        const Text('Board server', style: TextStyle(fontWeight: FontWeight.bold)),
        const SizedBox(height: 8),
        const Text('The address of your board server, for example https://board.example.org.'),
        TextField(
          key: const Key('board-server-field'),
          controller: _serverField,
          keyboardType: TextInputType.url,
          autocorrect: false,
          decoration: InputDecoration(hintText: 'https://', errorText: _message),
          onSubmitted: (_) => _saveServer(),
        ),
        const SizedBox(height: 12),
        FilledButton(onPressed: _saveServer, child: const Text('Save')),
      ]);

  Widget _signInPrompt() => ListView(padding: const EdgeInsets.all(16), children: [
        Text('Board server: $_server'),
        const SizedBox(height: 12),
        if (_message != null) Text(_message!, key: const Key('board-message')),
        const SizedBox(height: 12),
        FilledButton.icon(
          onPressed: _busy ? null : _signIn,
          icon: const Icon(Icons.login),
          label: const Text('Sign in with GitHub'),
        ),
      ]);

  Widget _board() {
    final view = _view;
    final rows = <Widget>[
      if (_who != null) Text('Signed in as $_who'),
      if (_loadedAt != null)
        Text(_offline
            ? 'Offline. Showing the board as of ${_time(_loadedAt!)}.'
            : 'Last loaded ${_time(_loadedAt!)}'),
      if (_offline && _loadedAt == null) const Text('Offline. The board will load when you are back online.'),
      if (_message != null)
        Card(
          color: Theme.of(context).colorScheme.errorContainer,
          child: Padding(padding: const EdgeInsets.all(12), child: Text(_message!, key: const Key('board-message'))),
        ),
    ];
    if (view == null && !_offline && _message == null) {
      rows.add(const Padding(padding: EdgeInsets.all(24), child: Center(child: CircularProgressIndicator())));
    }
    if (view != null) {
      final waiting = view.waitingForMe;
      rows.add(const SizedBox(height: 12));
      rows.add(Text('Waiting for me (${waiting.length})', style: Theme.of(context).textTheme.titleMedium));
      if (waiting.isEmpty) {
        rows.add(const Padding(padding: EdgeInsets.symmetric(vertical: 8), child: Text('Nothing is waiting for you')));
      }
      for (final item in waiting) {
        rows.add(_itemTile(item, key: Key('waiting-${item.ref}')));
      }
      rows.add(const Divider());
      for (final g in view.groups) {
        rows.add(ExpansionTile(
          key: Key('group-${g.key}'),
          title: Text('${g.label} (${g.items.length})'),
          initiallyExpanded: g.items.isNotEmpty && g.items.length <= 8,
          children: [for (final i in g.items) _itemTile(i)],
        ));
      }
      if (view.truncated) rows.add(const Text('Only part of the board is shown.'));
    }
    return RefreshIndicator(
      onRefresh: _load,
      child: ListView(physics: const AlwaysScrollableScrollPhysics(), padding: const EdgeInsets.all(16), children: rows),
    );
  }

  Widget _itemTile(BoardItem item, {Key? key}) {
    final details = [
      if (item.ref.isNotEmpty) item.ref,
      if (item.worker != null) item.worker!,
      if (item.timeLeft != null) item.timeLeft!,
    ].join(' · ');
    return ListTile(
      key: key,
      contentPadding: EdgeInsets.zero,
      title: Text(item.title),
      subtitle: details.isEmpty ? null : Text(details),
      trailing: item.url == null ? null : const Icon(Icons.open_in_new, size: 18),
      onTap: item.url == null ? null : () => _open(item),
    );
  }
}
