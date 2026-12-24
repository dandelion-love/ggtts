// dart:ffi bindings to the ggtts C ABI (crates/ggtts-ffi/include/ggtts.h), options-document calls only.
//
// The app never fills ggtts_settings or calls ggtts_load_with: every setting travels in an options document
// (schemas/ggtts-options-1.schema.json), so the app carries whatever the shared table carries.
import 'dart:convert';
import 'dart:ffi';
import 'dart:isolate';
import 'dart:io';
import 'dart:typed_data';

import 'package:ffi/ffi.dart';

/// The ABI version this app is written against: ggtts_load_opts and ggtts_render_opts (4), ggtts_capabilities (5).
const int requiredAbi = 5;

const int _ok = 0;

typedef _AbiVersionC = Uint32 Function();
typedef _AbiVersionD = int Function();
typedef _LoadOptsC = Int32 Function(Pointer<Utf8>, Pointer<Uint64>);
typedef _LoadOptsD = int Function(Pointer<Utf8>, Pointer<Uint64>);
typedef _PrefetchSteerC = Int32 Function(
  Pointer<Utf8>,
  Pointer<Utf8>,
  Int32,
  Pointer<Pointer<Utf8>>,
);
typedef _PrefetchSteerD = int Function(
  Pointer<Utf8>,
  Pointer<Utf8>,
  int,
  Pointer<Pointer<Utf8>>,
);
typedef _ProgressC = Void Function(Pointer<Utf8>, Pointer<Void>);
typedef _LoadProgressC = Int32 Function(
  Pointer<Utf8>,
  Pointer<Uint64>,
  Pointer<NativeFunction<_ProgressC>>,
  Pointer<Void>,
);
typedef _LoadProgressD = int Function(
  Pointer<Utf8>,
  Pointer<Uint64>,
  Pointer<NativeFunction<_ProgressC>>,
  Pointer<Void>,
);
typedef _LoadCancelC = Int32 Function(
  Pointer<Utf8>,
  Pointer<Uint64>,
  Uint64,
  Pointer<NativeFunction<_ProgressC>>,
  Pointer<Void>,
);
typedef _LoadCancelD = int Function(
  Pointer<Utf8>,
  Pointer<Uint64>,
  int,
  Pointer<NativeFunction<_ProgressC>>,
  Pointer<Void>,
);
typedef _PieceC = Int32 Function(Pointer<Void>, Pointer<Float>, Size, Uint32);

typedef _TimingEventC = Int32 Function(Pointer<Void>, Pointer<Utf8>);
typedef _TimingRenderC = Int32 Function(
  Uint64,
  Pointer<Utf8>,
  Pointer<Utf8>,
  Uint64,
  Pointer<NativeFunction<_TimingEventC>>,
  Pointer<Void>,
  Pointer<NativeFunction<_PieceC>>,
  Pointer<Void>,
);
typedef _TimingRenderD = int Function(
  int,
  Pointer<Utf8>,
  Pointer<Utf8>,
  int,
  Pointer<NativeFunction<_TimingEventC>>,
  Pointer<Void>,
  Pointer<NativeFunction<_PieceC>>,
  Pointer<Void>,
);

/// Operation-local read observations. The callback must stay on the render isolate.
typedef ReadProgressCallback = void Function(
  int kind,
  int indexOrCount,
  int value,
  int rate,
);
typedef _ProgressEventC = Void Function(
  Pointer<Void>,
  Uint32,
  Uint64,
  Uint64,
  Uint32,
);
typedef _ProgressRenderC = Int32 Function(
  Uint64,
  Pointer<Utf8>,
  Pointer<Utf8>,
  Uint64,
  Pointer<NativeFunction<_TimingEventC>>,
  Pointer<Void>,
  Pointer<NativeFunction<_PieceC>>,
  Pointer<Void>,
  Pointer<NativeFunction<_ProgressEventC>>,
  Pointer<Void>,
);
typedef _ProgressRenderD = int Function(
  int,
  Pointer<Utf8>,
  Pointer<Utf8>,
  int,
  Pointer<NativeFunction<_TimingEventC>>,
  Pointer<Void>,
  Pointer<NativeFunction<_PieceC>>,
  Pointer<Void>,
  Pointer<NativeFunction<_ProgressEventC>>,
  Pointer<Void>,
);

final class _NativeEvidence extends Struct {
  @Size()
  external int chunk;
  external Pointer<Uint8> text;
  @Size()
  external int textLen;
  @Uint64()
  external int seed;
  @Uint32()
  external int draw;
  @Uint32()
  external int stop;
  @Size()
  external int start;
  @Size()
  external int speechEnd;
  external Pointer<Float> samples;
  @Size()
  external int len;
  @Uint32()
  external int rate;
}

