// The delete account and admin screens against their design cards, with the cards' invented data.
import 'package:pulse/settings/admin_screen.dart';
import 'package:pulse/settings/delete_screen.dart';

import '../design_cards/design_cards.dart';

const _overview = AdminOverview(
  jobs: [
    AdminJobRow(
      title: 'Garmin sync',
      subtitle: 'Hourly, per user',
      value: '2 of 3 ok',
      ok: false,
    ),
    AdminJobRow(
      title: 'Score refresh',
      subtitle: 'After each sync',
      value: 'All ok',
      ok: true,
    ),
    AdminJobRow(
      title: 'Planner',
      subtitle: 'The planning service',
      value: 'Reachable',
      ok: true,
    ),
  ],
  users: [
    AdminUserRow(
      name: 'Alex',
      email: 'alex@example.com',
      admin: true,
      status: 'Last sync 6 min ago',
    ),
    AdminUserRow(
      name: 'Sam',
      email: 'sam@example.com',
      status: 'Last sync 41 min ago',
    ),
    AdminUserRow(
      name: 'Robin',
      email: 'robin@example.com',
      status: 'Garmin sync failing for 2 days · key expired',
      failing: true,
    ),
  ],
  invites: [
    AdminInviteRow(
      id: 'inv-2',
      title: 'K7QD-82MX',
      isCode: true,
      detail: 'Created 16 Dec · expires 23 Dec',
      open: true,
    ),
    AdminInviteRow(
      id: 'inv-1',
      title: 'B4RT-19ZL',
      isCode: true,
      detail: 'Used by Robin on 2 Nov',
    ),
  ],
);

void main() {
  testDesignCard(
    'settings-delete',
    (state) => DeleteAccountScreen(
      admin: state.state == 'admin',
      initialPassword: 'twelve-chars',
      onDelete: (_) {},
      onExport: () {},
    ),
  );

  testDesignCard(
    'admin',
    (state) => AdminScreen(
      overview: _overview,
      newInvite: state.state == 'invite-created' ? 'P3WN-6HTA' : null,
      onCreateInvite: () {},
      onCopy: (_) {},
      onShare: (_) {},
      onRevoke: (_) {},
    ),
  );
}
