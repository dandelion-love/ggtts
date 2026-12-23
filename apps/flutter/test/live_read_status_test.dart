import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/live_read_feeder.dart' show EndWatch;
import 'package:ggtts_app/main.dart'
    show
        LivePlaybackFailed,
        completedReadStatus,
        readEndNotice,
        readEndedShortNotice,
        readFailureMessage;

void main() {
  test('#1397: a notice sent with a finished read becomes its status', () {
    final notice = readEndNotice({
      'done': true,
      'token': 't',
      'notice': readEndedShortNotice,
    });
    expect(notice, readEndedShortNotice);
    expect(
      completedReadStatus(stopped: false, silent: false, notice: notice),
      readEndedShortNotice,
    );
    expect(readEndNotice({'done': true, 'token': 't'}), isNull);
    expect(completedReadStatus(stopped: false, silent: false), 'Ready to save');
    expect(
      completedReadStatus(stopped: true, silent: false, notice: notice),
      'Read stopped.',
    );
  });

  test('#1397: a stall needs 30 s with nothing played', () {
    expect(EndWatch().limit, const Duration(seconds: 30));
  });

  test('#1397: playback that failed after a move has its own message', () {
    expect(
      readFailureMessage(
        StateError('${const LivePlaybackFailed('Audio output stalled.')}'),
        restartRequired: false,
        hasBook: false,
      ),
      'Playback stopped working, so the read ended. Start it again.',
    );
  });
}