typedef _EvidenceCallbackC = Int32 Function(
  Pointer<Void>,
  Pointer<_NativeEvidence>,
);
typedef _EvidenceRenderC = Int32 Function(
  Uint64,
  Pointer<Utf8>,
  Pointer<Utf8>,
  Pointer<NativeFunction<_EvidenceCallbackC>>,
  Pointer<Void>,
);
typedef _EvidenceRenderD = int Function(
  int,
  Pointer<Utf8>,
  Pointer<Utf8>,
  Pointer<NativeFunction<_EvidenceCallbackC>>,
  Pointer<Void>,
);
typedef _EvidenceCancelC = Int32 Function(
  Uint64,
  Pointer<Utf8>,
  Pointer<Utf8>,
  Uint64,
  Pointer<NativeFunction<_EvidenceCallbackC>>,
  Pointer<Void>,
);
typedef _EvidenceCancelD = int Function(
  int,
  Pointer<Utf8>,
  Pointer<Utf8>,
  int,
  Pointer<NativeFunction<_EvidenceCallbackC>>,
  Pointer<Void>,
);
typedef _RenderOptsC = Int32 Function(
  Uint64,
  Pointer<Utf8>,
  Pointer<Utf8>,
  Pointer<NativeFunction<_PieceC>>,
  Pointer<Void>,
  Pointer<Pointer<Float>>,
  Pointer<Size>,
  Pointer<Uint32>,
);
typedef _RenderOptsD = int Function(
  int,
  Pointer<Utf8>,
  Pointer<Utf8>,
  Pointer<NativeFunction<_PieceC>>,
  Pointer<Void>,
  Pointer<Pointer<Float>>,
  Pointer<Size>,
  Pointer<Uint32>,
);
typedef _CancelNewC = Int32 Function(Pointer<Uint64>);
typedef _CancelNewD = int Function(Pointer<Uint64>);
typedef _CancelOpC = Int32 Function(Uint64);
typedef _CancelOpD = int Function(int);
typedef _CancelRenderC = Int32 Function(
  Uint64,
  Pointer<Utf8>,
  Pointer<Utf8>,
  Uint64,
  Pointer<NativeFunction<_PieceC>>,
  Pointer<Void>,
);
typedef _CancelRenderD = int Function(
  int,
  Pointer<Utf8>,
  Pointer<Utf8>,
  int,
  Pointer<NativeFunction<_PieceC>>,
  Pointer<Void>,
);

final class _NativeBoundaryEvent extends Struct {
  @Uint32()
  external int kind;
  @Uint32()
  external int flags;
  @Size()
  external int chunk;
  external Pointer<Uint8> text;
  @Size()
  external int textLen;
  @Size()
  external int start;
  external Pointer<Float> samples;
  @Size()
  external int len;
  @Uint32()
  external int rate;
  @Size()
  external int speechEnd;
}

typedef _BoundaryCallbackC = Int32 Function(
  Pointer<Void>,
  Pointer<_NativeBoundaryEvent>,
);
typedef _BoundaryRenderC = Int32 Function(
  Uint64,
  Pointer<Utf8>,
  Pointer<Utf8>,
  Uint64,
  Pointer<NativeFunction<_BoundaryCallbackC>>,
  Pointer<Void>,
);
typedef _BoundaryRenderD = int Function(
  int,
  Pointer<Utf8>,
  Pointer<Utf8>,
  int,
  Pointer<NativeFunction<_BoundaryCallbackC>>,
  Pointer<Void>,
);

typedef _AdaptiveBoundaryRenderC = Int32 Function(
  Uint64,
  Pointer<Utf8>,
  Pointer<Utf8>,
  Uint64,
  Uint64,
  Uint32,
  Pointer<NativeFunction<_BoundaryCallbackC>>,
  Pointer<Void>,
);
typedef _AdaptiveBoundaryRenderD = int Function(
  int,
  Pointer<Utf8>,
  Pointer<Utf8>,
  int,
  int,
  int,
  Pointer<NativeFunction<_BoundaryCallbackC>>,
  Pointer<Void>,
);

typedef _BookOfflineC = Int32 Function(
  Uint64,
  Pointer<Utf8>,
  Pointer<Utf8>,
  Pointer<Utf8>,
  Uint64,
);
typedef _BookOfflineD = int Function(
  int,
  Pointer<Utf8>,
  Pointer<Utf8>,
  Pointer<Utf8>,
  int,
);

typedef _BookExportC = Int32 Function(Pointer<Utf8>, Pointer<Utf8>, Uint64);
typedef _BookExportD = int Function(Pointer<Utf8>, Pointer<Utf8>, int);

/// A committed planned-chunk boundary; sample end includes any trailing gap.
/// The whole read is provisional until the render returns successfully.
class PlannedAudioBoundary {
  const PlannedAudioBoundary(
    this.chunk,
    this.text,
    this.end, {
    required this.sentenceEnd,
    required this.paragraphEnd,
    required this.inputEnd,
    this.speechEnd,
    this.notSpoken = false,
  });
  final int chunk, end;

  /// Null when the loaded native library predates ABI 20.
  final int? speechEnd;
  final String text;
  final bool sentenceEnd, paragraphEnd, inputEnd;

  /// The chunk's kept draw was judged silent, so [text] was not spoken (ABI
  /// 22; always false from an older library).
  final bool notSpoken;
}

/// The chunk completion flags a library of ABI version [abi] may set: sentence
/// end 2, paragraph end 4, end of input 8, and from ABI 22 not spoken 16.
int knownCompletionFlags(int abi) => abi >= 22 ? 30 : 14;

/// Whether completion [flags] say the chunk's text was not spoken (ABI 22).
bool completionNotSpoken(int flags) => flags & 16 != 0;

