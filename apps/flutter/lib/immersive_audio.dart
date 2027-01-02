import 'dart:io';
import 'dart:isolate';
import 'dart:typed_data';

import 'flac.dart';
import 'ggtts.dart';
import 'immersive_director.dart';
import 'saved_reads.dart';

typedef Part = ({String text, String voice, int pause});

List<Part> plan(List<Cue> cues, Map decisions, Map voices, String fallback) {
  return [
    for (final cue in cues)
      (
        text: cue.text,
        voice:
            voices[decisions['${cue.start}']?['role'] ?? narrator] as String? ??
            fallback,
        pause: decisions['${cue.start}']?['pause'] as int? ?? 0,
      ),
  ];
}

// One TTS handle at a time. Close the scorer before entering this isolate.
Future<String> synthesize(
  List<Part> parts,
  Map<String, Object?> document,
  String root,
  bool generated,
  bool preview,
  String cancel,
) => Isolate.run(() async {
  if (parts.map((p) => p.voice).join(',') != 'hk_voice_777,hk_voice_343,hk_voice_777') {
    throw StateError('Incorrect voice routing');
  }
  final api = Ggtts(openGgtts());
  final library = SavedReads(Directory(root));
  final temp = File('$root/.immersive-preview.flac');
  await library.root.create(recursive: true);
  final stage = preview
      ? null
      : await library.begin(
          text: parts.map((e) => e.text).join(),
          options: {'immersive': true, 'language': 'yue'},
        );
  final writer = preview ? FlacWriter(temp) : null;
  void append(Pcm pcm) {
    if (stage != null) {
      stage.append(pcm);
    } else {
      writer!.append(pcm);
    }
  }

  int? handle;
  String? current;
  final flag = File(cancel);
  try {
    for (final part in parts) {
      if (flag.existsSync()) throw StateError('Cancelled');
      if (part.text.trim().isEmpty) continue;
      if (handle == null || (!generated && part.voice != current)) {
        final old = handle;
        handle = null;
        if (old != null) api.free(old);
        final load = document['load'] as Map;
        load['threads'] = 2;
        load.remove('speaker');
        if (!generated && part.voice.isNotEmpty) load['speaker'] = part.voice;
        handle = api.load(document);
        current = part.voice;
      }
      int rate = 0, frames = 0;
      api.renderStream(
        handle,
        part.text,
        generated
            ? {
                'render': {'seed_salt': part.voice.split(' ').last},
              }
            : null,
        (pcm) {
          rate = pcm.rate;
          frames += pcm.samples.length;
          append(pcm);
          return !flag.existsSync();
        },
      );
      if (flag.existsSync()) throw StateError('Cancelled');
      print('WUXIA speaker=$current frames=$frames rate=$rate');
      if (frames == 0) throw StateError('Empty dialogue');
      if (rate == 0) throw StateError('No audio returned');
      if (part.pause > 0) {
        append(Pcm(Float32List(rate * part.pause ~/ 1000), rate));
      }
    }
    if (stage != null) return (await library.publish(stage.finish())).audioPath;
    writer!.finish();
    return temp.path;
  } catch (_) {
    await stage?.discard();
    rethrow;
  } finally {
    writer?.close();
    if (handle != null) api.free(handle);
  }
});
