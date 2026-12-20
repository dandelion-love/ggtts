import 'dart:convert';
import 'dart:ffi';
import 'dart:isolate';
import 'dart:typed_data';

import 'package:ffi/ffi.dart';

import 'epub_import.dart';
import 'ggtts.dart';

typedef _InspectC = Int32 Function(
  Pointer<Utf8>,
  Uint64,
  Pointer<Pointer<Utf8>>,
);
typedef _InspectD = int Function(Pointer<Utf8>, int, Pointer<Pointer<Utf8>>);
typedef _LastErrorC = Pointer<Utf8> Function();
typedef _FreeC = Void Function(Pointer<Utf8>);
typedef _FreeD = void Function(Pointer<Utf8>);
const _outputLimit = 16 * 1024 * 1024;

/// Calls the optional shared ABI on the calling isolate; never duplicates parsing.
String inspectEpubNative(String path, int token, {DynamicLibrary? library}) {
  final lib = library ?? openGgtts();
  late final _InspectD inspect;
  try {
    inspect = lib.lookupFunction<_InspectC, _InspectD>('ggtts_book_inspect');
  } on ArgumentError {
    throw UnsupportedError(
      'This native library does not support EPUB inspection.',
    );
  }
  final error = lib.lookupFunction<_LastErrorC, _LastErrorC>(
    'ggtts_last_error',
  );
  final free = lib.lookupFunction<_FreeC, _FreeD>('ggtts_string_free');
  return using((arena) {
    final input = path.toNativeUtf8(allocator: arena);
    final out = arena<Pointer<Utf8>>();
    out.value = nullptr;
    final rc = inspect(input, token, out);
    final result = out.value;
    try {
      if (rc != 0) {
        final message = error();
        throw GgttsException(
          rc,
          message == nullptr
              ? 'EPUB inspection failed.'
              : message.toDartString(),
        );
      }
      if (result == nullptr) {
        throw StateError('EPUB inspection returned no data.');
      }
      final bytes = result.cast<Uint8>();
      var length = 0;
      while (length <= _outputLimit && bytes[length] != 0) {
        length++;
      }
      if (length > _outputLimit) {
        throw const FormatException(
          'EPUB inspection output exceeds the app limit.',
        );
      }
      return utf8.decode(Uint8List.fromList(bytes.asTypedList(length)));
    } finally {
      if (result != nullptr) free(result);
    }
  });
}

class EpubTokenCleanupException implements Exception {
  EpubTokenCleanupException(this.primary, this.cleanup);
  final Object? primary;
  final Object cleanup;
  @override
  String toString() =>
      '${primary == null ? '' : '$primary; '}could not release the EPUB cancellation token: $cleanup';
}

/// One inspection at a time. Cancellation fences late success; the token is
/// retained until the worker future completes, even if cancellation is signalled.
class AndroidEpubInspection {
  AndroidEpubInspection({CancellationApi? cancellation})
    : this._native(cancellation ?? CancellationApi(openGgtts()));

  AndroidEpubInspection._native(CancellationApi cancellation)
    : _create = cancellation.create,
      _signal = cancellation.signal,
      _free = cancellation.free,
      _run = inspectBookInWorker;

  // Keep the potentially 16 MiB inspection result and its decoded object
  // graph in the same worker. Only the finished book crosses isolates.
  static Future<ImportedBook> inspectBookInWorker(
    String path,
    int token, {
    String Function(String, int) inspectNative = inspectEpubNative,
  }) => Isolate.run(() => ImportedBook.fromJson(inspectNative(path, token)));

  AndroidEpubInspection.withCallbacks(
    CancellationApi cancellation,
    Future<String> Function(String, int) run,
  ) : this.forTesting(
        cancellation.create,
        cancellation.signal,
        cancellation.free,
        run,
      );

  AndroidEpubInspection.forTesting(
    this._create,
    this._signal,
    this._free,
    Future<String> Function(String, int) run,
  ) : _run = ((path, token) async =>
          ImportedBook.fromJson(await run(path, token)));

  final int Function() _create;
  final void Function(int) _signal, _free;
  final Future<ImportedBook> Function(String, int) _run;
  int? _token;
  bool _cancelled = false;

  Future<ImportedBook> inspect(String privatePath) async {
    if (_token != null) throw StateError('EPUB inspection already active.');
    _cancelled = false;
    final token = _create();
    _token = token;
    ImportedBook book;
    try {
      book = await _run(privatePath, token);
      if (_cancelled) throw StateError('EPUB inspection cancelled.');
    } catch (error, stack) {
      _token = null;
      try {
        _free(token);
      } catch (cleanup) {
        Error.throwWithStackTrace(
          EpubTokenCleanupException(error, cleanup),
          stack,
        );
      }
      Error.throwWithStackTrace(error, stack);
    }
    _token = null;
    try {
      _free(token);
    } catch (cleanup) {
      throw EpubTokenCleanupException(null, cleanup);
    }
    return book;
  }

  void cancel() {
    _cancelled = true;
    final token = _token;
    if (token != null) _signal(token);
  }
}