/// One-shot native cancellation IDs. Keep each ID until its render and all
/// outstanding signals have returned. An ABI-5 library is explicitly refused.
class CancellationApi {
  factory CancellationApi(DynamicLibrary lib) {
    final abi = lib.lookupFunction<_AbiVersionC, _AbiVersionD>(
      'ggtts_abi_version',
    )();
    if (abi < 6) throw UnsupportedError('Native cancellation requires ABI 6.');
    return CancellationApi._(lib);
  }

  CancellationApi._(DynamicLibrary lib)
    : _new = lib.lookupFunction<_CancelNewC, _CancelNewD>('ggtts_cancel_new'),
      _signal = lib.lookupFunction<_CancelOpC, _CancelOpD>(
        'ggtts_cancel_signal',
      ),
      _free = lib.lookupFunction<_CancelOpC, _CancelOpD>('ggtts_cancel_free');
  final _CancelNewD _new;
  final _CancelOpD _signal, _free;
  int create() => using((arena) {
    final out = arena<Uint64>();
    final rc = _new(out);
    if (rc != 0) throw StateError('Cannot create cancellation token ($rc).');
    return out.value;
  });
  void signal(int id) {
    final rc = _signal(id);
    if (rc != 0) throw StateError('Cannot signal cancellation token ($rc).');
  }

  void free(int id) {
    final rc = _free(id);
    if (rc != 0) throw StateError('Cannot release cancellation token ($rc).');
  }
}

typedef _PcmFreeC = Void Function(Pointer<Float>, Size);
typedef _PcmFreeD = void Function(Pointer<Float>, int);
typedef _FreeC = Int32 Function(Uint64);
typedef _FreeD = int Function(int);
typedef _LastErrorC = Pointer<Utf8> Function();
typedef _SchemaC = Pointer<Utf8> Function();
typedef _CapabilitiesC = Int32 Function(Uint64, Pointer<Pointer<Utf8>>);
typedef _CapabilitiesD = int Function(int, Pointer<Pointer<Utf8>>);
typedef _ConfigureC = Int32 Function(Pointer<Utf8>, Pointer<Pointer<Utf8>>);
typedef _ConfigureD = int Function(Pointer<Utf8>, Pointer<Pointer<Utf8>>);
typedef _StringFreeC = Void Function(Pointer<Utf8>);
typedef _StringFreeD = void Function(Pointer<Utf8>);

/// A call the library refused: its code and ggtts_last_error()'s message.
class GgttsException implements Exception {
  GgttsException(this.code, this.message, {this.key});
  final int code;
  final String message;
  final String? key;
  @override
  String toString() => 'ggtts error $code: $message';
}

/// One read: mono float samples and their rate.
class Pcm {
  Pcm(this.samples, this.rate);
  final Float32List samples;
  final int rate;
  double get seconds => samples.length / rate;
}

/// A copied kept chunk and its positions in the generated stream, not a device playback position.
class EvidencePiece {
  const EvidencePiece({
    required this.chunk,
    required this.text,
    required this.start,
    required this.speechEnd,
    required this.pcm,
  });
  final int chunk;
  final String text;
  final int start;
  final int speechEnd;
  final Pcm pcm;
}

/// Open the platform library and check its ABI before looking up newer entry points.
DynamicLibrary openGgtts() {
  final override = Platform.environment['GGTTS_LIB'];
  final exeDir = File(Platform.resolvedExecutable).parent.path;
  final String path;
  if (override != null && override.isNotEmpty) {
    path = override;
  } else if (Platform.isAndroid) {
    path = 'libggtts_ffi.so';
  } else if (Platform.isLinux) {
    path = '$exeDir/lib/libggtts_ffi.so';
  } else if (Platform.isWindows) {
    path = '$exeDir/ggtts_ffi.dll';
  } else {
    throw UnsupportedError(
      'ggtts is not packaged for ${Platform.operatingSystem}',
    );
  }
  final lib = DynamicLibrary.open(path);
  final abi = lib.lookupFunction<_AbiVersionC, _AbiVersionD>(
    'ggtts_abi_version',
  )();
  if (abi < requiredAbi) {
    throw StateError(
      'library ABI $abi is older than the $requiredAbi this app needs',
    );
  }
  return lib;
}

class Ggtts {
  Ggtts(DynamicLibrary lib)
    : _lib = lib,
      _abiVersion = lib.lookupFunction<_AbiVersionC, _AbiVersionD>(
        'ggtts_abi_version',
      ),
      _loadOpts = lib.lookupFunction<_LoadOptsC, _LoadOptsD>('ggtts_load_opts'),
      _renderOpts = lib.lookupFunction<_RenderOptsC, _RenderOptsD>(
        'ggtts_render_opts',
      ),
      _pcmFree = lib.lookupFunction<_PcmFreeC, _PcmFreeD>('ggtts_pcm_free'),
      _free = lib.lookupFunction<_FreeC, _FreeD>('ggtts_free'),
      _lastError = lib.lookupFunction<_LastErrorC, _LastErrorC>(
        'ggtts_last_error',
      ),
      _optionsSchema = lib.lookupFunction<_SchemaC, _SchemaC>(
        'ggtts_options_schema',
      ),
      _capabilities = lib.lookupFunction<_CapabilitiesC, _CapabilitiesD>(
        'ggtts_capabilities',
      ),
      _stringFree = lib.lookupFunction<_StringFreeC, _StringFreeD>(
        'ggtts_string_free',
      );

