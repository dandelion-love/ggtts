import 'dart:convert';
import 'dart:io';
import 'dart:isolate';

import 'package:crypto/crypto.dart';
import 'package:flutter/services.dart';

import 'saved_reads.dart';
import 'shared_feedback_mapping.dart';

/// The read's audio does not fit the feedback page.
class ReadTooLongForFeedback implements Exception {
  const ReadTooLongForFeedback();
}

/// Feedback on a read made on this phone (#1546): the shared feedback page,
/// offline, with the read's own text and audio. The result stays beside the
/// audio until the person shares it or deletes the read.
class ReadFeedback {
  const ReadFeedback([this.host = const MethodChannel('ggtts/shared_feedback')]);
  final MethodChannel host;

  static ReadFeedback? get platform =>
      Platform.isAndroid ? const ReadFeedback() : null;

  /// What the page's host takes (`MainActivity`), less room for the rest of
  /// the input. The audio is not compressed, so this is about four minutes.
  static const _maxInput = 15900000;

  static File fileOf(SavedRead read) => File(
    '${File(read.audioPath).parent.path}${Platform.pathSeparator}feedback.json',
  );

  /// Opens the page, which shows what was marked before. Answers whether the
  /// person submitted it, so that it is saved; a page that is only closed
  /// keeps its draft.
  Future<bool> open(SavedRead read) async {
    final (:input, :binding, :audioSha256) = await _prepare(read);
    final answer = await host.invokeMethod<String>('open', {
      'input': input,
      'digest': binding.inputSha256,
    });
    if (answer == null) return false;
    final result = jsonDecode(answer);
    // Refuses a result for another text or other audio.
    final marks = mapSharedFeedback(binding, result).single;
    final file = fileOf(read);
    final temporary = File('${file.path}.tmp');
    await temporary.writeAsString(
      const JsonEncoder.withIndent('  ').convert({
        'format': 'ggtts-read-feedback/1',
        'text': read.text,
        'audio_sha256': audioSha256,
        'saved_at': DateTime.now().toUtc().toIso8601String(),
        'verdict': marks['verdict'],
        // Offsets into the text, in Unicode characters.
        'marks': marks['marks'],
        'result': result,
      }),
      flush: true,
    );
    await temporary.rename(file.path);
    return true;
  }

  static Future<({String input, FeedbackBinding binding, String audioSha256})>
  _prepare(SavedRead read) async {
    final id = read.id, text = read.text, path = read.audioPath;
    if (await File(path).length() * 4 ~/ 3 + text.length * 12 > _maxInput) {
      throw const ReadTooLongForFeedback();
    }
    // Off the UI isolate: it goes through all of the audio.
    return Isolate.run(() {
      final audio = File(path).readAsBytesSync();
      final digest = sha256.convert(audio).toString();
      final canonical = canonicalFeedbackInput({
        'format': 'ggtts-feedback-input/1',
        // The same page each time, so its draft is found again.
        'id': 'read-$id',
        'items': [
          {
            'id': 'clip',
            'text': text,
            'audio': 'data:audio/flac;base64,${base64Encode(audio)}',
          },
        ],
      });
      return (
        input: utf8.decode(canonical),
        binding: FeedbackBinding.fromCanonicalInput(canonical, {
          'clip': FeedbackClip(id, text, digest),
        }),
        audioSha256: digest,
      );
    });
  }
}
