import 'dart:convert';
import 'dart:io';
import 'dart:math';

import 'package:crypto/crypto.dart';

import 'replay.dart';
import 'saved_reads.dart';

/// The file beside a read's FLAC that holds the narrator its first long chunk
/// set: mono 32-bit float WAV, exact, written by the engine
/// (`render.anchor_out`).
const anchorFileName = 'anchor.wav';

/// Whether the loaded engine anchors a read with no voice on its first long
/// chunk: it declares `chunk_reference` (VoxCPM2 with no voice) and the read
/// does not turn `render.anchor` off.
bool readAnchors(Map<String, Object?>? caps, Map<String, Object?> render) {
  if (caps?['chunk_reference'] != true) return false;
  final section = render['render'];
  return !(section is Map && section['anchor'] == false);
}

String _beside(String audioPath) =>
    '${File(audioPath).parent.path}${Platform.pathSeparator}$anchorFileName';

/// The narrator a finished read kept beside [audioPath], or null.
Future<String?> anchorBeside(String audioPath) async {
  final path = _beside(audioPath);
  return await FileSystemEntity.type(path, followLinks: false) ==
          FileSystemEntityType.file
      ? path
      : null;
}

/// Where a book's narrator is kept: one file per book, model, voice, seed
/// and render settings, so every chapter of the same book read the same way
/// takes the same narrator, whichever chapter was read first. Null when the
/// read has no replay identity (no engine build, or unpinned shared files).
Future<String?> bookAnchorPath({
  required SavedReads library,
  required String bookText,
  required Map<String, Object?> options,
  required String? engineBuild,
  Map<String, String> pins = const {},
}) async {
  final key = await replayKey(
    text: 'ggtts-book-narrator\n$bookText',
    options: {
      'load_document': options['load_document'],
      'render_document': options['render_document'],
    },
    engineBuild: engineBuild,
    pins: pins,
  );
  if (key == null) return null;
  final name = sha256.convert(utf8.encode(key));
  return '${library.root.path}${Platform.pathSeparator}narrators'
      '${Platform.pathSeparator}book-$name.wav';
}

/// The narrator a read is given (`render.anchor_clip`), in order:
/// - Render again's own saved narrator, so the read comes back as it was;
/// - the book's stored narrator, so every chapter keeps one voice;
/// - the chosen pin's narrator.
///
/// Null when none exists: the read then sets one and keeps it.
Future<String?> chooseAnchor({
  String? renderAgain,
  String? book,
  String? pin,
}) async {
  for (final path in [renderAgain, book, pin]) {
    if (path != null &&
        await FileSystemEntity.type(path, followLinks: false) ==
            FileSystemEntityType.file) {
      return path;
    }
  }
  return null;
}

/// The render document a read is drawn with: [render] with the narrator it
/// is given, or the file the narrator it sets is written to. The document the
/// read is keyed and saved under is never changed, so a replay still finds it.
Map<String, Object?> anchoredRender(
  Map<String, Object?> render, {
  String? clip,
  String? out,
}) {
  final section = Map<String, Object?>.from(
    (render['render'] as Map?) ?? const {},
  );
  if (clip != null) {
    section['anchor_clip'] = clip;
  } else if (out != null) {
    section['anchor_out'] = out;
  }
  return {...render, 'render': section};
}

/// The render document a worker draws [request] with, for the read staged in
/// [pending]. When the read anchors (`anchors`), a narrator it is given
/// (`anchorClip`) is copied beside its audio and handed to the engine; with
/// none, the engine writes the narrator it sets beside the audio. The read's
/// saved options keep the document as it was keyed.
Future<Map<String, Object?>> narratedRender(
  Map<String, Object?> request,
  PendingRead pending,
) async {
  final render = Map<String, Object?>.from(request['render'] as Map);
  if (request['anchors'] != true) return render;
  final clip = request['anchorClip'] as String?;
  if (clip != null) await pending.keepGivenAnchor(clip);
  return anchoredRender(
    render,
    clip: clip,
    out: clip == null ? pending.anchorPath : null,
  );
}

/// Keep a copy of the narrator at [from] for a pin, under [root]'s
/// `narrators` folder, and return where: a pin must outlive the read it was
/// heard on, which the library may prune.
Future<String> keepPinAnchor(String from, Directory root) async {
  final random = Random.secure();
  final name = List.generate(
    16,
    (_) => random.nextInt(256).toRadixString(16).padLeft(2, '0'),
  ).join();
  final to =
      '${root.path}${Platform.pathSeparator}narrators'
      '${Platform.pathSeparator}pin-$name.wav';
  await keepAnchor(from, to);
  return to;
}

/// Delete the narrator a deleted pin kept ([keepPinAnchor]): only a pin's
/// own copy, `narrators/pin-*.wav`, never a read's or a book's.
Future<void> dropPinAnchor(String? path) async {
  if (path == null) return;
  final file = File(path);
  final name = file.uri.pathSegments.last;
  final folder = file.parent.uri.pathSegments.where((s) => s.isNotEmpty).last;
  if (folder != 'narrators' ||
      !name.startsWith('pin-') ||
      !name.endsWith('.wav')) {
    return;
  }
  try {
    await file.delete();
  } on FileSystemException {
    // Already gone, or held open: nothing reads it once the pin is deleted.
  }
}

/// Keep [from] at [to] if nothing is there yet, through a temporary file and
/// a rename so a reader never sees half a narrator. A narrator already at
/// [to] wins: a book keeps the first one it was given.
Future<bool> keepAnchor(String from, String to) async {
  final target = File(to);
  if (await target.exists()) return false;
  await target.parent.create(recursive: true);
  final temporary = File('$to.${Random().nextInt(1 << 32)}.tmp');
  await File(from).copy(temporary.path);
  try {
    if (await target.exists()) return false;
    await temporary.rename(to);
    return true;
  } finally {
    if (await temporary.exists()) await temporary.delete();
  }
}