  final DynamicLibrary _lib;
  final _AbiVersionD _abiVersion;
  final _LoadOptsD _loadOpts;
  final _RenderOptsD _renderOpts;
  final _PcmFreeD _pcmFree;
  final _FreeD _free;
  final Pointer<Utf8> Function() _lastError;
  final Pointer<Utf8> Function() _optionsSchema;
  final _CapabilitiesD _capabilities;
  final _StringFreeD _stringFree;

  int abiVersion() => _abiVersion();

  /// Null for older native libraries that do not provide shared defaults.
  int? adaptiveDefaultWaitMs() {
    if (_abiVersion() < 19) return null;
    try {
      final wait = _lib.lookupFunction<Uint32 Function(), int Function()>(
        'ggtts_adaptive_default_wait_ms',
      )();
      return wait > 0 && wait <= 20000 ? wait : null;
    } on ArgumentError {
      return null;
    }
  }

  /// This library's build, `"<version> <commit>"` (ggtts_version, ABI 14),
  /// the value a configure report records as `ggtts_build` (#843); null from
  /// an older library.
  String? libraryBuild() {
    if (_abiVersion() < 14) return null;
    final build = _lib.lookupFunction<_SchemaC, _SchemaC>('ggtts_version')();
    return build == nullptr ? null : build.toDartString();
  }

  bool get supportsSteerPrefetch {
    try {
      _lib.lookup<NativeFunction<_PrefetchSteerC>>('ggtts_prefetch_steer');
      return true;
    } on ArgumentError {
      return false;
    }
  }

  bool get supportsEvidence {
    try {
      _lib.lookup<NativeFunction<_EvidenceCancelC>>(
        'ggtts_render_document_evidence_cancellable',
      );
      return true;
    } on ArgumentError {
      return false;
    }
  }

  bool get supportsReadProgress =>
      _abiVersion() >= 21 &&
      _lib.providesSymbol('ggtts_render_opts_progress_cancellable');

  bool get supportsReadTiming {
    if (_abiVersion() < 20) return false;
    try {
      _lib.lookup<NativeFunction<_TimingRenderC>>(
        'ggtts_render_opts_timing_cancellable',
      );
      return true;
    } on ArgumentError {
      return false;
    }
  }

  /// Populate the engine's steering cache without loading a model.
  /// This is synchronous and must run off the UI isolate.
  String prefetchSteer(String url, {String? cacheDir, bool offline = false}) {
    if (_abiVersion() < 11) {
      throw UnsupportedError('Steering prefetch requires native ABI 11.');
    }
    final prefetch = _lib.lookupFunction<_PrefetchSteerC, _PrefetchSteerD>(
      'ggtts_prefetch_steer',
    );
    return using((arena) {
      final result = arena<Pointer<Utf8>>();
      result.value = nullptr;
      _check(
        prefetch(
          url.toNativeUtf8(allocator: arena),
          cacheDir == null ? nullptr : cacheDir.toNativeUtf8(allocator: arena),
          offline ? 1 : 0,
          result,
        ),
      );
      final path = result.value;
      if (path == nullptr) {
        throw StateError('Steering prefetch returned no path.');
      }
      try {
        return path.toDartString();
      } finally {
        _stringFree(path);
      }
    });
  }

  /// Engine-owned installable releases; no model load or network is needed.
  Map<String, Object?> modelCatalog() {
    if (_abiVersion() < 10) {
      throw UnsupportedError('Model catalog requires native ABI 10.');
    }
    final catalog = _lib.lookupFunction<_SchemaC, _SchemaC>(
      'ggtts_model_catalog',
    )();
    if (catalog == nullptr) throw StateError('Model catalog is unavailable.');
    final value = jsonDecode(catalog.toDartString());
    if (value is! Map<String, dynamic> ||
        value['format'] != 'ggtts-model-catalog/1' ||
        value['models'] is! List) {
      throw const FormatException('Invalid model catalog.');
    }
    return Map<String, Object?>.from(value);
  }

  /// Sets this install up for the device (#830): ggtts_configure picks the
  /// device profile (`auto`, or `load.profile`), fetches the files it lacks
  /// unless `load.offline`, saves the choice in `load.cache_dir`, and returns
  /// its report (`ggtts-profile/1`). Later loads without `load.profile` use it.
  Map<String, Object?> configure(Map<String, Object?> options) {
    if (_abiVersion() < 13) {
      throw UnsupportedError('Device setup requires native ABI 13.');
    }
    final configure = _lib.lookupFunction<_ConfigureC, _ConfigureD>(
      'ggtts_configure',
    );
    return using((arena) {
      final doc = jsonEncode(options).toNativeUtf8(allocator: arena);
      final out = arena<Pointer<Utf8>>();
      _check(configure(doc, out));
      try {
        final value = jsonDecode(out.value.toDartString());
        if (value is! Map<String, dynamic> ||
            value['format'] != 'ggtts-profile/1') {
          throw const FormatException('Invalid configure report.');
        }
        return Map<String, Object?>.from(value);
      } finally {
        _stringFree(out.value);
      }
    });
  }

  String _error() {
    final p = _lastError();
    return p == nullptr ? '' : p.toDartString();
  }

