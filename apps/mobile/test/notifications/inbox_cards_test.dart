// The inbox against its design card, with the card's invented notifications.
import 'package:pulse/notifications/inbox_screen.dart';

import '../design_cards/design_cards.dart';
import 'inbox_samples.dart';

void main() {
  testDesignCard(
    'inbox',
    (state) => InboxScreen(
      view: switch (state.state) {
        'empty' => const InboxView(groups: []),
        'answered' => sampleInbox(answered: true),
        _ => sampleInbox(),
      },
    ),
  );
}
