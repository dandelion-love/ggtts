import 'package:material_ui/material_ui.dart';

import 'app_strings.dart';

/// The reader's AppBar title: plain `ggtts` in English, and the rounded
/// Hong Kong `豬豬TTS` lockup with a monochrome pig-snout mark in `zh_Hant_HK`.
class AppTitle extends StatelessWidget {
  const AppTitle({super.key});

  static const String hongKongFontFamily = 'ChironGoRoundTC';

  @override
  Widget build(BuildContext context) {
    final strings = appStrings(context);
    final title = strings.appTitle;
    if (title == 'ggtts') {
      return Text(title);
    }
    final colors = Theme.of(context).colorScheme;
    final split = title.indexOf('TTS');
    final lead = split > 0 ? title.substring(0, split) : title;
    final suffix = split > 0 ? title.substring(split) : '';
    return Row(
      key: const Key('app_title_hk'),
      mainAxisSize: MainAxisSize.min,
      children: [
        ExcludeSemantics(child: PigSnoutMark(color: colors.primary)),
        const SizedBox(width: 8),
        Flexible(
          child: Text.rich(
            TextSpan(
              style: const TextStyle(
                fontFamily: hongKongFontFamily,
                fontFamilyFallback: ['packages/ggtts_app/$hongKongFontFamily'],
                fontWeight: FontWeight.w700,
                height: 1.1,
              ),
              children: [
                TextSpan(
                  text: lead,
                  style: TextStyle(
                    fontSize: 20,
                    letterSpacing: 0.4,
                    color: colors.onSurface,
                  ),
                ),
                if (suffix.isNotEmpty) ...[
                  const TextSpan(text: ' ', style: TextStyle(fontSize: 10)),
                  TextSpan(
                    text: suffix,
                    style: TextStyle(
                      fontSize: 15,
                      letterSpacing: 0.75,
                      color: colors.onSurfaceVariant,
                    ),
                  ),
                ],
              ],
            ),
            maxLines: 1,
            overflow: TextOverflow.ellipsis,
            semanticsLabel: title,
          ),
        ),
      ],
    );
  }
}

/// Monochrome rounded-stroke pig snout sized and weighted to match Material 3
/// AppBar action icons.
class PigSnoutMark extends StatelessWidget {
  const PigSnoutMark({
    super.key,
    required this.color,
    this.width = 21,
    this.height = 15,
  });

  final Color color;
  final double width;
  final double height;

  @override
  Widget build(BuildContext context) => CustomPaint(
    key: const Key('pig_snout_mark'),
    size: Size(width, height),
    painter: _PigSnoutPainter(color),
  );
}

class _PigSnoutPainter extends CustomPainter {
  const _PigSnoutPainter(this.color);

  final Color color;

  @override
  void paint(Canvas canvas, Size size) {
    final sx = size.width / 24;
    final sy = size.height / 17;
    final stroke = Paint()
      ..color = color
      ..style = PaintingStyle.stroke
      ..strokeWidth = 2.0 * ((sx + sy) / 2);
    final fill = Paint()
      ..color = color
      ..style = PaintingStyle.fill;

    canvas.drawRRect(
      RRect.fromRectAndRadius(
        Rect.fromLTWH(1.5 * sx, 1.5 * sy, 21 * sx, 14 * sy),
        Radius.elliptical(7 * sx, 7 * sy),
      ),
      stroke,
    );
    canvas.drawOval(
      Rect.fromCenter(
        center: Offset(8.6 * sx, 8.5 * sy),
        width: 3.0 * sx,
        height: 5.0 * sy,
      ),
      fill,
    );
    canvas.drawOval(
      Rect.fromCenter(
        center: Offset(15.4 * sx, 8.5 * sy),
        width: 3.0 * sx,
        height: 5.0 * sy,
      ),
      fill,
    );
  }

  @override
  bool shouldRepaint(_PigSnoutPainter oldDelegate) =>
      oldDelegate.color != color;
}
