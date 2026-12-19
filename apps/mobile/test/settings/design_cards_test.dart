// The settings and admin screens against their design cards, with the cards' invented data.
import 'package:pulse/settings/settings_screen.dart';

import '../design_cards/design_cards.dart';

const _summary = SettingsSummary(
  name: 'Alex',
  email: 'alex@example.com',
  admin: true,
  server: 'pulse.example.net',
  version: '1.0.0',
  connected: 3,
  routines: 4,
  notificationsOn: 4,
  devices: 2,
  users: 3,
);

void main() {
  testDesignCard(
    'settings',
    (state) => SettingsScreen(
      summary: state.state == 'member'
          ? const SettingsSummary(
              name: 'Alex',
              email: 'alex@example.com',
              admin: false,
              server: 'pulse.example.net',
              version: '1.0.0',
              connected: 3,
              routines: 4,
              notificationsOn: 4,
              devices: 2,
            )
          : _summary,
    ),
  );
}
