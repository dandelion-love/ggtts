import 'model_catalog.dart';

/// Keep one previously shipped GPU decoder usable while its replacement is
/// offered. The provider bytes are verified again when the lease opens. The
/// previous file remains missing for download purposes.
PublishedModelFile? legacyDecoderFile(
  PublishedModelFile current,
  int size,
  String digest,
) {
  if (current.role != 'codec_litert' ||
      !current.optional ||
      current.sha256 !=
          '93c15b08ce9d5e2ceb4e758bf99415c5e79a5742160cd95b3dcb873df5e82fd4' ||
      size != 232413728 ||
      digest !=
          'ad3573703b3985831b7b0153450296af0aebd7038b09bd309370b98e1312b2d4') {
    return null;
  }
  return PublishedModelFile(
    role: current.role,
    filename: current.filename,
    url: current.url,
    sizeBytes: size,
    sha256: digest,
    licence: current.licence,
    optional: true,
    codecRuntimes: current.codecRuntimes,
  );
}
