import 'dart:async';

/// Runs a read to one terminal event. Cleanup must succeed before a pending
/// read is marked ready; a failure always attempts to discard partial audio.
Future<void> runReadOutcome({
  required Future<void> Function() generate,
  required FutureOr<void> Function() cleanup,
  required String Function() finish,
  required Future<void> Function() discard,
  required void Function(Map<String, Object?>) send,
  bool Function(Object)? isStopped,
  bool Function(Object)? supersededByStop,
  String? Function()? notice,
}) async {
  Object? failure;
  var stopped = false;
  try {
    await generate();
  } catch (error) {
    if (isStopped?.call(error) == true) {
      stopped = true;
    } else {
      failure = error;
    }
  }
  try {
    await cleanup();
  } catch (error) {
    // A cleanup error that only restates why the output had already ended
    // (an interruption) is no failure once Stop ended the read (#1342).
    if (!(stopped &&
        failure == null &&
        supersededByStop?.call(error) == true)) {
      failure = failure == null ? error : ReadOutcomeFailure(failure, error);
    }
  }
  String? token;
  if (failure == null && !stopped) {
    try {
      token = finish();
    } catch (error) {
      failure = error;
    }
  }
  if (failure != null || stopped) {
    try {
      await discard();
    } catch (error) {
      failure = failure == null ? error : ReadOutcomeFailure(failure, error);
    }
    if (failure != null) {
      send({'error': failure.toString()});
    } else {
      send({'stopped': true});
    }
  } else {
    send({'done': true, 'token': token, 'notice': ?notice?.call()});
  }
}

/// Keep both failures visible when a later cleanup also fails.
class ReadOutcomeFailure implements Exception {
  const ReadOutcomeFailure(this.first, this.second);
  final Object first, second;
  @override
  String toString() => '$first; additionally: $second';
}