  void _check(int rc) {
    if (rc != _ok) {
      final message = _error();
      String? key;
      try {
        final pointer = _lib.lookupFunction<_LastErrorC, _LastErrorC>(
          'ggtts_last_error_key',
        )();
        if (pointer != nullptr) key = pointer.toDartString();
      } on ArgumentError {
        // Some older test or third-party libraries omit optional introspection.
      }
      throw GgttsException(rc, message, key: key);
    }
  }

  /// ggtts_load_opts with a load document, for example {"load": {"offline": true}}.
  int load(Map<String, Object?> options) {
    return using((arena) {
      final doc = jsonEncode(options).toNativeUtf8(allocator: arena);
      final handle = arena<Uint64>();
      _check(_loadOpts(doc, handle));
      return handle.value;
    });
  }

  /// Loads with synchronous progress notices. A notice is copied before the
  /// native callback returns; it cannot cancel the load.
  int loadWithProgress(
    Map<String, Object?> options,
    void Function(String) notice, {
    int? cancellationToken,
  }) {
    if (cancellationToken != null && _abiVersion() < 8) {
      throw UnsupportedError(
        'Model preparation cancellation requires native ABI 8.',
      );
    }
    if (_abiVersion() < 7) {
      throw UnsupportedError(
        'Model preparation progress requires native ABI 7.',
      );
    }
    final load = _lib.lookupFunction<_LoadProgressC, _LoadProgressD>(
      'ggtts_load_opts_with_progress',
    );
    final callback = NativeCallable<_ProgressC>.isolateLocal((
      Pointer<Utf8> text,
      Pointer<Void> _,
    ) {
      try {
        if (text != nullptr) notice(text.toDartString());
      } catch (_) {
        // Progress must not change the load outcome.
      }
    });
    try {
      return using((arena) {
        final doc = jsonEncode(options).toNativeUtf8(allocator: arena);
        final handle = arena<Uint64>();
        final rc = cancellationToken == null
            ? load(doc, handle, callback.nativeFunction, nullptr)
            : _lib.lookupFunction<_LoadCancelC, _LoadCancelD>(
                'ggtts_load_opts_cancellable',
              )(
                doc,
                handle,
                cancellationToken,
                callback.nativeFunction,
                nullptr,
              );
        _check(rc);
        return handle.value;
      });
    } finally {
      callback.close();
    }
  }

  /// The options schema is library-owned static JSON; never free its pointer.
  Map<String, Object?> optionsSchema() {
    final p = _optionsSchema();
    if (p == nullptr) throw StateError('ggtts_options_schema returned NULL');
    return jsonDecode(p.toDartString()) as Map<String, Object?>;
  }

  /// ggtts_capabilities of a loaded engine, decoded.
  Map<String, Object?> capabilities(int handle) {
    return using((arena) {
      final out = arena<Pointer<Utf8>>();
      _check(_capabilities(handle, out));
      try {
        return jsonDecode(out.value.toDartString()) as Map<String, Object?>;
      } finally {
        _stringFree(out.value);
      }
    });
  }

  /// A whole read through ggtts_render_opts with a render document (null: the load's render defaults).
  Pcm render(int handle, String text, [Map<String, Object?>? options]) {
    return using((arena) {
      final t = text.toNativeUtf8(allocator: arena);
      final doc = options == null
          ? nullptr.cast<Utf8>()
          : jsonEncode(options).toNativeUtf8(allocator: arena);
      final pcm = arena<Pointer<Float>>();
      final len = arena<Size>();
      final rate = arena<Uint32>();
      _check(_renderOpts(handle, t, doc, nullptr, nullptr, pcm, len, rate));
      try {
        return Pcm(
          Float32List.fromList(pcm.value.asTypedList(len.value)),
          rate.value,
        );
      } finally {
        _pcmFree(pcm.value, len.value);
      }
    });
  }

