// Connect and the Garmin key sheet against their design cards, with the cards' invented data.
import 'package:material_ui/material_ui.dart';
import 'package:pulse/api/api_client.dart';
import 'package:pulse/connect/connect_screen.dart';
import 'package:pulse/connect/garmin_key_sheet.dart';
import 'package:pulse/theme/pulse_theme.dart';
import 'package:pulse/widgets/pulse_icon.dart';
import 'package:pulse/widgets/pulse_list.dart';
import 'package:pulse/widgets/pulse_page.dart';

import '../design_cards/design_cards.dart';
import 'samples.dart';

/// The screen the sheet card draws behind its scrim: Connect's heading and its first two sources. Only the sheet
/// must match; this stands in for what the card shows behind it.
class _Backdrop extends StatelessWidget {
  const _Backdrop();

  @override
  Widget build(BuildContext context) {
    final c = context.pulseColors;
    Widget row(
      PulseIcon icon,
      Color tile,
      Color tint,
      String title,
      String sub,
    ) => PulseRow(
      children: [
        Container(
          width: 40,
          height: 40,
          alignment: Alignment.center,
          decoration: BoxDecoration(
            color: tile,
            borderRadius: BorderRadius.circular(12),
          ),
          child: PulseIconView(icon, size: 20, color: tint),
        ),
        Expanded(
          child: PulseRowText(title: title, lines: [(sub, null)]),
        ),
      ],
    );
    return PulsePage(
      back: 'Back',
      onBack: () {},
      title: 'Connect your data',
      lede: 'Pulse works with one source and gets sharper with each one you add. Nothing is shared or sold.',
      children: [
        PulseListCard(
          children: [
            row(
              PulseIcon.heart,
              c.recoverySoft,
              c.recovery,
              'Garmin Connect',
              'HRV, sleep, heart rate, activities',
            ),
            row(
              PulseIcon.sync,
              c.sleepSoft,
              c.sleep,
              'Health Connect',
              'Steps, weight, nutrition from other apps',
            ),
          ],
        ),
      ],
    );
  }
}

Widget _sheet(GarminKeySheet sheet) => Builder(
  builder: (context) => Stack(
    children: [
      const _Backdrop(),
      Positioned.fill(child: ColoredBox(color: context.pulseColors.scrim)),
      Align(
        alignment: Alignment.bottomCenter,
        child: Material(type: MaterialType.transparency, child: sheet),
      ),
    ],
  ),
);

void main() {
  testDesignCard(
    'connect',
    (state) => ConnectScreen(state: sampleConnect, now: sampleNow),
  );

  testDesignCard(
    'connect-garmin-key',
    (state) => _sheet(switch (state.state) {
      'saved' => GarminKeySheet(status: sampleGarmin(), now: sampleNow),
      'expiring' => GarminKeySheet(
        status: sampleGarmin(expiry: GarminKeyExpiry.expiring),
        now: sampleNow,
      ),
      _ => GarminKeySheet(
        status: const GarminStatus(connected: false),
        now: sampleNow,
        // The card shows the start of the pasted key.
        initialKey: const TextEditingValue(
          text: sampleKey,
          selection: TextSelection.collapsed(offset: 0),
        ),
        autofocus: state.state == 'entry',
        initialError: state.state == 'invalid'
            ? garminKeyError(
                ApiException(
                  422,
                  const ApiError(
                    code: 'garmin_key_rejected',
                    message: '',
                    requestId: 'req-1',
                  ),
                ),
              )
            : null,
      ),
    }),
  );
}
