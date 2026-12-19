import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import '../api/api_client.dart';
import '../settings/account_screen.dart' show dayMonth, dayMonthYear;
import '../theme/pulse_theme.dart';
import '../widgets/pulse_controls.dart';
import '../widgets/pulse_icon.dart';
import '../widgets/pulse_list.dart';
import 'connect_screen.dart' show agoLabel;

/// Opens the Garmin key sheet over Connect: [save] checks and saves a key, [disconnect] deletes it.
Future<void> showGarminKeySheet(
  BuildContext context, {
  required GarminStatus status,
  required DateTime now,
  required Future<GarminStatus> Function(String key) save,
  required Future<void> Function() disconnect,
}) {
  final c = context.pulseColors;
  return showModalBottomSheet<void>(
    context: context,
    isScrollControlled: true,
    useSafeArea: true,
    backgroundColor: Colors.transparent,
    barrierColor: c.scrim,
    elevation: 0,
    builder: (context) => Padding(
      padding: EdgeInsets.only(bottom: MediaQuery.viewInsetsOf(context).bottom),
      child: SingleChildScrollView(
        child: GarminKeySheet(
          status: status,
          now: now,
          save: save,
          disconnect: disconnect,
          onClose: () => Navigator.of(context).pop(),
          autofocus: !status.connected,
        ),
      ),
    ),
  );
}

/// What to tell someone whose key wasn't saved, from the server's answer.
String garminKeyError(Object error) => switch (error) {
  ApiException(code: 'garmin_key_rejected') ||
  ApiException(code: 'invalid_request') =>
    "Garmin didn't accept this key. Check it was copied whole, then try again.",
  ApiException(code: 'garmin_key_expired') =>
    'This key has expired. Make a new one in Garmin\'s developer portal.',
  ApiException(code: 'garmin_unavailable') =>
    "Garmin couldn't check the key just now. Try again in a few minutes.",
  ApiException(code: 'server_key_missing') =>
    "Your server can't store keys yet: its admin needs to set its secret key.",
  _ => "Pulse couldn't reach the server. Check the connection and try again.",
};

/// The Garmin key sheet (the `connect-garmin-key` card): pasting a Personal API key, or the saved key by its last
/// 4 characters, with its expiry, the last sync and the history, and replacing or disconnecting it.
class GarminKeySheet extends StatefulWidget {
  const GarminKeySheet({
    super.key,
    required this.status,
    required this.now,
    this.save,
    this.disconnect,
    this.onClose,
    this.initialKey,
    this.initialError,
    this.autofocus = false,
  });

  final GarminStatus status;
  final DateTime now;
  final Future<GarminStatus> Function(String key)? save;
  final Future<void> Function()? disconnect;
  final VoidCallback? onClose;

  /// The key already in the field.
  final TextEditingValue? initialKey;

  /// A refusal already showing under the field.
  final String? initialError;
  final bool autofocus;

  @override
  State<GarminKeySheet> createState() => _GarminKeySheetState();
}

class _GarminKeySheetState extends State<GarminKeySheet> {
  late GarminStatus _status = widget.status;
  late bool _entry = !_status.connected;
  late final _key = TextEditingController.fromValue(widget.initialKey);
  late String? _error = widget.initialError;
  bool _busy = false;

  @override
  void dispose() {
    _key.dispose();
    super.dispose();
  }

  Future<void> _paste() async {
    final data = await Clipboard.getData(Clipboard.kTextPlain);
    final text = data?.text?.trim();
    if (text == null || text.isEmpty || !mounted) return;
    setState(() {
      _key.value = TextEditingValue(
        text: text,
        selection: TextSelection.collapsed(offset: text.length),
      );
      _error = null;
    });
  }

  Future<void> _save() async {
    final save = widget.save;
    final key = _key.text.trim();
    if (save == null) return;
    if (key.isEmpty) {
      setState(() => _error = 'Paste your Personal API key first.');
      return;
    }
    setState(() {
      _busy = true;
      _error = null;
    });
    try {
      final status = await save(key);
      if (!mounted) return;
      setState(() {
        _status = status;
        _entry = false;
        _key.clear();
      });
    } on Object catch (e) {
      if (mounted) setState(() => _error = garminKeyError(e));
    } finally {
      if (mounted) setState(() => _busy = false);
    }
  }

  Future<void> _disconnect() async {
    final disconnect = widget.disconnect;
    if (disconnect == null) return;
    setState(() => _busy = true);
    try {
      await disconnect();
      if (mounted) widget.onClose?.call();
    } on Object {
      if (mounted) {
        setState(() {
          _busy = false;
          _error = garminKeyError(const NetworkException('connection'));
        });
      }
    }
  }

