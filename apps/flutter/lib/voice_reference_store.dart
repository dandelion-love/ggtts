import 'dart:async';
import 'dart:convert';
import 'dart:io';
import 'dart:math' as math;
import 'dart:typed_data';

import 'package:audioplayers/audioplayers.dart';
import 'package:file_selector/file_selector.dart';
import 'package:path_provider/path_provider.dart';
import 'package:record/record.dart';

import 'flac.dart';

class VoiceSample {
  final String path;
  final Duration length;
  const VoiceSample(this.path, this.length);
}

class VoiceReference {
  final String name, transcript;
  final VoiceSample sample;
  const VoiceReference(this.name, this.transcript, this.sample);
}

class VoiceStore {
  final Directory root;
  VoiceStore(this.root);
  static Future<VoiceStore> open() async {
    final dir = await getApplicationSupportDirectory();
    return VoiceStore(
      await Directory('${dir.path}/voice_references').create(recursive: true),
    );
  }

  Future<List<VoiceReference>> list() async {
    final records = <VoiceReference>[];
    await for (final folder in root.list(followLinks: false)) {
      if (folder is! Directory || folder.path.endsWith('.tmp')) continue;
      try {
        final info = jsonDecode(
          await File('${folder.path}/reference.json').readAsString(),
        );
        final file = File('${folder.path}/audio.${info["format"]}');
        if (await file.exists()) {
          records.add(
            VoiceReference(
              info['name'],
              info['transcript'],
              VoiceSample(file.path, Duration(milliseconds: info['ms'])),
            ),
          );
        }
      } on FileSystemException {
        continue;
      } on FormatException {
        continue;
      }
    }
    return records..sort((a, b) => a.name.compareTo(b.name));
  }

  Future<void> save(VoiceReference p) async {
    final dir = '${root.path}/${DateTime.now().microsecondsSinceEpoch}';
    final temp = await Directory('$dir.tmp').create();
    try {
      final ext = p.sample.path.split('.').last.toLowerCase();
      await File(p.sample.path).copy('${temp.path}/audio.$ext');
      await File('${temp.path}/reference.json').writeAsString(
        jsonEncode({
          'name': p.name,
          'transcript': p.transcript,
          'format': ext,
          'ms': p.sample.length.inMilliseconds,
        }),
        flush: true,
      );
      await temp.rename(dir);
    } catch (_) {
      await temp.delete(recursive: true);
      rethrow;
    }
  }

  Future<void> remove(VoiceReference p) async {
    final dir = File(p.sample.path).parent;
    if (dir.parent.path != root.path) throw StateError('Outside voice library');
    await dir.delete(recursive: true);
  }
}

/// Whether the loaded engine needs what is said in a reference clip: its
/// capability statement's `reference.transcript`. Only an engine that states
/// `optional` does not; no engine, or one that states nothing, does.
bool referenceNeedsTranscript(Map<String, Object?>? caps) {
  final reference = caps?['reference'];
  return !(reference is Map && reference['transcript'] == 'optional');
}

/// The engine family that clones from a saved reference, when the loaded
/// engine declares that it does: `capabilities.family`, else null.
String? referenceFamilyOf(Map<String, Object?>? caps) {
  final family = caps?['family'];
  return caps?['reference'] is Map && family is String && family.isNotEmpty
      ? family
      : null;
}

/// The file an engine that clones from the clip itself is given as
/// `load.voice`: a record beside the saved clip naming it and, when the
/// reference has one, its transcript. Such an engine reads WAV and FLAC. The
/// record is named for its clip (`<clip>.voice.json`), so two references
/// saved in one folder each keep their own.
Future<String> writeClipVoiceRecord(VoiceReference item) async {
  final clip = File(item.sample.path);
  final name = clip.uri.pathSegments.last;
  final ext = name.split('.').last.toLowerCase();
  if (ext != 'wav' && ext != 'flac') throw const FormatException('format');
  final record = File('${clip.parent.path}/$name.voice.json');
  final transcript = item.transcript.trim();
  final temp = File('${record.path}.tmp');
  await temp.writeAsString(
    jsonEncode({
      'format': 'ggtts-voxcpm-voice-v1',
      'clip': name,
      if (transcript.isNotEmpty) 'transcript': transcript,
    }),
    flush: true,
  );
  await temp.rename(record.path);
  return record.path;
}

/// The rate a reference clip is recorded at when no loaded engine states one:
/// Qwen3-TTS's, which every reference saved before engines stated a rate was
/// recorded at.
const defaultReferenceRate = 24000;

/// The rate the loaded engine reads a reference clip at: its capability
/// statement's `reference.sample_rate`. An engine that states none, or no
/// engine, gives [defaultReferenceRate].
int referenceRateOf(Map<String, Object?>? caps) {
  final reference = caps?['reference'];
  final rate = reference is Map ? reference['sample_rate'] : null;
  return rate is int && rate >= 8000 && rate <= 192000
      ? rate
      : defaultReferenceRate;
}

class ReferenceAudio {
  ReferenceAudio({this.sampleRate = defaultReferenceRate});

