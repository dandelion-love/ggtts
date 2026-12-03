import 'dart:convert';

import 'package:crypto/crypto.dart';
import 'package:flutter/services.dart';

import 'android_shared_model_storage.dart';
import 'model_catalog.dart';
import 'verified_model_transfer.dart';

/// Instrumented builds only: exercise the real provider without a large model.
/// The native channel permits deletion only for a document this process just
/// committed while diagnostics were enabled.
Future<bool> diagnosticSharedStorageProbe({
  required Future<Uri?> Function() chooseFolder,
  MethodChannel channel = const MethodChannel('ggtts/shared_model_storage'),
}) async {
  final tree = await chooseFolder();
  if (tree == null) return false;
  final bytes = utf8.encode('ggtts provider instrumentation probe\n');
  final file = PublishedModelFile(
    role: 'model',
    filename: 'diagnostic-probe.gguf',
    url: Uri.parse('https://example.invalid/diagnostic-probe'),
    sizeBytes: bytes.length,
    sha256: sha256.convert(bytes).toString(),
    licence: 'test',
  );
  Uri? published;
  AndroidSharedModelLease? lease;
  try {
    final transaction = await AndroidSharedModelTransaction.begin(
      tree: tree,
      file: file,
      channel: channel,
    );
    published = await transferVerifiedModel(
      file: file,
      source: Stream.value(bytes),
      transaction: transaction,
      cancellation: ModelTransferCancellation(),
    );
    lease = await AndroidSharedModelLease.open(
      tree: tree,
      files: [SharedModelDocument(role: 'model', uri: published, pin: file)],
      channel: channel,
    );
    return true;
  } finally {
    try {
      await lease?.release();
    } finally {
      if (published != null) {
        await channel.invokeMethod<void>('deleteDiagnosticDocument', {
          'uri': published.toString(),
        });
      }
    }
  }
}