  @override
  Widget build(BuildContext context) {
    final c = context.pulseColors;
    return Container(
      decoration: BoxDecoration(
        color: c.surface1,
        borderRadius: const BorderRadius.vertical(
          top: Radius.circular(PulseRadius.xl),
        ),
        boxShadow: [context.pulseShadows.sheet],
      ),
      padding: const EdgeInsets.fromLTRB(20, 12, 20, 28),
      child: SafeArea(
        top: false,
        child: Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            Center(
              child: Container(
                width: 36,
                height: 4,
                decoration: BoxDecoration(
                  color: c.line,
                  borderRadius: BorderRadius.circular(2),
                ),
              ),
            ),
            const SizedBox(height: PulseSpacing.space4 + PulseSpacing.space1),
            ...(_entry ? _entryView(c) : _savedView(c)),
          ],
        ),
      ),
    );
  }

  List<Widget> _gapped(List<Widget> children) => [
    for (final (i, child) in children.indexed) ...[
      if (i > 0) const SizedBox(height: PulseSpacing.space4),
      child,
    ],
  ];

  Widget _heading(PulseColors c, String title, String lede) => Column(
    crossAxisAlignment: CrossAxisAlignment.start,
    children: [
      const PulseOverline('Garmin'),
      const SizedBox(height: PulseSpacing.space1),
      Semantics(
        header: true,
        child: Text(
          title,
          style: PulseTextStyle.body.style.copyWith(
            fontSize: 22,
            height: 28 / 22,
            fontWeight: FontWeight.w600,
            fontVariations: const [FontVariation('wght', 600)],
            color: c.ink,
          ),
        ),
      ),
      const SizedBox(height: PulseSpacing.space1),
      Text(lede, style: PulseTextStyle.body.style.copyWith(color: c.inkMuted)),
    ],
  );

  /// A `surface-2` box with `md` corners holding rows split by hairlines.
  Widget _box(PulseColors c, List<Widget> rows, {double vertical = 0}) =>
      Container(
        padding: EdgeInsets.symmetric(horizontal: 14, vertical: vertical),
        decoration: BoxDecoration(
          color: c.surface2,
          borderRadius: BorderRadius.circular(PulseRadius.md),
        ),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            for (final (i, row) in rows.indexed) ...[
              if (i > 0) const PulseDivider(),
              row,
            ],
          ],
        ),
      );

  Widget _note(PulseColors c, String text, {bool icon = false}) {
    final style = PulseRowText.subStyle(c).copyWith(height: 18 / 13);
    if (!icon) return Text(text, style: style);
    return Row(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Padding(
          padding: const EdgeInsets.only(top: 1),
          child: PulseIconView(PulseIcon.info, size: 16, color: c.inkMuted),
        ),
        const SizedBox(width: PulseSpacing.space2),
        Expanded(child: Text(text, style: style)),
      ],
    );
  }

  List<Widget> _entryView(PulseColors c) {
    const steps = [
      "Sign in to Garmin's developer portal with your Garmin account.",
      'Create a Personal API key for your own data.',
      'Copy it and paste it below.',
    ];
    final number = PulseTextStyle.metric.style.copyWith(
      fontSize: 15,
      height: 22 / 15,
      fontWeight: FontWeight.w600,
      fontVariations: const [FontVariation('wght', 600)],
      color: c.inkMuted,
    );
    final stepText = PulseTextStyle.body.style.copyWith(
      fontSize: 14,
      height: 20 / 14,
      color: c.ink,
    );
    return _gapped([
      _heading(
        c,
        'Add your Garmin key',
        "Pulse reads your watch through Garmin's Personal API, with a key that only you hold.",
      ),
      _box(c, vertical: PulseSpacing.space1, [
        for (final (i, step) in steps.indexed)
          Padding(
            padding: const EdgeInsets.symmetric(vertical: 10),
            child: Row(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                SizedBox(width: 24, child: Text('${i + 1}', style: number)),
                const SizedBox(width: 10),
                Expanded(child: Text(step, style: stepText)),
              ],
            ),
          ),
      ]),
      PulseTextField(
        label: 'Personal API key',
        controller: _key,
        error: _error != null,
        message: _error,
        autofocus: widget.autofocus,
        fill: (c) => c.bg,
        textStyle: PulseTextStyle.metric.style.copyWith(
          fontSize: 15,
          height: 22 / 15,
        ),
        keyboardType: TextInputType.visiblePassword,
        textInputAction: TextInputAction.done,
        onChanged: (_) {
          if (_error != null) setState(() => _error = null);
        },
        onSubmitted: (_) => _save(),
        trailing: Semantics(
          button: true,
          label: 'Paste the key',
          excludeSemantics: true,
          child: GestureDetector(
            behavior: HitTestBehavior.opaque,
            onTap: _paste,
            child: Text(
              'Paste',
              style: PulseTextStyle.body.style.copyWith(
                fontSize: 14,
                height: 20 / 14,
                fontWeight: FontWeight.w600,
                fontVariations: const [FontVariation('wght', 600)],
                color: c.inkMuted,
              ),
            ),
          ),
        ),
      ),
      _note(
        c,
        'Stored encrypted on your server. After you save it, Pulse shows only its last 4 characters. The first '
        'sync fetches 8 weeks.',
        icon: true,
      ),
      Row(
        children: [
          Expanded(
            child: PulseButton(
              label: 'Cancel',
              kind: PulseButtonKind.secondary,
              onPressed: _busy
                  ? null
                  : _status.connected
                  ? () => setState(() {
                      _entry = false;
                      _error = null;
                    })
                  : widget.onClose,
            ),
          ),
          const SizedBox(width: PulseSpacing.space2),
          Expanded(
            child: PulseButton(
              label: 'Save key',
              busy: _busy,
              onPressed: _save,
            ),
          ),
        ],
      ),
    ]);
  }

  List<Widget> _savedView(PulseColors c) {
    final key = _status.key;
    final expiry = key?.expiry;
    final expiring = expiry == GarminKeyExpiry.expiring;
    final expired = expiry == GarminKeyExpiry.expired;
    final daysLeft = key?.daysLeft;
    final row = PulseTextStyle.body.style.copyWith(
      fontSize: 14,
      height: 22 / 14,
      color: c.ink,
    );
    final value = row.copyWith(
      fontWeight: FontWeight.w600,
      fontVariations: const [FontVariation('wght', 600)],
    );
    Widget fact(String name, String text, {TextStyle? style}) => Padding(
      padding: const EdgeInsets.symmetric(vertical: PulseSpacing.space3),
      child: Row(
        children: [
          Expanded(child: Text(name, style: row)),
          Text(text, style: style ?? value),
        ],
      ),
    );
    final synced = _status.lastSyncedAt;
    final history = DateTime.tryParse(_status.historyFrom ?? '');
    return _gapped([
      _heading(
        c,
        'Garmin connected',
        'Pulse syncs every hour, and when you open the app.',
      ),
      if (expiring || expired)
        Container(
          padding: const EdgeInsets.symmetric(vertical: 12, horizontal: 14),
          decoration: BoxDecoration(
            color: expired ? c.muscleSoft : c.fuelSoft,
            borderRadius: BorderRadius.circular(PulseRadius.md),
          ),
          child: Semantics(
            container: true,
            liveRegion: true,
            child: Row(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Padding(
                  padding: const EdgeInsets.only(top: 1),
                  child: PulseIconView(
                    PulseIcon.alert,
                    size: 20,
                    color: expired ? c.stateLow : c.stateMid,
                  ),
                ),
                const SizedBox(width: PulseSpacing.space3),
                Expanded(
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Text(
                        expired
                            ? 'Your key has expired'
                            : switch (daysLeft) {
                                null => 'Your key expires soon',
                                <= 0 => 'Your key expires today',
                                1 => 'Your key expires tomorrow',
                                _ => 'Your key expires in $daysLeft days',
                              },
                        style: PulseRowText.titleStyle(c),
                      ),
                      const SizedBox(height: 2),
                      Text(
                        expired
                            ? "Syncing has stopped. Make a new one in Garmin's developer portal and replace it here."
                            : "Make a new one in Garmin's developer portal and replace it here, so syncing doesn't "
                                  'stop.',
                        style: PulseRowText.subStyle(c)
                            .copyWith(height: 18 / 13),
                      ),
                    ],
                  ),
                ),
              ],
            ),
          ),
        ),
      _box(c, [
        if (key != null)
          fact(
            'Key',
            '•••• ${key.last4}',
            style: PulseTextStyle.metric.style.copyWith(
              fontSize: 14,
              height: 22 / 14,
              fontWeight: FontWeight.w600,
              fontVariations: const [FontVariation('wght', 600)],
              color: c.ink,
            ),
          ),
        if (key?.expiresAt case final at?)
          fact(
            expired ? 'Expired' : 'Expires',
            dayMonthYear(at),
            style: value.copyWith(
              color: expired
                  ? c.stateLow
                  : expiring
                  ? c.stateMid
                  : c.ink,
            ),
          ),
        fact(
          'Last sync',
          synced == null ? 'Not yet' : agoLabel(synced, widget.now),
        ),
        if (history != null) fact('History', 'Since ${dayMonth(history)}'),
      ]),
      Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          PulseButton(
            label: 'Replace key',
            kind: expiring || expired
                ? PulseButtonKind.primary
                : PulseButtonKind.secondary,
            onPressed: _busy
                ? null
                : () => setState(() {
                    _entry = true;
                    _error = null;
                  }),
          ),
          const SizedBox(height: PulseSpacing.space2),
          PulseButton(
            label: 'Disconnect Garmin',
            kind: PulseButtonKind.ghost,
            color: (c) => c.stateLow,
            onPressed: _busy ? null : _disconnect,
          ),
          if (_error case final error?) ...[
            const SizedBox(height: PulseSpacing.space2),
            Text(
              error,
              style: PulseRowText.subStyle(
                c,
                c.stateLow,
              ).copyWith(height: 18 / 13),
            ),
          ],
        ],
      ),
      _note(
        c,
        'Disconnecting deletes the key. Activities and days already synced stay until you delete them.',
      ),
    ]);
  }
}
