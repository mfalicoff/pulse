// The account and devices screens against their design cards, with the cards' invented data.
import 'package:pulse/settings/account_screen.dart';
import 'package:pulse/settings/devices_screen.dart';

import '../design_cards/design_cards.dart';

final _details = AccountDetails(
  name: 'Alex',
  email: 'alex@example.com',
  passwordChanged: DateTime(2026, 10, 23, 12),
  devices: 2,
  server: 'pulse.example.net',
  memberSince: DateTime(2026, 10, 23, 12),
  admin: true,
);

const _pixel = DeviceItem(
  id: 'dev-1',
  name: 'Pixel 9',
  platform: 'Android',
  active: 'active now',
  current: true,
);
const _ipad = DeviceItem(
  id: 'dev-2',
  name: 'iPad Air',
  platform: 'iPadOS',
  active: 'active 3 days ago',
  current: false,
);
const _galaxy = DeviceItem(
  id: 'dev-3',
  name: 'Galaxy S21',
  platform: 'Android',
  active: 'active 6 weeks ago',
  current: false,
);

void main() {
  testDesignCard(
    'settings-account',
    (state) => state.state == 'change-password'
        ? AccountScreen(
            details: _details,
            changingPassword: true,
            initialCurrentPassword: 'twelve-chars',
            initialNewPassword: 'fourteen-chars',
            focusNewPassword: true,
          )
        : AccountScreen(details: _details),
  );

  testDesignCard(
    'settings-devices',
    (state) => state.state == 'signed-out'
        ? const DevicesScreen(devices: [_pixel, _galaxy], signedOut: 'iPad Air')
        : const DevicesScreen(devices: [_pixel, _ipad, _galaxy]),
  );
}