  /// Render on this isolate's thread. Each piece owns a copy of its samples.
  /// Return false from [onPiece] to stop; the engine reports GGTTS_ERR_STOPPED.
  /// The native engine must invoke the callback synchronously on this thread.
  void renderStream(
    int handle,
    String text,
    Map<String, Object?>? options,
    bool Function(Pcm) onPiece, {
    int? cancellationToken,
    void Function(String jsonLine)? onTiming,
    ReadProgressCallback? onProgress,
  }) {
    if (onTiming != null && cancellationToken == null) {
      throw ArgumentError('timing capture requires a cancellation token');
    }
    Object? callbackError;
    StackTrace? callbackStack;
    final callback = NativeCallable<_PieceC>.isolateLocal((
      Pointer<Void> user,
      Pointer<Float> samples,
      int len,
      int rate,
    ) {
      try {
        if (rate == 0 || len > 0x7fffffff || (samples == nullptr && len != 0)) {
          throw StateError(
            'invalid native PCM piece (length $len, rate $rate)',
          );
        }
        final copy = len == 0
            ? Float32List(0)
            : Float32List.fromList(samples.asTypedList(len));
        return onPiece(Pcm(copy, rate)) ? 0 : 1;
      } catch (e, stack) {
        callbackError = e;
        callbackStack = stack;
        return 1;
      }
    }, exceptionalReturn: 1);
    final progressCallback = onProgress == null || !supportsReadProgress
        ? null
        : NativeCallable<_ProgressEventC>.isolateLocal((
            Pointer<Void> user,
            int kind,
            int indexOrCount,
            int value,
            int rate,
          ) {
            try {
              onProgress(kind, indexOrCount, value, rate);
            } catch (_) {
              // A progress display cannot veto audio.
            }
          });
    final timingCallback = onTiming == null
        ? null
        : NativeCallable<_TimingEventC>.isolateLocal((
            Pointer<Void> user,
            Pointer<Utf8> event,
          ) {
            try {
              if (event == nullptr) throw StateError('null timing event');
              onTiming(event.toDartString());
              return 0;
            } catch (_) {
              // Diagnostics are observational: a UI/report callback failure
              // must not turn an otherwise valid render into cancellation.
              return 0;
            }
          }, exceptionalReturn: 1);
    try {
      using((arena) {
        final t = text.toNativeUtf8(allocator: arena);
        final doc = options == null
            ? nullptr.cast<Utf8>()
            : jsonEncode(options).toNativeUtf8(allocator: arena);
        final int rc;
        if (progressCallback != null) {
          final render = _lib
              .lookupFunction<_ProgressRenderC, _ProgressRenderD>(
                'ggtts_render_opts_progress_cancellable',
              );
          rc = render(
            handle,
            t,
            doc,
            cancellationToken ?? 0,
            timingCallback?.nativeFunction ?? nullptr,
            nullptr,
            callback.nativeFunction,
            nullptr,
            progressCallback.nativeFunction,
            nullptr,
          );
        } else if (timingCallback != null) {
          if (_abiVersion() < 20) {
            throw UnsupportedError('Read timing requires native ABI 20.');
          }
          final render = _lib.lookupFunction<_TimingRenderC, _TimingRenderD>(
            'ggtts_render_opts_timing_cancellable',
          );
          rc = render(
            handle,
            t,
            doc,
            cancellationToken!,
            timingCallback.nativeFunction,
            nullptr,
            callback.nativeFunction,
            nullptr,
          );
        } else if (cancellationToken == null) {
          rc = _renderOpts(
            handle,
            t,
            doc,
            callback.nativeFunction,
            nullptr,
            nullptr,
            nullptr,
            nullptr,
          );
        } else {
          if (_abiVersion() < 6) {
            throw UnsupportedError('Native cancellation requires ABI 6.');
          }
          final render = _lib.lookupFunction<_CancelRenderC, _CancelRenderD>(
            'ggtts_render_opts_cancellable',
          );
          rc = render(
            handle,
            t,
            doc,
            cancellationToken,
            callback.nativeFunction,
            nullptr,
          );
        }
        if (callbackError != null) {
          Error.throwWithStackTrace(callbackError!, callbackStack!);
        }
        _check(rc);
      });
    } finally {
      callback.close();
      timingCallback?.close();
      progressCallback?.close();
    }
  }

  /// Evidence belongs to kept chunks and is provisional until the call succeeds.
  /// Frame streaming cannot supply kept-chunk evidence and is refused by the engine.
  void renderEvidence(
    int handle,
    String text,
    Map<String, Object?>? options,
    bool Function(EvidencePiece) onPiece, {
    int? cancellationToken,
  }) {
    if (_abiVersion() < 9) {
      throw UnsupportedError(
        'Cancellable stream evidence requires native ABI 9.',
      );
    }
    Object? callbackError;
    StackTrace? callbackStack;
    final callback = NativeCallable<_EvidenceCallbackC>.isolateLocal((
      Pointer<Void> _,
      Pointer<_NativeEvidence> pointer,
    ) {
      try {
        if (pointer == nullptr) throw StateError('null evidence');
        final p = pointer.ref;
        if (p.rate == 0 ||
            p.len > 0x7fffffff ||
            p.textLen > 0x7fffffff ||
            (p.samples == nullptr && p.len != 0) ||
            (p.text == nullptr && p.textLen != 0) ||
            p.speechEnd < p.start ||
            p.speechEnd - p.start > p.len) {
          throw StateError('invalid native stream evidence');
        }
        final copiedText = p.textLen == 0
            ? ''
            : utf8.decode(p.text.asTypedList(p.textLen));
        final copiedSamples = p.len == 0
            ? Float32List(0)
            : Float32List.fromList(p.samples.asTypedList(p.len));
        return onPiece(
              EvidencePiece(
                chunk: p.chunk,
                text: copiedText,
                start: p.start,
                speechEnd: p.speechEnd,
                pcm: Pcm(copiedSamples, p.rate),
              ),
            )
            ? 0
            : 1;
      } catch (error, stack) {
        callbackError = error;
        callbackStack = stack;
        return 1;
      }
    }, exceptionalReturn: 1);
    try {
      using((arena) {
        final t = text.toNativeUtf8(allocator: arena);
        final doc = options == null
            ? nullptr.cast<Utf8>()
            : jsonEncode(options).toNativeUtf8(allocator: arena);
        final rc = cancellationToken == null
            ? _lib.lookupFunction<_EvidenceRenderC, _EvidenceRenderD>(
                'ggtts_render_document_evidence',
              )(handle, t, doc, callback.nativeFunction, nullptr)
            : _lib.lookupFunction<_EvidenceCancelC, _EvidenceCancelD>(
                'ggtts_render_document_evidence_cancellable',
              )(
                handle,
                t,
                doc,
                cancellationToken,
                callback.nativeFunction,
                nullptr,
              );
        if (callbackError != null) {
          Error.throwWithStackTrace(callbackError!, callbackStack!);
        }
        _check(rc);
      });
    } finally {
      callback.close();
    }
  }

