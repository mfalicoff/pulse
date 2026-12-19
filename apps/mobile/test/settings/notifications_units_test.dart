// The phone's unit and notification settings, and the screens that change them. Invented settings only.
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:pulse/auth/auth.dart';
import 'package:pulse/settings/notifications_screen.dart';
import 'package:pulse/settings/preferences.dart';
import 'package:pulse/settings/settings_ui.dart';
import 'package:pulse/settings/units_screen.dart';
import 'package:pulse/storage/json_store.dart';
import 'package:pulse/theme/pulse_theme.dart';

class _FakePermission implements NotificationPermission {
  _FakePermission(this.enabled);

  bool enabled;
  int opened = 0;

  @override
  Future<bool> areEnabled() async => enabled;

  @override
  Future<void> openSettings() async => opened++;
}

Future<void> _pump(
  WidgetTester tester,
  Widget screen,
  MemoryJsonStore store, {
  NotificationPermission? permission,
}) async {
  await tester.binding.setSurfaceSize(const Size(390, 1200));
  addTearDown(() => tester.binding.setSurfaceSize(null));
  await tester.pumpWidget(
    ProviderScope(
      overrides: [
        jsonStoreProvider.overrideWithValue(store),
        if (permission != null)
          notificationPermissionProvider.overrideWithValue(permission),
      ],
      child: MaterialApp(theme: pulseTheme(Brightness.dark), home: screen),
    ),
  );
  await tester.pumpAndSettle();
}

