import 'dart:convert';
import 'dart:io';

import '../lib/piece_explanation.dart';
import '../lib/read_timing.dart';

/// Print only derived fields. A reader trace deliberately contains no source
/// text. Supply the original scalar count to check complete range coverage.
void main(List<String> args) {
  final number = args.length >= 2 ? int.tryParse(args[1]) : null;
  final length = args.length == 3 ? int.tryParse(args[2]) : null;
  if (number == null ||
      number < 1 ||
      args.length > 3 ||
      (args.length == 3 && (length == null || length < 1))) {
    stderr.writeln(
      'Usage: dart tool/inspect_piece.dart TRACE.jsonl PIECE [SOURCE_SCALARS]',
    );
    exitCode = 64;
    return;
  }
  try {
    final trace = ReadTimingTrace.parseJsonLines(
      File(args.first).readAsStringSync(),
    );
    final snapshot = const ReadTimingReducer().reduce(trace).toJson();
    final pieces = (snapshot['pieces'] as List).cast<Map>();
    if (number > pieces.length) {
      stderr.writeln('No such piece in this trace.');
      exitCode = 64;
      return;
    }
    final fields = explainTimingPiece(
      snapshot,
      number - 1,
      verifiedSpan: verifiedPieceCoverage(pieces, length),
    );
    stdout.writeln(
      const JsonEncoder.withIndent(
        '  ',
      ).convert({'piece': number, 'source_scalars': length, 'fields': fields}),
    );
  } on FileSystemException {
    stderr.writeln('Cannot read trace.');
    exitCode = 66;
  } on ReadTimingFormatException {
    stderr.writeln('Unsupported or inconsistent trace.');
    exitCode = 65;
  } on FormatException {
    stderr.writeln('Invalid trace encoding.');
    exitCode = 65;
  }
}
