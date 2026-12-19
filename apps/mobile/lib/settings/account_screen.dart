import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../auth/auth.dart';
import '../onboarding/onboarding_layout.dart';
import '../theme/motion.dart';
import '../theme/pulse_theme.dart';
import '../widgets/pulse_controls.dart';
import 'routes.dart';
import 'settings_ui.dart';

const _months = [
  'Jan',
  'Feb',
  'Mar',
  'Apr',
  'May',
  'Jun',
  'Jul',
  'Aug',
  'Sep',
  'Oct',
  'Nov',
  'Dec',
];

/// `23 Oct`, in the phone's time zone.
String dayMonth(DateTime t) {
  final local = t.toLocal();
  return '${local.day} ${_months[local.month - 1]}';
}

/// `23 Oct 2026`, in the phone's time zone.
String dayMonthYear(DateTime t) => '${dayMonth(t)} ${t.toLocal().year}';

/// What the account page shows. A value that isn't known is null and left out.
@immutable
class AccountDetails {
  const AccountDetails({
    this.name,
    required this.email,
    this.passwordChanged,
    this.devices,
    required this.server,
    required this.memberSince,
    required this.admin,
  });

  /// The account's name; the server doesn't keep one yet.
  final String? name;
  final String email;

  /// When the password last changed; the server doesn't say yet.
  final DateTime? passwordChanged;
  final int? devices;

  /// The server, as `pulse.example.net`.
  final String server;
  final DateTime memberSince;
  final bool admin;
}

/// The signed-in account's details, with the number of devices when the server can be read.
final accountDetailsProvider = FutureProvider.autoDispose<AccountDetails?>((
  ref,
) async {
  final auth = await ref.watch(authProvider.future);
  final account = auth.account;
  final server = auth.server;
  if (account == null || server == null) return null;
  int? devices;
  try {
    devices = (await ref.watch(apiProvider).listDevices()).devices.length;
  } on Exception {
    devices = null;
  }
  return AccountDetails(
    email: account.email,
    devices: devices,
    server: serverLabel(server),
    memberSince: account.createdAt,
    admin: account.isAdmin,
  );
});

/// Settings: account, loaded from the signed-in session.
class AccountRoute extends ConsumerWidget {
  const AccountRoute({super.key});

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final details = ref.watch(accountDetailsProvider).value;
    if (details == null) return const Scaffold();
    return AccountScreen(
      details: details,
      onOpenDevices: () => context.push(SettingsRoutes.devices),
      onSignOut: () => ref.read(authProvider.notifier).signOut(),
      // TODO(follow-up): the server has no endpoint to change a password yet; Save stays disabled until it does.
      onChangePassword: null,
    );
  }
}

/// The account page (the `settings-account` card): the profile, the password, the server, and signing out.
class AccountScreen extends StatefulWidget {
  const AccountScreen({
    super.key,
    required this.details,
    this.onOpenDevices,
    this.onSignOut,
    this.onChangePassword,
    this.changingPassword = false,
    this.initialCurrentPassword,
    this.initialNewPassword,
    this.focusNewPassword = false,
  });

  final AccountDetails details;
  final VoidCallback? onOpenDevices;
  final VoidCallback? onSignOut;

  /// Changes the password from the current one to a new one; null disables Save password.
  final Future<void> Function(String current, String next)? onChangePassword;

  /// Opens with the Change password form.
  final bool changingPassword;
  final String? initialCurrentPassword;
  final String? initialNewPassword;

  /// Opens with the new password focused.
  final bool focusNewPassword;

  @override
  State<AccountScreen> createState() => _AccountScreenState();
}

class _AccountScreenState extends State<AccountScreen> {
  late bool _changing = widget.changingPassword;
  late final _current = TextEditingController(
    text: widget.initialCurrentPassword,
  );
  late final _next = TextEditingController(text: widget.initialNewPassword);
  final _nextFocus = FocusNode();
  bool _busy = false;

  @override
  void dispose() {
    _current.dispose();
    _next.dispose();
    _nextFocus.dispose();
    super.dispose();
  }

  void _cancel() => setState(() {
    _changing = false;
    _current.clear();
    _next.clear();
  });

  Future<void> _save() async {
    final change = widget.onChangePassword;
    if (change == null || _busy || _next.text.length < 8) return;
    setState(() => _busy = true);
    try {
      await change(_current.text, _next.text);
      if (mounted) _cancel();
    } finally {
      if (mounted) setState(() => _busy = false);
    }
  }

