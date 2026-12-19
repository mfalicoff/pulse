// The notifications and units settings against their design cards, with the cards' invented settings.
import 'package:pulse/settings/notifications_screen.dart';
import 'package:pulse/settings/preferences.dart';
import 'package:pulse/settings/units_screen.dart';

import '../design_cards/design_cards.dart';

void main() {
  testDesignCard(
    'settings-notifications',
    (state) => NotificationsScreen(
      settings: const NotificationSettings(),
      blocked: state.state == 'blocked',
    ),
  );

  testDesignCard(
    'settings-units',
    (state) => const UnitsScreen(units: UnitSettings.metric),
  );
}
