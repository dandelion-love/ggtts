// The board server token (ggtts#725 AC3): kept only in the platform's secure storage, never in logs,
// settings or screenshots. It is the app's only secret (AC5).
import 'package:flutter_secure_storage/flutter_secure_storage.dart';

/// Where the token lives. The app uses [SecureTokenStore]; tests use an in-memory one.
abstract interface class TokenStore {
  Future<String?> read();
  Future<void> write(String token);
  Future<void> delete();
}

class SecureTokenStore implements TokenStore {
  SecureTokenStore([FlutterSecureStorage? storage]) : _storage = storage ?? const FlutterSecureStorage();

  static const _key = 'board_server_token';
  final FlutterSecureStorage _storage;

  @override
  Future<String?> read() => _storage.read(key: _key);

  @override
  Future<void> write(String token) => _storage.write(key: _key, value: token);

  @override
  Future<void> delete() => _storage.delete(key: _key);
}
