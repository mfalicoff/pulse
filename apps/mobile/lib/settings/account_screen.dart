import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../api/api_client.dart';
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

  /// The account's name, when it has one.
  final String? name;
  final String email;

  /// When the password was last set, when the server says.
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
    name: account.name,
    email: account.email,
    passwordChanged: account.passwordChangedAt,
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
      onSaveProfile: (email, name) => ref
          .read(authProvider.notifier)
          .updateProfile(email: email, name: name),
      onChangePassword: (current, next) => ref
          .read(authProvider.notifier)
          .changePassword(current: current, next: next),
    );
  }
}

/// The profile field being changed on the account page.
enum ProfileField { name, email }

/// The account page (the `settings-account` card): the profile, the password, the server, and signing out. Name and
/// Email change in place, in a card like Change password's.
class AccountScreen extends StatefulWidget {
  const AccountScreen({
    super.key,
    required this.details,
    this.onOpenDevices,
    this.onSignOut,
    this.onSaveProfile,
    this.onChangePassword,
    this.changingPassword = false,
    this.initialCurrentPassword,
    this.initialNewPassword,
    this.focusNewPassword = false,
  });

  final AccountDetails details;
  final VoidCallback? onOpenDevices;
  final VoidCallback? onSignOut;

  /// Saves the email and the name (null for none); null leaves the profile read-only. Throws what the server refused.
  final Future<void> Function(String email, String? name)? onSaveProfile;

  /// Changes the password from the current one to a new one; null disables Save password. Throws what the server
  /// refused.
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

  /// What the server refused in Change password, under the field it concerns.
  String? _currentError;
  String? _nextError;

  /// The profile field being changed, its text and what the server refused.
  ProfileField? _editing;
  final _profile = TextEditingController();
  String? _profileError;
  bool _profileBusy = false;

  @override
  void dispose() {
    _current.dispose();
    _next.dispose();
    _nextFocus.dispose();
    _profile.dispose();
    super.dispose();
  }

  void _cancel() => setState(() {
    _changing = false;
    _current.clear();
    _next.clear();
    _currentError = null;
    _nextError = null;
  });

  Future<void> _save() async {
    final change = widget.onChangePassword;
    if (change == null || _busy) return;
    if (_next.text.length < 8) {
      setState(() => _nextError = 'Use at least 8 characters.');
      return;
    }
    setState(() {
      _busy = true;
      _currentError = null;
      _nextError = null;
    });
    try {
      await change(_current.text, _next.text);
      if (mounted) _cancel();
    } on Object catch (e) {
      if (!mounted) return;
      setState(() {
        switch (e) {
          case ApiException(code: 'invalid_credentials'):
            _currentError = 'This password is wrong.';
          case ApiException(code: 'too_many_attempts'):
            _currentError =
                'Too many wrong passwords. Wait a few minutes and try again.';
          case ApiException(isTransient: false):
            _nextError = 'Use 8 to 256 characters.';
          default:
            _nextError = _unreachable;
        }
      });
    } finally {
      if (mounted) setState(() => _busy = false);
    }
  }

  static const _unreachable =
      "Can't reach the server. Check this phone's connection and try again.";

  void _edit(ProfileField field) => setState(() {
    _editing = field;
    _profileError = null;
    _profile.text = switch (field) {
      ProfileField.name => widget.details.name ?? '',
      ProfileField.email => widget.details.email,
    };
  });

  void _cancelProfile() => setState(() {
    _editing = null;
    _profileError = null;
  });

