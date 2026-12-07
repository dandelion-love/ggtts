import 'dart:async';
import 'dart:isolate';

import 'ggtts.dart';

typedef OfflineBookRunner = Future<void> Function(
  Map<String, Object?> loadDocument,
  Map<String, Object?> renderDocument,
  String epubPath,
  String workDirectory,
  String outputPath,
  int token,
);

class OfflineExportCleanupException implements Exception {
  OfflineExportCleanupException(this.primary, this.cleanup);
  final Object? primary;
  final Object cleanup;
  @override
  String toString() =>
      '${primary == null ? '' : '$primary; '}could not release the export cancellation token: $cleanup';
}

/// Owns a one-shot cancellation token until the export worker has finished.
/// The work directory is retained by the caller so an interrupted render can
/// resume; the native export never replaces an existing destination file.
class OfflineBookExport {
  OfflineBookExport({CancellationApi? cancellation})
    : this.withRunner(
        cancellation ?? CancellationApi(openGgtts()),
        _runOffline,
      );

  OfflineBookExport.withRunner(CancellationApi cancellation, this._run)
    : _create = cancellation.create,
      _signal = cancellation.signal,
      _free = cancellation.free;

  OfflineBookExport.forTesting(
    this._create,
    this._signal,
    this._free,
    this._run,
  );

  final int Function() _create;
  final void Function(int) _signal;
  final void Function(int) _free;
  final OfflineBookRunner _run;
  int? _token;

  Future<void> run({
    required Map<String, Object?> loadDocument,
    required Map<String, Object?> renderDocument,
    required String epubPath,
    required String workDirectory,
    required String outputPath,
  }) async {
    if (_token != null) {
      throw StateError('An offline export is already active.');
    }
    final token = _create();
    _token = token;
    try {
      await _run(
        loadDocument,
        renderDocument,
        epubPath,
        workDirectory,
        outputPath,
        token,
      );
    } catch (error, stack) {
      _token = null;
      try {
        _free(token);
      } catch (cleanup) {
        Error.throwWithStackTrace(
          OfflineExportCleanupException(error, cleanup),
          stack,
        );
      }
      Error.throwWithStackTrace(error, stack);
    }
    _token = null;
    try {
      _free(token);
    } catch (cleanup) {
      throw OfflineExportCleanupException(null, cleanup);
    }
  }

  void cancel() {
    final token = _token;
    if (token != null) _signal(token);
  }
}

Future<void> _runOffline(
  Map<String, Object?> loadDocument,
  Map<String, Object?> renderDocument,
  String epubPath,
  String workDirectory,
  String outputPath,
  int token,
) => Isolate.run(() {
  final engine = Ggtts(openGgtts());
  final handle = engine.loadWithProgress(
    loadDocument,
    (_) {},
    cancellationToken: token,
  );
  try {
    engine.renderBookOffline(
      handle,
      epubPath,
      workDirectory,
      renderDocument,
      cancellationToken: token,
    );
    engine.exportBookOffline(
      workDirectory,
      outputPath,
      cancellationToken: token,
    );
  } finally {
    engine.free(handle);
  }
});