  _BoundaryRenderD? get _boundaryRender {
    if (_abiVersion() < 9) return null;
    try {
      return _lib.lookupFunction<_BoundaryRenderC, _BoundaryRenderD>(
        'ggtts_render_opts_boundaries_cancellable',
      );
    } on ArgumentError {
      return null;
    }
  }

  bool get supportsBoundaryEvents => _boundaryRender != null;

  _AdaptiveBoundaryRenderD? get _adaptiveBoundaryRender {
    if (_abiVersion() < 15) return null;
    try {
      return _lib
          .lookupFunction<_AdaptiveBoundaryRenderC, _AdaptiveBoundaryRenderD>(
            'ggtts_render_opts_adaptive_cancellable',
          );
    } on ArgumentError {
      return null;
    }
  }

  bool get supportsAdaptivePlanning => _adaptiveBoundaryRender != null;

  /// Calls the optional raw ABI-9 stream synchronously on this isolate.
  void renderBoundaryStream(
    int handle,
    String text,
    Map<String, Object?>? options,
    bool Function(Pcm, bool provisional) onPiece,
    bool Function(PlannedAudioBoundary) onBoundary, {
    required int cancellationToken,
    int? adaptiveClock,
    int? openingCeiling,
    void Function(int frames, int? rate)? onEventEntry,
    void Function()? onEventExit,
  }) {
    final render = _boundaryRender;
    if (render == null) {
      throw UnsupportedError('Native boundary events require ABI 9.');
    }
    final adaptiveRender = adaptiveClock == null
        ? null
        : _adaptiveBoundaryRender;
    if (adaptiveClock != null &&
        (adaptiveRender == null ||
            openingCeiling == null ||
            openingCeiling < 0 ||
            (openingCeiling == 0 && _abiVersion() < 19))) {
      throw UnsupportedError(
        'Native adaptive planning requires ABI 15 and a valid opening ceiling.',
      );
    }
    if (adaptiveClock == null && openingCeiling != null) {
      throw ArgumentError('An opening ceiling requires an adaptive clock.');
    }
    Object? callbackError;
    StackTrace? callbackStack;
    var expectedChunk = 0;
    var expectedEnd = 0;
    var expectedChunkStart = 0;
    int? expectedRate;
    String? expectedText;
    var ended = false;
    final callback = NativeCallable<_BoundaryCallbackC>.isolateLocal((
      Pointer<Void> user,
      Pointer<_NativeBoundaryEvent> ptr,
    ) {
      try {
        if (ptr == nullptr || ended) {
          throw StateError('Invalid native boundary event.');
        }
        final e = ptr.ref;
        if ((e.kind != 0 && e.kind != 1) || e.len > 0x7fffffff) {
          throw StateError('Invalid native boundary event.');
        }
        if (e.chunk != expectedChunk ||
            e.textLen > 1048576 ||
            (e.text == nullptr && e.textLen != 0)) {
          throw StateError('Invalid native chunk identity.');
        }
        if (e.kind == 0) {
          if (e.start != expectedEnd ||
              e.rate == 0 ||
              (expectedRate != null && e.rate != expectedRate) ||
              (e.samples == nullptr && e.len != 0) ||
              e.flags & ~1 != 0) {
            throw StateError('Invalid native boundary PCM.');
          }
        } else if (e.start != expectedEnd ||
            e.len != 0 ||
            e.samples != nullptr ||
            e.rate != 0 ||
            e.flags & ~knownCompletionFlags(_abiVersion()) != 0) {
          throw StateError('Invalid native chunk completion.');
        }
        // Cheap structural validation precedes the timing hook; text and PCM
        // copies and consumer backpressure are outside active generation.
        onEventEntry?.call(
          e.kind == 0 ? e.len : 0,
          e.kind == 0 ? e.rate : null,
        );
        final chunkText = e.textLen == 0
            ? ''
            : utf8.decode(e.text.asTypedList(e.textLen));
        expectedText ??= chunkText;
        if (chunkText.isEmpty || chunkText != expectedText) {
          throw StateError('Native chunk text changed during delivery.');
        }
        if (e.kind == 0) {
          final samples = e.len == 0
              ? Float32List(0)
              : Float32List.fromList(e.samples.asTypedList(e.len));
          expectedRate ??= e.rate;
          expectedEnd += e.len;
          final accepted = onPiece(Pcm(samples, e.rate), e.flags & 1 != 0);
          if (accepted) onEventExit?.call();
          return accepted ? 0 : 1;
        }
        final speechEnd = _abiVersion() >= 19 ? e.speechEnd : null;
        if (speechEnd != null &&
            (speechEnd < expectedChunkStart || speechEnd > expectedEnd)) {
          throw StateError('Invalid native speech boundary.');
        }
        final marker = PlannedAudioBoundary(
          e.chunk,
          chunkText,
          e.start,
          sentenceEnd: e.flags & 2 != 0,
          paragraphEnd: e.flags & 4 != 0,
          inputEnd: e.flags & 8 != 0,
          speechEnd: speechEnd,
          notSpoken: completionNotSpoken(e.flags),
        );
        expectedChunkStart = expectedEnd;
        expectedChunk++;
        expectedText = null;
        ended = marker.inputEnd;
        final accepted = onBoundary(marker);
        if (accepted) onEventExit?.call();
        return accepted ? 0 : 1;
      } catch (error, stack) {
        callbackError = error;
        callbackStack = stack;
        return 1;
      }
    }, exceptionalReturn: 1);
    try {
      using((arena) {
        final t = text.toNativeUtf8(allocator: arena);
        final doc = options == null
            ? nullptr.cast<Utf8>()
            : jsonEncode(options).toNativeUtf8(allocator: arena);
        final rc = adaptiveRender == null
            ? render(
                handle,
                t,
                doc,
                cancellationToken,
                callback.nativeFunction,
                nullptr,
              )
            : adaptiveRender(
                handle,
                t,
                doc,
                cancellationToken,
                adaptiveClock!,
                openingCeiling!,
                callback.nativeFunction,
                nullptr,
              );
        if (callbackError != null) {
          Error.throwWithStackTrace(callbackError!, callbackStack!);
        }
        _check(rc);
        if (!ended) {
          throw StateError(
            'Native boundary stream ended without input completion.',
          );
        }
      });
    } finally {
      callback.close();
    }
  }

