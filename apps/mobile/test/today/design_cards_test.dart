// Today against its design card, with the card's invented data.
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:pulse/today/today_screen.dart';

import '../design_cards/design_cards.dart';
import 'samples.dart';

void main() {
  testDesignCard(
    'today',
    (state) =>
        ProviderScope(child: TodayScreen(view: sampleToday(), unread: true)),
  );
}