  /// The rate a new recording is made at ([referenceRateOf]). A saved clip
  /// keeps the rate it was recorded at; whoever prepares it brings it to the
  /// engine's.
  final int sampleRate;
  AudioRecorder? _mic;
  AudioPlayer? _audio;
  Directory? _tmp;
  AudioPlayer get player => _audio ??= AudioPlayer();
  Future<Directory> _work() async =>
      _tmp ??= await (await getTemporaryDirectory()).createTemp('voice-');

  /// Times a recording. A story has one that a test's own time moves.
  Stopwatch stopwatch() => Stopwatch();

  Future<bool> start() async {
    final mic = _mic ??= AudioRecorder();
    if (!await mic.hasPermission()) return false;
    final dir = await _work();
    await mic.start(
      RecordConfig(
        encoder: AudioEncoder.wav,
        sampleRate: sampleRate,
        numChannels: 1,
      ),
      path: '${dir.path}/take-${DateTime.now().microsecondsSinceEpoch}.wav',
    );
    return true;
  }

  Future<VoiceSample> stop() async => _prepare((await _mic!.stop())!);
  Future<VoiceSample?> pick() async {
    final f = await openFile(
      acceptedTypeGroups: [
        const XTypeGroup(
          label: 'Voice recording',
          mimeTypes: ['audio/*'],
          extensions: ['wav', 'm4a', 'flac', 'mp3'],
        ),
      ],
    );
    if (f == null) return null;
    final ext = f.name.split('.').last.toLowerCase();
    if (!['wav', 'm4a', 'flac', 'mp3'].contains(ext)) {
      throw const FormatException('format');
    }
    if (await f.length() > 32 * 1024 * 1024) {
      throw const FormatException('size');
    }
    final dir = await _work();
    final path =
        '${dir.path}/import-${DateTime.now().microsecondsSinceEpoch}.$ext';
    await f.saveTo(path);
    return _prepare(path);
  }

  Future<VoiceSample> _prepare(String path) async => VoiceSample(
    path,
    await clipLength(path, () async {
      await player.setSourceDeviceFile(path);
      return player.getDuration();
    }),
  );

  Future<void> play(VoiceSample s, void Function() done) async {
    await _complete?.cancel();
    _complete = player.onPlayerComplete.listen((_) {
      done();
    });
    try {
      await player.play(DeviceFileSource(s.path));
    } catch (_) {
      // The clip is saved whatever the phone's player makes of it (#1257).
      await _complete?.cancel();
      throw const FormatException('preview');
    }
  }

  StreamSubscription<void>? _complete;
  Future<void> silence() async {
    await _complete?.cancel();
    await _audio?.stop();
  }

  Future<void> close() async {
    await _complete?.cancel();
    await _mic?.dispose();
    await _audio?.dispose();
    if (_tmp != null && await _tmp!.exists()) {
      await _tmp!.delete(recursive: true);
    }
  }
}

/// The length of a reference clip (#1257). A WAV or FLAC clip is measured
/// from its own header, so a clip the phone's media player refuses (Android's
/// MediaPlayer rejects some valid FLAC) still imports: the engine reads it. A
/// WAV or FLAC whose header is missing or cut short is refused as
/// `invalid:wav` or `invalid:flac`. Other formats are measured by [viaPlayer].
Future<Duration> clipLength(
  String path,
  Future<Duration?> Function() viaPlayer,
) async {
  final ext = path.split('.').last.toLowerCase();
  final Duration? length;
  if (ext == 'wav' || ext == 'flac') {
    length = ext == 'wav'
        ? await readWavDuration(File(path))
        : await readFlacDuration(File(path));
    if (length == null || length.inMilliseconds <= 0) {
      throw FormatException('invalid:$ext');
    }
    return length;
  }
  length = await viaPlayer();
  if (length == null || length.inMilliseconds <= 0) {
    throw const FormatException('invalid');
  }
  return length;
}

/// The duration a PCM WAV declares: its `data` chunk's size over the `fmt `
/// chunk's byte rate, counting only the data present. Null when the header
/// is not RIFF/WAVE, the `fmt ` or `data` chunk is missing, or no data
/// follows.
Future<Duration?> readWavDuration(File file) async {
  try {
    final bytes = await file.readAsBytes();
    if (bytes.length < 12) return null;
    final data = ByteData.sublistView(bytes);
    String tag(int at) => String.fromCharCodes(bytes.sublist(at, at + 4));
    if (tag(0) != 'RIFF' || tag(8) != 'WAVE') return null;
    int? byteRate;
    var at = 12;
    while (at + 8 <= bytes.length) {
      final id = tag(at);
      final size = data.getUint32(at + 4, Endian.little);
      final body = at + 8;
      if (id == 'fmt ' && size >= 16 && body + 16 <= bytes.length) {
        byteRate = data.getUint32(body + 8, Endian.little);
      } else if (id == 'data') {
        if (byteRate == null || byteRate == 0) return null;
        // A recorder that streams may leave the size unset (0xFFFFFFFF):
        // count the samples that are there.
        final present = math.min(size, bytes.length - body);
        if (present <= 0) return null;
        return Duration(
          microseconds: present * Duration.microsecondsPerSecond ~/ byteRate,
        );
      }
      at = body + size + (size & 1);
    }
    return null;
  } on FileSystemException {
    return null;
  }
}