  /// Render an EPUB into resumable chapter files without playback pacing.
  /// Call on a worker isolate; Stop must signal [cancellationToken] separately.
  void renderBookOffline(
    int handle,
    String epubPath,
    String outputDirectory,
    Map<String, Object?>? options, {
    required int cancellationToken,
  }) {
    if (_abiVersion() < 16) {
      throw UnsupportedError('Offline book rendering requires native ABI 16.');
    }
    late final _BookOfflineD render;
    try {
      render = _lib.lookupFunction<_BookOfflineC, _BookOfflineD>(
        'ggtts_book_render_offline_cancellable',
      );
    } on ArgumentError {
      throw UnsupportedError('Offline book rendering is unavailable.');
    }
    using((arena) {
      final input = epubPath.toNativeUtf8(allocator: arena);
      final output = outputDirectory.toNativeUtf8(allocator: arena);
      final doc = options == null
          ? nullptr.cast<Utf8>()
          : jsonEncode(options).toNativeUtf8(allocator: arena);
      _check(render(handle, input, output, doc, cancellationToken));
    });
  }

  /// Publish a completed offline render as a new lossless book file.
  /// Existing destination files are never replaced.
  void exportBookOffline(
    String workDirectory,
    String outputPath, {
    required int cancellationToken,
  }) {
    if (_abiVersion() < 17) {
      throw UnsupportedError('Offline book export requires native ABI 17.');
    }
    late final _BookExportD export;
    try {
      export = _lib.lookupFunction<_BookExportC, _BookExportD>(
        'ggtts_book_export_cancellable',
      );
    } on ArgumentError {
      throw UnsupportedError('Offline book export is unavailable.');
    }
    using((arena) {
      final work = workDirectory.toNativeUtf8(allocator: arena);
      final output = outputPath.toNativeUtf8(allocator: arena);
      _check(export(work, output, cancellationToken));
    });
  }

  void free(int handle) => _check(_free(handle));
}

/// 16-bit PCM WAV bytes of a read, for a player that takes a file.
Uint8List wavBytes(Pcm pcm) {
  final n = pcm.samples.length;
  final b = ByteData(44 + n * 2);
  void ascii(int at, String s) {
    for (var i = 0; i < s.length; i++) {
      b.setUint8(at + i, s.codeUnitAt(i));
    }
  }

  ascii(0, 'RIFF');
  b.setUint32(4, 36 + n * 2, Endian.little);
  ascii(8, 'WAVE');
  ascii(12, 'fmt ');
  b.setUint32(16, 16, Endian.little);
  b.setUint16(20, 1, Endian.little);
  b.setUint16(22, 1, Endian.little);
  b.setUint32(24, pcm.rate, Endian.little);
  b.setUint32(28, pcm.rate * 2, Endian.little);
  b.setUint16(32, 2, Endian.little);
  b.setUint16(34, 16, Endian.little);
  ascii(36, 'data');
  b.setUint32(40, n * 2, Endian.little);
  for (var i = 0; i < n; i++) {
    final s = (pcm.samples[i].clamp(-1.0, 1.0) * 32767).round();
    b.setInt16(44 + i * 2, s, Endian.little);
  }
  return b.buffer.asUint8List();
}

/// The loaded library's build (ggtts_version), or null when the library
/// cannot be opened or predates ABI 14 (#843).
String? libraryBuildNative({String? library}) {
  try {
    return Ggtts(library == null ? openGgtts() : DynamicLibrary.open(library))
        .libraryBuild();
  } catch (_) {
    return null;
  }
}

/// The app's device setup (#830): ggtts_configure on a worker isolate, in the
/// app's own library, or in `library` when a test names a built one.
Future<Map<String, Object?>> configureNative(
  Map<String, Object?> document, {
  String? library,
}) => Isolate.run(
  () =>
      Ggtts(library == null ? openGgtts() : DynamicLibrary.open(library))
          .configure(document),
);
