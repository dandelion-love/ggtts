import 'dart:io';
import 'dart:typed_data';

import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/ggtts.dart';
import 'package:material_ui/material_ui.dart';
import 'package:ggtts_app/read_files.dart';
import 'package:ggtts_app/saved_reads.dart';
import 'package:ggtts_app/saved_reads_page.dart';

import 'recovery_page_test.dart' show FakeReads;

/// Reads whose files need no rewriting, so none is opened.
class UpgradedReads extends FakeReads {
  @override
  Future<int> upgradeAudioLayout() async => 0;
}

void main() {
  testWidgets('missing audio is marked and can be removed', (tester) async {
    final library = FakeReads();
    library.reads.add(
      SavedRead(
        id: 'missing',
        text: 'sample',
        options: {},
        audioPath: '',
        missing: true,
        savedAt: DateTime.utc(2020),
      ),
    );
    await tester.pumpWidget(
      MaterialApp(home: SavedReadsPage(library: library)),
    );
    await tester.pumpAndSettle();
    expect(find.text('Audio missing'), findsOneWidget);
    final tile = find.ancestor(
      of: find.text('sample'),
      matching: find.byType(ListTile),
    );
    final play = find.descendant(
      of: tile,
      matching: find.widgetWithIcon(IconButton, Icons.play_arrow),
    );
    expect(tester.widget<IconButton>(play).onPressed, isNull);
    await tester.tap(find.byTooltip('Remove missing read'));
    await tester.pumpAndSettle();
    expect(find.text('sample'), findsNothing);
  });

  testWidgets('a read is shared and saved to Music', (tester) async {
    const channel = MethodChannel('ggtts/read_files');
    final calls = <MethodCall>[];
    var music = true, fails = false;
    tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(channel, (
      call,
    ) async {
      if (call.method == 'canSaveToMusic') return music;
      calls.add(call);
      if (fails) throw PlatformException(code: 'failed');
      return call.method == 'saveToMusic' ? 'sample (1).flac' : null;
    });
    addTearDown(
      () => tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
        channel,
        null,
      ),
    );
    final library = UpgradedReads()..pending.clear();
    library.reads.add(
      SavedRead(
        id: 'kept',
        text: 'sample',
        options: {},
        audioPath: '/reads/kept/audio.flac',
        missing: false,
        savedAt: DateTime.utc(2027),
      ),
    );
    Future<void> open() async {
      await tester.pumpWidget(
        MaterialApp(
          home: SavedReadsPage(
            key: UniqueKey(),
            library: library,
            files: const ReadFiles(),
          ),
        ),
      );
      await tester.pumpAndSettle();
    }

    Future<void> choose(String item) async {
      await tester.tap(find.byTooltip('Read options'));
      await tester.pumpAndSettle();
      await tester.tap(find.text(item));
      await tester.pumpAndSettle();
    }

    await open();
    expect(
      find.byTooltip('Read options'),
      findsOneWidget,
      reason: 'the unreadable entry has no audio to give',
    );
    await choose('Share');
    await choose('Save to Music');
    expect(calls.map((c) => c.method), ['share', 'saveToMusic']);
    for (final call in calls) {
      expect(call.arguments, {
        'path': '/reads/kept/audio.flac',
        'text': 'sample',
      });
    }
    expect(
      find.text('Saved in Music/ggtts as sample (1).flac'),
      findsOneWidget,
    );
    fails = true;
    await choose('Save to Music');
    expect(find.text('Could not save the read to Music.'), findsOneWidget);
    expect(find.textContaining('Saved in Music'), findsNothing);
    await choose('Share');
    expect(find.text('Could not share the read.'), findsOneWidget);

    // An Android that wants a storage permission: Share alone.
    music = false;
    await open();
    await tester.tap(find.byTooltip('Read options'));
    await tester.pumpAndSettle();
    expect(find.text('Share'), findsOneWidget);
    expect(find.text('Save to Music'), findsNothing);
  });

  testWidgets('a read is dated for a person, under one heading', (
    tester,
  ) async {
    final library = FakeReads()..pending.clear();
    library.reads.add(
      SavedRead(
        id: 'dated',
        text: 'sample',
        options: {},
        audioPath: '',
        missing: false,
        savedAt: DateTime(2026, 12, 30, 7, 5, 9, 123),
      ),
    );
    await tester.pumpWidget(
      MaterialApp(home: SavedReadsPage(library: library)),
    );
    await tester.pumpAndSettle();
    expect(find.textContaining('07:05'), findsOneWidget);
    expect(find.textContaining('07:05:09'), findsNothing);
    expect(find.text('Saved reads'), findsOneWidget);
  });

  testWidgets('opening the page rewrites a read in the pre-fix layout', (
    tester,
  ) async {
    final dir = Directory.systemTemp.createTempSync('ggtts-saved-page-');
    addTearDown(() => dir.deleteSync(recursive: true));
    final library = SavedReads(dir);
    final saved = await tester.runAsync(() async {
      final pending = await library.begin(text: 'old read', options: {});
      pending.append(Pcm(Float32List.fromList([0.25, -0.5, 0.125]), 24000));
      final saved = await library.publish(pending.finish());
      // Turn it into the variable-block layout of the pre-fix writer: set
      // the blocking-strategy bit and number the one frame by sample (0, so
      // unchanged), recompute both CRCs, and zero the frame-size bounds.
      final bytes = File(saved.audioPath).readAsBytesSync();
      bytes.fillRange(12, 18, 0);
      bytes[43] |= 1;
      final headerEnd = 42 + 4 + 1 + 2;
      bytes[headerEnd] = _crc(bytes.sublist(42, headerEnd), 8, 0x07);
      final end = bytes.length - 2;
      final sum = _crc(bytes.sublist(42, end), 16, 0x8005);
      bytes[end] = sum >> 8;
      bytes[end + 1] = sum & 255;
      File(saved.audioPath).writeAsBytesSync(bytes);
      return saved;
    });
    final old = File(saved!.audioPath).readAsBytesSync();
    expect(old[43] & 1, 1);
    // Dated back, so that the rewrite shows in the file's date. A look inside
    // the file can hold it open just as the page replaces it, which Windows
    // refuses, and the page tries only once.
    final dated = DateTime(2020);
    File(saved.audioPath).setLastModifiedSync(dated);
    await tester.pumpWidget(
      MaterialApp(home: SavedReadsPage(library: library)),
    );
    // The page works on real file IO, which advances only between pumps. The
    // upgrade runs in an isolate, whose start is slow on a loaded host, so
    // wait on a deadline rather than a count.
    final deadline = DateTime.now().add(const Duration(seconds: 30));
    while (DateTime.now().isBefore(deadline)) {
      await tester.runAsync(
        () => Future<void>.delayed(const Duration(milliseconds: 20)),
      );
      await tester.pump();
      final upgraded = await tester.runAsync(
        () async =>
            (await FileStat.stat(saved.audioPath)).modified.isAfter(dated),
      );
      if (upgraded == true && find.text('old read').evaluate().isNotEmpty) {
        break;
      }
    }
    final now = File(saved.audioPath).readAsBytesSync();
    expect(now[43] & 1, 0, reason: 'fixed-block after opening the page');
    expect(now.sublist(12, 18), isNot(everyElement(0)));
    expect(find.text('old read'), findsOneWidget);
  });
}

int _crc(List<int> bytes, int bits, int polynomial) {
  final mask = (1 << bits) - 1, high = 1 << (bits - 1);
  var crc = 0;
  for (final byte in bytes) {
    crc ^= byte << (bits - 8);
    for (var i = 0; i < 8; i++) {
      crc = ((crc << 1) ^ ((crc & high) != 0 ? polynomial : 0)) & mask;
    }
  }
  return crc;
}
