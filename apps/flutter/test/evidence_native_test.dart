import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/ggtts.dart';
import 'package:ggtts_app/evidence_text_alignment.dart';

void main() {
  final enabled =
      Platform.environment['GGTTS_EVIDENCE_TEST'] == '1' &&
      Platform.environment['GGTTS_LIB'] != null;

  test('copied chunk evidence covers the same audio as the ordinary stream', () {
    final api = Ggtts(openGgtts());
    final a = api.load({
      'load': {'engine': 'fake'},
    });
    final b = api.load({
      'load': {'engine': 'fake'},
    });
    try {
      const text =
          'A first sentence with the character 𠀀. A second sentence follows it.';
      final options = <String, Object?>{
        'output': {'stream': 'raw'},
      };
      final evidence = <EvidencePiece>[];
      api.renderEvidence(a, text, options, (piece) {
        evidence.add(piece);
        return true;
      });
      final ordinary = <double>[];
      api.renderStream(b, text, options, (pcm) {
        ordinary.addAll(pcm.samples);
        return true;
      });
      expect(evidence.length, greaterThan(1));
      expect(evidence.any((piece) => piece.text.contains('𠀀')), isTrue);
      var offset = 0;
      final aligner = EvidenceTextAligner(text);
      final samples = <double>[];
      for (var i = 0; i < evidence.length; i++) {
        final piece = evidence[i];
        expect(piece.chunk, i);
        expect(piece.start, offset);
        expect(piece.text, isNotEmpty);
        final range = aligner.next(piece.text);
        expect(
          range,
          isNotNull,
          reason: 'kept text must align in source order',
        );
        expect(
          piece.speechEnd,
          inInclusiveRange(piece.start, piece.start + piece.pcm.samples.length),
        );
        samples.addAll(piece.pcm.samples);
        offset += piece.pcm.samples.length;
      }
      expect(samples.length, ordinary.length);
      var identical = true;
      for (var i = 0; i < samples.length; i++) {
        if (samples[i] != ordinary[i]) {
          identical = false;
          break;
        }
      }
      expect(identical, isTrue);
      expect(
        () => api.renderEvidence(
          a,
          text,
          options,
          (_) => throw StateError('callback failed'),
        ),
        throwsA(
          isA<StateError>().having(
            (e) => e.message,
            'message',
            'callback failed',
          ),
        ),
      );
    } finally {
      api.free(a);
      api.free(b);
    }
  }, skip: !enabled);

  test(
    'real model streams aligned chunks and stops at the evidence callback',
    () {
      final cache = Platform.environment['GGTTS_EVIDENCE_MODEL_CACHE']!;
      final lib = openGgtts();
      final api = Ggtts(lib);
      final cancel = CancellationApi(lib);
      final handle = api.load({
        'load': {
          'model': 'hk-cantonese-0.6b',
          'cache_dir': cache,
          'offline': true,
          'threads': 4,
        },
      });
      final successfulToken = cancel.create();
      try {
        final aligned = EvidenceTextAligner('你好。再見。');
        final pieces = <EvidencePiece>[];
        api.renderEvidence(
          handle,
          '你好。再見。',
          {
            'output': {'stream': 'raw'},
          },
          (piece) {
            pieces.add(piece);
            expect(aligned.next(piece.text), isNotNull);
            return true;
          },
          cancellationToken: successfulToken,
        );
        expect(pieces.length, greaterThanOrEqualTo(2));
        var end = 0;
        for (final piece in pieces) {
          expect(piece.start, end);
          end += piece.pcm.samples.length;
        }
        expect(end, greaterThan(0));
      } finally {
        cancel.free(successfulToken);
      }
      final token = cancel.create();
      var pieces = 0;
      final aligner = EvidenceTextAligner('你好。再見。');
      EvidenceTextRange? matched;
      try {
        expect(
          () => api.renderEvidence(
            handle,
            '你好。再見。',
            {
              'output': {'stream': 'raw'},
            },
            (piece) {
              pieces++;
              matched = aligner.next(piece.text);
              cancel.signal(token);
              return true;
            },
            cancellationToken: token,
          ),
          throwsA(isA<GgttsException>().having((e) => e.code, 'code', -5)),
        );
        expect(pieces, 1);
        expect(matched, isNotNull);
        final frameToken = cancel.create();
        try {
          expect(
            () => api.renderEvidence(
              handle,
              '你好。',
              {
                'render': {'stream_unit': 'frame'},
                'output': {'stream': 'raw'},
              },
              (_) => true,
              cancellationToken: frameToken,
            ),
            throwsA(
              isA<GgttsException>()
                  .having((e) => e.code, 'code', -3)
                  .having(
                    (e) => e.message,
                    'message',
                    contains('stream by chunk'),
                  ),
            ),
          );
        } finally {
          cancel.free(frameToken);
        }
      } finally {
        cancel.free(token);
        api.free(handle);
      }
    },
    skip:
        !enabled || Platform.environment['GGTTS_EVIDENCE_MODEL_CACHE'] == null,
  );
}