  @override
  Widget build(BuildContext context) {
    final d = widget.details;
    return SettingsPage(
      back: 'Settings',
      onBack: () => goBack(context, SettingsRoutes.settings),
      title: 'Account',
      footer: PulseButton(
        label: 'Sign out of this phone',
        kind: PulseButtonKind.secondary,
        onPressed: widget.onSignOut,
      ),
      children: [
        SettingsSection(
          title: 'Profile',
          child: SettingsList(
            children: [
              // The card's rows are at least 24 points tall inside their padding: 15 around a 22-point line.
              SettingsRow(
                title: 'Name',
                value: d.name,
                chevron: true,
                verticalPadding: 15,
              ),
              SettingsRow(
                title: 'Email',
                value: d.email,
                chevron: true,
                verticalPadding: 15,
              ),
            ],
          ),
        ),
        if (_changing)
          _ChangePassword(
            current: _current,
            next: _next,
            nextFocus: _nextFocus,
            autofocusNext: widget.focusNewPassword,
            busy: _busy,
            onCancel: _cancel,
            onSave: widget.onChangePassword == null ? null : _save,
          )
        else
          SettingsSection(
            title: 'Security',
            child: SettingsList(
              children: [
                SettingsRow(
                  title: 'Password',
                  subtitle: d.passwordChanged == null
                      ? null
                      : 'Changed ${dayMonth(d.passwordChanged!)}',
                  value: 'Change',
                  onTap: () => setState(() => _changing = true),
                ),
                SettingsRow(
                  title: 'Devices',
                  subtitle: "Where you're signed in",
                  value: d.devices?.toString(),
                  onTap: widget.onOpenDevices,
                  chevron: true,
                ),
              ],
            ),
          ),
        SettingsSection(
          title: 'Server',
          child: SettingsList(
            children: [
              SettingsRow(
                title: d.server,
                subtitle: 'Member since ${dayMonthYear(d.memberSince)}',
                trailing: SettingsBadge(d.admin ? 'Admin' : 'Member'),
              ),
            ],
          ),
        ),
      ],
    );
  }
}

class _ChangePassword extends StatelessWidget {
  const _ChangePassword({
    required this.current,
    required this.next,
    required this.nextFocus,
    required this.autofocusNext,
    required this.busy,
    required this.onCancel,
    required this.onSave,
  });

  final TextEditingController current;
  final TextEditingController next;
  final FocusNode nextFocus;
  final bool autofocusNext;
  final bool busy;
  final VoidCallback onCancel;
  final VoidCallback? onSave;

  @override
  Widget build(BuildContext context) {
    final c = context.pulseColors;
    return SettingsCard(
      children: [
        Semantics(
          header: true,
          child: Text(
            'Change password',
            style: SettingsText.title(c, size: 17),
          ),
        ),
        _CurrentPasswordField(
          controller: current,
          onSubmitted: (_) => nextFocus.requestFocus(),
        ),
        PulseTextField(
          label: 'New password',
          controller: next,
          focusNode: nextFocus,
          autofocus: autofocusNext,
          obscure: true,
          note: 'At least 8 characters. Your other devices stay signed in.',
          textInputAction: TextInputAction.done,
          autofillHints: const [AutofillHints.newPassword],
          onSubmitted: (_) => onSave?.call(),
        ),
        Row(
          children: [
            Expanded(
              child: PulseButton(
                label: 'Cancel',
                kind: PulseButtonKind.secondary,
                onPressed: onCancel,
              ),
            ),
            const SizedBox(width: PulseSpacing.space2),
            Expanded(
              child: PulseButton(
                label: 'Save password',
                busy: busy,
                onPressed: onSave,
              ),
            ),
          ],
        ),
      ],
    );
  }
}

/// The current password: a [PulseTextField]'s well, always hidden, without its Show button (the card has none
/// here).
class _CurrentPasswordField extends StatefulWidget {
  const _CurrentPasswordField({required this.controller, this.onSubmitted});

  final TextEditingController controller;
  final ValueChanged<String>? onSubmitted;

  @override
  State<_CurrentPasswordField> createState() => _CurrentPasswordFieldState();
}

class _CurrentPasswordFieldState extends State<_CurrentPasswordField> {
  final _focus = FocusNode();

  @override
  void initState() {
    super.initState();
    _focus.addListener(_changed);
  }

  @override
  void dispose() {
    _focus
      ..removeListener(_changed)
      ..dispose();
    super.dispose();
  }

  void _changed() => setState(() {});

  @override
  Widget build(BuildContext context) {
    final c = context.pulseColors;
    final label = PulseTextStyle.label.style.copyWith(
      fontWeight: FontWeight.w600,
      fontVariations: const [FontVariation('wght', 600)],
      color: c.inkMuted,
    );
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      mainAxisSize: MainAxisSize.min,
      children: [
        Text('Current password', style: label),
        const SizedBox(height: 6),
        AnimatedContainer(
          duration: context.pulseMotion.duration(PulseDurations.instant),
          height: PulseTextField.height,
          padding: const EdgeInsets.symmetric(horizontal: 14),
          decoration: BoxDecoration(
            color: c.surface2,
            borderRadius: BorderRadius.circular(PulseRadius.md),
            border: Border.all(
              color: _focus.hasFocus ? c.focus : Colors.transparent,
              width: 2,
            ),
          ),
          child: TextField(
            controller: widget.controller,
            focusNode: _focus,
            obscureText: true,
            obscuringCharacter: '•',
            enableSuggestions: false,
            autocorrect: false,
            textInputAction: TextInputAction.next,
            autofillHints: const [AutofillHints.password],
            onSubmitted: widget.onSubmitted,
            style: PulseTextStyle.body.style.copyWith(
              fontSize: 16,
              height: 22 / 16,
              letterSpacing: 16 * 0.2,
              color: c.ink,
            ),
            cursorColor: c.ink,
            cursorHeight: 20,
            textAlignVertical: TextAlignVertical.center,
            decoration: const InputDecoration.collapsed(hintText: null),
          ),
        ),
      ],
    );
  }
}
