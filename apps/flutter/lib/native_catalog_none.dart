/// For a build without the speech engine's library, such as the stories' site.
Future<String> nativeModelCatalog() =>
    throw UnsupportedError('This build has no speech engine.');
