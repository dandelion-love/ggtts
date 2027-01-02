import 'dart:convert';
import 'dart:ffi';
import 'dart:io';
import 'dart:isolate';

import 'package:crypto/crypto.dart';
import 'package:ffi/ffi.dart';
import 'package:flutter/services.dart';

const narrator = 'Narrator';
const unknown = 'Unknown';
const scenes = [unknown, 'Tavern', 'Outdoors', 'Hall', 'Chamber'];
const demo = '原來過客就係小雲。過客行入茶樓問：「有冇位？」佢又話：「要兩個位。」阿海笑道：「上樓啦！」';
const digest =
    '27e187634f07fe636f8bb9795f266bc89f40919d4e615bb3bdf5e3def57d1618';

class Cue {
  const Cue(this.start, this.text, this.dialogue);
  final int start;
  final String text;
  final bool dialogue;
}

List<Cue> splitCues(String text) {
  final result = <Cue>[];
  var start = 0;
  for (final m in RegExp('「[^「」]+」|“[^“”]+”').allMatches(text)) {
    if (start < m.start) {
      result.add(Cue(start, text.substring(start, m.start), false));
    }
    result.add(Cue(m.start, m[0]!, true));
    start = m.end;
  }
  if (start < text.length) result.add(Cue(start, text.substring(start), false));
  return result;
}

typedef Evidence = ({String label, double score});
typedef Proposal = ({Evidence speaker, Evidence scene});
Evidence decodeChoice(Map row, List<String> options) {
  final p = row['probabilities']['answer'];
  final values = List.generate(
    options.length + 1,
    (i) => (p['$i'] as num).toDouble(),
  );
  final k = int.parse(row['decision']['answer'].toString());
  if (values.any((v) => !v.isFinite || v < 0 || v > 1 || v > values[k]) ||
      (values.reduce((a, b) => a + b) - 1).abs() > 0.0001) {
    throw const FormatException('Invalid director scores');
  }
  return (
    label: k == options.length || values[k] < .75 ? unknown : options[k],
    score: values[k],
  );
}

// Use only evidence available before the quote, including earlier chapters.
String? attributed(String prefix, List<String> cast, String? last) {
  final tail = prefix.substring(prefix.length > 80 ? prefix.length - 80 : 0);
  if (RegExp(r'佢又(?:話|道)[：:，\s]*$').hasMatch(tail)) return last;
  final aliases = {for (final name in cast) name: name};
  for (final m in RegExp(
    r'(?:原來|其實)([一-鿿]{1,6}?)(?:就係|就是|即係)([一-鿿]{1,6})(?=[，。！、\s])',
  ).allMatches(prefix)) {
    if (cast.contains(m[2])) aliases[m[1]!] = m[2]!;
  }
  final matches = aliases.keys
      .where(
        (n) => RegExp(
          '${RegExp.escape(n)}(?:行入[一-鿿]{1,5}?)?(?:笑道|問|話|說|道|喝道)[：:，\\s]*\$',
        ).hasMatch(tail),
      )
      .toList();
  return matches.length == 1 ? aliases[matches.single] : null;
}

Future<String> prepareDirector(Directory dir) async {
  final f = File('${dir.path}/director-$digest.gguf');
  Future<bool> valid(File file) async =>
      await file.exists() &&
      (await sha256.bind(file.openRead()).first).toString() == digest;
  if (!await valid(f)) {
    final tmp = File('${f.path}.tmp');
    final out = await tmp.open(mode: FileMode.write);
    try {
      for (var i = 0; i < 25; i++) {
        final bytes = await rootBundle.load('assets/immersive/d1-$i');
        await out.writeFrom(Uint8List.sublistView(bytes));
      }
    } finally {
      await out.close();
    }
    if (!await valid(tmp)) throw StateError('Director checksum failed');
    await tmp.rename(f.path);
  }
  return f.path;
}

Future<Proposal> direct(
  String model,
  String context,
  String target,
  List<String> cast,
) => Isolate.run(
  () => using((arena) {
    final lib = DynamicLibrary.open('libggtts_director.so');
    final open = lib
        .lookupFunction<
          Pointer<Void> Function(Pointer<Utf8>),
          Pointer<Void> Function(Pointer<Utf8>)
        >('director_open');
    final choose = lib
        .lookupFunction<
          Pointer<Utf8> Function(Pointer<Void>, Pointer<Utf8>),
          Pointer<Utf8> Function(Pointer<Void>, Pointer<Utf8>)
        >('director_choice');
    final close = lib
        .lookupFunction<
          Void Function(Pointer<Void>),
          void Function(Pointer<Void>)
        >('director_close');
    final session = open(model.toNativeUtf8(allocator: arena));
    if (session == nullptr) throw StateError('Could not load d1');
    Evidence axis(
      String instruction,
      List<String> options,
      List<String> labels,
    ) {
      final prompt = jsonEncode({
        'context': context,
        'target': target,
        'instruction': instruction,
        'options': options,
      });
      final result = choose(session, prompt.toNativeUtf8(allocator: arena));
      if (result == nullptr) {
        throw StateError(
          'Director could not score this line. Assign it manually.',
        );
      }
      return decodeChoice(jsonDecode(result.toDartString()), labels);
    }

    try {
      return (
        speaker: axis('Who speaks the target line?', [
          ...cast,
          'unknown or another speaker',
        ], cast),
        scene: axis('Where is the speaker now?', const [
          'busy restaurant or tavern',
          'outdoors in nature',
          'formal assembly hall',
          'enclosed underground or private chamber',
          'none of these places or insufficient evidence',
        ], scenes.sublist(1)),
      );
    } finally {
      close(session);
    }
  }),
);