  Future<void> _saveProfile() async {
    final save = widget.onSaveProfile;
    final field = _editing;
    if (save == null || field == null || _profileBusy) return;
    final d = widget.details;
    final text = _profile.text.trim();
    final problem = switch (field) {
      ProfileField.name when text.length > 100 => 'Use at most 100 characters.',
      ProfileField.email when !text.contains('@') =>
        'Type the email you want to sign in with.',
      _ => null,
    };
    if (problem != null) {
      setState(() => _profileError = problem);
      return;
    }
    setState(() {
      _profileBusy = true;
      _profileError = null;
    });
    try {
      await switch (field) {
        ProfileField.name => save(d.email, text.isEmpty ? null : text),
        ProfileField.email => save(text, d.name),
      };
      if (mounted) _cancelProfile();
    } on Object catch (e) {
      if (!mounted) return;
      setState(() {
        _profileError = switch (e) {
          ApiException(code: 'email_taken') =>
            'Another account already uses this email.',
          ApiException(isTransient: false) => switch (field) {
            ProfileField.name =>
              'Use up to 100 letters, spaces and punctuation.',
            ProfileField.email => 'Check this email address.',
          },
          _ => _unreachable,
        };
      });
    } finally {
      if (mounted) setState(() => _profileBusy = false);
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
        if (_editing case final field?)
          _ChangeProfile(
            field: field,
            controller: _profile,
            error: _profileError,
            busy: _profileBusy,
            onChanged: () {
              if (_profileError != null) setState(() => _profileError = null);
            },
            onCancel: _cancelProfile,
            onSave: _saveProfile,
          )
        else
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
                  onTap: widget.onSaveProfile == null
                      ? null
                      : () => _edit(ProfileField.name),
                ),
                SettingsRow(
                  title: 'Email',
                  value: d.email,
                  chevron: true,
                  verticalPadding: 15,
                  onTap: widget.onSaveProfile == null
                      ? null
                      : () => _edit(ProfileField.email),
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
            currentError: _currentError,
            nextError: _nextError,
            onEdited: () {
              if (_currentError != null || _nextError != null) {
                setState(() {
                  _currentError = null;
                  _nextError = null;
                });
              }
            },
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

/// Changing the name or the email in place: the Change password card's layout, with one field.
class _ChangeProfile extends StatelessWidget {
  const _ChangeProfile({
    required this.field,
    required this.controller,
    required this.error,
    required this.busy,
    required this.onChanged,
    required this.onCancel,
    required this.onSave,
  });

  final ProfileField field;
  final TextEditingController controller;
  final String? error;
  final bool busy;
  final VoidCallback onChanged;
  final VoidCallback onCancel;
  final VoidCallback onSave;

  @override
  Widget build(BuildContext context) {
    final c = context.pulseColors;
    final name = field == ProfileField.name;
    return SettingsCard(
      children: [
        Semantics(
          header: true,
          child: Text(
            name ? 'Change name' : 'Change email',
            style: SettingsText.title(c, size: 17),
          ),
        ),
        PulseTextField(
          label: name ? 'Name' : 'Email',
          controller: controller,
          autofocus: true,
          error: error != null,
          message: error,
          note: name ? null : 'You sign in with this email from now on.',
          keyboardType: name ? TextInputType.name : TextInputType.emailAddress,
          textCapitalization: name
              ? TextCapitalization.words
              : TextCapitalization.none,
          autofillHints: [name ? AutofillHints.name : AutofillHints.email],
          textInputAction: TextInputAction.done,
          onChanged: (_) => onChanged(),
          onSubmitted: (_) => onSave(),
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
              child: PulseButton(label: 'Save', busy: busy, onPressed: onSave),
            ),
          ],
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
    required this.currentError,
    required this.nextError,
    required this.onEdited,
    required this.onCancel,
    required this.onSave,
  });

  final TextEditingController current;
  final TextEditingController next;
  final FocusNode nextFocus;
  final bool autofocusNext;
  final bool busy;
  final String? currentError;
  final String? nextError;
  final VoidCallback onEdited;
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
          error: currentError,
          onChanged: (_) => onEdited(),
          onSubmitted: (_) => nextFocus.requestFocus(),
        ),
        PulseTextField(
          label: 'New password',
          controller: next,
          focusNode: nextFocus,
          autofocus: autofocusNext,
          obscure: true,
          error: nextError != null,
          message: nextError,
          note: 'At least 8 characters. Your other devices stay signed in.',
          textInputAction: TextInputAction.done,
          autofillHints: const [AutofillHints.newPassword],
          onChanged: (_) => onEdited(),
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
  const _CurrentPasswordField({
    required this.controller,
    this.error,
    this.onChanged,
    this.onSubmitted,
  });

  final TextEditingController controller;

  /// What the server refused, under the field in `state-low`, as [PulseTextField] shows it.
  final String? error;
  final ValueChanged<String>? onChanged;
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
              color: widget.error != null
                  ? c.stateLow
                  : _focus.hasFocus
                  ? c.focus
                  : Colors.transparent,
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
            onChanged: widget.onChanged,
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
        if (widget.error case final error?) ...[
          const SizedBox(height: 6),
          Semantics(
            liveRegion: true,
            child: Text(
              error,
              style: PulseTextStyle.label.style.copyWith(
                fontWeight: FontWeight.w400,
                fontVariations: const [FontVariation('wght', 400)],
                color: c.stateLow,
              ),
            ),
          ),
        ],
      ],
    );
  }
}