void main() {
  group('UnitSettings', () {
    test('round-trips through JSON', () {
      const custom = UnitSettings(
        distance: UnitPair.imperial,
        pool: UnitPair.imperial,
        clock12h: true,
      );
      for (final u in [UnitSettings.metric, UnitSettings.imperial, custom]) {
        expect(UnitSettings.fromJson(u.toJson()), u);
      }
    });

    test('reads anything else as metric', () {
      expect(UnitSettings.fromJson(null), UnitSettings.metric);
      expect(UnitSettings.fromJson('km'), UnitSettings.metric);
      expect(
        UnitSettings.fromJson({'distance': 'parsecs'}),
        UnitSettings.metric,
      );
    });

    test('names its system', () {
      expect(UnitSettings.metric.system, UnitSystem.metric);
      expect(UnitSettings.imperial.system, UnitSystem.imperial);
      expect(
        UnitSettings.metric.copyWith(distance: UnitPair.imperial).system,
        UnitSystem.custom,
      );
      expect(
        UnitSettings.imperial.copyWith(weekStartsSunday: false).system,
        UnitSystem.custom,
      );
    });

    test('the preview converts the sample', () {
      expect(
        UnitsPreview.values(UnitSettings.metric),
        '10.02 km at 4:46 /km · 78.4 kg · 7 °C',
      );
      expect(UnitsPreview.date(UnitSettings.metric), 'Monday 21 Dec · 18:40');
      expect(
        UnitsPreview.values(UnitSettings.imperial),
        '6.23 mi at 7:40 /mi · 172.8 lb · 45 °F',
      );
      expect(
        UnitsPreview.date(UnitSettings.imperial),
        'Monday 21 Dec · 6:40 pm',
      );
    });
  });

  group('NotificationSettings', () {
    test('round-trips through JSON', () {
      const changed = NotificationSettings(
        whichRoutine: false,
        checkInAt: TimeOfDay(hour: 6, minute: 5),
        garmin: false,
        quietHours: false,
        quietFrom: TimeOfDay(hour: 23, minute: 15),
        quietTo: TimeOfDay(hour: 7, minute: 0),
      );
      for (final s in [const NotificationSettings(), changed]) {
        expect(NotificationSettings.fromJson(s.toJson()), s);
      }
    });

    test('falls back to the defaults for missing or broken values', () {
      expect(NotificationSettings.fromJson(null), const NotificationSettings());
      expect(
        NotificationSettings.fromJson({
          'garmin': 'yes',
          'check_in_at': '25:00',
          'quiet_from': 'late',
        }),
        const NotificationSettings(),
      );
    });

    test('counts the types that are on', () {
      expect(const NotificationSettings().enabledCount, 4);
      expect(
        const NotificationSettings(
          garmin: false,
          quietHours: false,
        ).enabledCount,
        3,
      );
    });

    test('formats times as the card does', () {
      expect(
        formatNotificationTime(const TimeOfDay(hour: 7, minute: 30)),
        '7:30 am',
      );
      expect(
        formatNotificationTime(const TimeOfDay(hour: 22, minute: 0)),
        '10:00 pm',
      );
      expect(
        formatNotificationTime(const TimeOfDay(hour: 0, minute: 5)),
        '12:05 am',
      );
      expect(
        formatNotificationTime(const TimeOfDay(hour: 12, minute: 0)),
        '12:00 pm',
      );
    });
  });

  group('Units screen', () {
    testWidgets(
      'Imperial sets every row, and one row on its own makes Custom',
      (tester) async {
        final store = MemoryJsonStore();
        await _pump(tester, const UnitsRoute(), store);

        await tester.tap(find.bySemanticsLabel('Imperial'));
        await tester.pumpAndSettle();
        expect(
          UnitSettings.fromJson(store.values[UnitSettingsController.key]),
          UnitSettings.imperial,
        );
        expect(
          find.text('6.23 mi at 7:40 /mi · 172.8 lb · 45 °F'),
          findsOneWidget,
        );

        await tester.tap(find.bySemanticsLabel('km'));
        await tester.pumpAndSettle();
        final saved = UnitSettings.fromJson(
          store.values[UnitSettingsController.key],
        );
        expect(
          saved,
          UnitSettings.imperial.copyWith(distance: UnitPair.metric),
        );
        expect(
          tester.getSemantics(find.bySemanticsLabel('Custom')),
          isSemantics(isSelected: true),
        );

        await tester.tap(find.bySemanticsLabel('Metric'));
        await tester.pumpAndSettle();
        expect(
          UnitSettings.fromJson(store.values[UnitSettingsController.key]),
          UnitSettings.metric,
        );
      },
    );

    testWidgets('Custom on its own keeps the rows', (tester) async {
      final store = MemoryJsonStore();
      await _pump(tester, const UnitsRoute(), store);
      await tester.tap(find.bySemanticsLabel('Custom'));
      await tester.pumpAndSettle();
      expect(store.values[UnitSettingsController.key], isNull);
      expect(
        tester.getSemantics(find.bySemanticsLabel('Custom')),
        isSemantics(isSelected: true),
      );
    });
  });

  group('Notifications screen', () {
    testWidgets('a switch saves its setting', (tester) async {
      final store = MemoryJsonStore();
      await _pump(
        tester,
        const NotificationsRoute(),
        store,
        permission: _FakePermission(true),
      );
      expect(find.text('Notifications are off for Pulse'), findsNothing);
      // The fourth switch: Which routine?, Morning recovery, Check-in reminder, then Garmin.
      await tester.tap(find.byType(PulseSwitch).at(3));
      await tester.pumpAndSettle();
      final saved = NotificationSettings.fromJson(
        store.values[NotificationSettingsController.key],
      );
      expect(saved, const NotificationSettings(garmin: false));
    });

    testWidgets('says when the phone blocks them, and opens its settings', (
      tester,
    ) async {
      final permission = _FakePermission(false);
      await _pump(
        tester,
        const NotificationsRoute(),
        MemoryJsonStore(),
        permission: permission,
      );
      expect(find.text('Notifications are off for Pulse'), findsOneWidget);
      await tester.tap(find.text('Open phone settings'));
      await tester.pumpAndSettle();
      expect(permission.opened, 1);
    });

    testWidgets('a time opens the time picker and saves the choice', (
      tester,
    ) async {
      final store = MemoryJsonStore();
      await _pump(
        tester,
        const NotificationsRoute(),
        store,
        permission: _FakePermission(true),
      );
      await tester.binding.setSurfaceSize(const Size(800, 1200));
      await tester.pumpAndSettle();
      await tester.tap(find.text('10:00 pm'));
      await tester.pumpAndSettle();
      expect(find.byType(Dialog), findsOneWidget);
      await tester.tap(find.text('OK'));
      await tester.pumpAndSettle();
      expect(
        NotificationSettings.fromJson(
          store.values[NotificationSettingsController.key],
        ).quietFrom,
        const TimeOfDay(hour: 22, minute: 0),
      );
    });
  });
}
