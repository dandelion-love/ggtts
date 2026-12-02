import 'dart:async';

import 'ggtts.dart';
import 'resident_model.dart';

/// The existing document-based C API operations needed by a resident reader.
/// This seam allows tests to count calls; it is not another rendering surface.
abstract interface class SharedModelApi {
  int load(
    Map<String, Object?> document,
    void Function(String) notice,
    int? token, {
    required bool withProgress,
  });
  Map<String, Object?> schema();
  Map<String, Object?> capabilities(int handle);
  void render(
    int handle,
    String text,
    Map<String, Object?> options,
    bool Function(Pcm) onPiece,
    int? token,
  );
  void free(int handle);
}

class GgttsModelApi implements SharedModelApi {
  GgttsModelApi(this.engine);
  final Ggtts engine;

  @override
  int load(
    Map<String, Object?> document,
    void Function(String) notice,
    int? token, {
    required bool withProgress,
  }) => withProgress
      ? engine.loadWithProgress(document, notice, cancellationToken: token)
      : engine.load(document);
  @override
  Map<String, Object?> schema() => engine.optionsSchema();
  @override
  Map<String, Object?> capabilities(int handle) => engine.capabilities(handle);
  @override
  void render(
    int handle,
    String text,
    Map<String, Object?> options,
    bool Function(Pcm) onPiece,
    int? token,
  ) => engine.renderStream(
    handle,
    text,
    options,
    onPiece,
    cancellationToken: token,
  );
  @override
  void free(int handle) => engine.free(handle);
}

/// Own on one worker isolate. Each caller supplies its own cancellation token
/// and a stop check backed by an independent controller, not a local Dart flag.
/// Audio output and pending-read files remain owned by the per-read caller.
class SharedEngineSession {
  SharedEngineSession(this.api) {
    _resident = ResidentModel<int>(
      load: (document) => api.load(document, (_) {}, null, withProgress: false),
      release: api.free,
    );
  }
  final SharedModelApi api;
  late final ResidentModel<int> _resident;

  Future<Map<String, Object?>> prepare(
    Map<String, Object?> document, {
    required void Function(String) onProgress,
    required int? cancellationToken,
    required FutureOr<bool> Function() stopped,
  }) => _resident.use(
    document,
    (handle) => {
      'schema': api.schema(),
      'capabilities': api.capabilities(handle),
    },
    open: (doc) =>
        api.load(doc, onProgress, cancellationToken, withProgress: true),
    cancelled: stopped,
  );

  Future<void> render(
    Map<String, Object?> loadDocument,
    String text,
    Map<String, Object?> renderDocument,
    bool Function(Pcm) onPiece, {
    required int? cancellationToken,
    required FutureOr<bool> Function() stopped,
    void Function(int handle)? onReady,
    int Function(int Function())? measureLoad,
  }) {
    var callbackFailed = false;
    var renderEntered = false;
    int? renderHandle;
    final load = loadDocument['load'];
    final device = load is Map ? load['device'] : null;
    return _resident.use(
      loadDocument,
      (handle) {
        onReady?.call(handle);
        renderHandle = handle;
        renderEntered = true;
        api.render(handle, text, renderDocument, (piece) {
          try {
            final accepted = onPiece(piece);
            if (!accepted) callbackFailed = true;
            return accepted;
          } catch (_) {
            callbackFailed = true;
            rethrow;
          }
        }, cancellationToken);
      },
      open: (doc) {
        int load() => api.load(doc, (_) {}, null, withProgress: false);
        return measureLoad == null ? load() : measureLoad(load);
      },
      cancelled: stopped,
      retainOnFailure: (error) async {
        if (!renderEntered ||
            callbackFailed ||
            cancellationToken == null ||
            error is! GgttsException ||
            error.code != -5 ||
            (device != null && device != 'cpu') ||
            !await stopped()) {
          return false;
        }
        final caps = api.capabilities(renderHandle!);
        return caps['family'] == 'qwen3-tts' && caps['cancellable'] == true;
      },
    );
  }

  Future<void> invalidate() => _resident.invalidate();
  Future<void> close() => _resident.close();
}
