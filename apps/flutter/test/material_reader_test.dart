import 'package:flutter_test/flutter_test.dart';
import 'package:ggtts_app/main.dart';
import 'package:material_ui/material_ui.dart';

void main() {
  testWidgets(
    'tablet reader follows late system insets and separates surfaces',
    (tester) async {
      tester.view.devicePixelRatio = 1;
      tester.view.physicalSize = const Size(800, 1280);
      addTearDown(tester.view.reset);
      await tester.pumpWidget(
        MaterialApp(
          theme: ThemeData(colorSchemeSeed: Colors.teal, useMaterial3: true),
          darkTheme: ThemeData(
            colorSchemeSeed: Colors.teal,
            brightness: Brightness.dark,
            useMaterial3: true,
          ),
          builder: (context, child) => MediaQuery(
            data: MediaQuery.of(context)
                .copyWith(textScaler: const TextScaler.linear(1.6)),
            child: child!,
          ),
          home: ReadPage(
            loadSettings: () async => {},
            prepare: (_) async => {
              'schema': <String, Object?>{},
              'capabilities': <String, Object?>{},
            },
          ),
        ),
      );
      await tester.pumpAndSettle();
      final title = find.byKey(const Key('app_title'));
      final initial = tester.getTopLeft(title).dy;
      tester.view.padding = const FakeViewPadding(top: 36, bottom: 22);
      tester.view.viewPadding = const FakeViewPadding(top: 36, bottom: 22);
      await tester.pumpAndSettle();
      expect(tester.getTopLeft(title).dy, greaterThanOrEqualTo(initial + 36));
      final text = find.byKey(const Key('text'));
      await tester.enterText(text, 'Testing a theme switch');
      addTearDown(tester.platformDispatcher.clearPlatformBrightnessTestValue);
      for (final brightness in [Brightness.dark, Brightness.light]) {
        tester.platformDispatcher.platformBrightnessTestValue = brightness;
        await tester.pumpAndSettle();
        final colors = Theme.of(tester.element(text)).colorScheme;
        expect(colors.brightness, brightness);
        expect(tester.getTopLeft(title).dy, greaterThanOrEqualTo(36));
        expect(
          tester.getTopLeft(find.byTooltip('Settings')).dy,
          greaterThanOrEqualTo(36),
        );
        expect(
          tester.getBottomRight(find.byKey(const Key('activity_controls'))).dy,
          lessThanOrEqualTo(1258),
        );
        final model = tester.widget<Card>(find.byKey(const Key('model_panel')));
        final advanced = tester.widget<Card>(
          find.byKey(const Key('advanced_panel')),
        );
        expect(model.color, colors.surfaceContainer);
        expect(advanced.color, colors.surfaceContainerLow);
        expect(model.color, isNot(colors.surface));
        expect(tester.widget<TextField>(text).decoration?.filled, isTrue);
        expect(find.text('Testing a theme switch'), findsOneWidget);
        expect(tester.takeException(), isNull);
      }
    },
  );
}
