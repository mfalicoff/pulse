import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../api/api_client.dart';
import '../auth/auth.dart';
import '../onboarding/onboarding_layout.dart';
import '../theme/motion.dart';
import '../theme/pulse_theme.dart';
import '../widgets/draft_icons.dart';
import '../widgets/pulse_controls.dart';
import '../widgets/pulse_icon.dart';
import 'routes.dart';
import 'settings_ui.dart';

/// Why deleting the account failed, as the screen says it.
enum DeleteProblem {
  /// The password is wrong (`invalid_credentials`).
  wrongPassword,

  /// The admin can't delete their account while other accounts are on the server (`admin_has_members`).
  adminHasMembers,

  /// The server couldn't be reached, or failed.
  unreachable,
}

/// Delete account (the `settings-delete` card): what is deleted, the export first, and the password to confirm.
/// Deleting signs every device out, so the phone forgets its session and the router goes back to sign-in.
class DeleteAccountRoute extends ConsumerStatefulWidget {
  const DeleteAccountRoute({super.key});

  @override
  ConsumerState<DeleteAccountRoute> createState() => _DeleteAccountRouteState();
}

class _DeleteAccountRouteState extends ConsumerState<DeleteAccountRoute> {
  bool _busy = false;
  DeleteProblem? _problem;

  Future<void> _delete(String password) async {
    if (_busy) return;
    if (password.isEmpty) {
      setState(() => _problem = DeleteProblem.wrongPassword);
      return;
    }
    setState(() {
      _busy = true;
      _problem = null;
    });
    try {
      await ref
          .read(apiProvider)
          .deleteAccount(DeleteAccountRequest(password: password));
    } on ApiException catch (e) {
      if (!mounted) return;
      setState(() {
        _busy = false;
        _problem = switch (e.error.code) {
          'invalid_credentials' => DeleteProblem.wrongPassword,
          'admin_has_members' => DeleteProblem.adminHasMembers,
          _ => DeleteProblem.unreachable,
        };
      });
      return;
    } on Object {
      if (!mounted) return;
      setState(() {
        _busy = false;
        _problem = DeleteProblem.unreachable;
      });
      return;
    }
    // The server signed every device out; the phone forgets its session too, and the router leaves for sign-in.
    await ref.read(authProvider.notifier).signOut();
  }

  @override
  Widget build(BuildContext context) {
    final admin = ref.watch(authProvider).value?.account?.isAdmin ?? false;
    return DeleteAccountScreen(
      admin: admin,
      busy: _busy,
      problem: _problem,
      onEdited: () {
        if (_problem != null) setState(() => _problem = null);
      },
      onExport: () => context.push(SettingsRoutes.export),
      onDelete: _delete,
    );
  }
}

/// The delete account screen (the `settings-delete` card).
class DeleteAccountScreen extends StatefulWidget {
  const DeleteAccountScreen({
    super.key,
    required this.admin,
    this.initialPassword,
    this.autofocus = true,
    this.busy = false,
    this.problem,
    this.onEdited,
    this.onExport,
    this.onDelete,
  });

  /// The signed-in account is the server's admin: it is warned.
  final bool admin;
  final String? initialPassword;
  final bool autofocus;
  final bool busy;
  final DeleteProblem? problem;
  final VoidCallback? onEdited;
  final VoidCallback? onExport;

  /// Deletes the account with the password typed.
  final ValueChanged<String>? onDelete;

  @override
  State<DeleteAccountScreen> createState() => _DeleteAccountScreenState();
}

class _DeleteAccountScreenState extends State<DeleteAccountScreen> {
  late final _password = TextEditingController(text: widget.initialPassword);

  @override
  void dispose() {
    _password.dispose();
    super.dispose();
  }

  void _submit() => widget.onDelete?.call(_password.text);

  @override
  Widget build(BuildContext context) {
    final c = context.pulseColors;
    final problem = widget.problem;
    final wrong = problem == DeleteProblem.wrongPassword;
    final error = switch (problem) {
      DeleteProblem.adminHasMembers => "Other accounts are still on this server, so the admin's account can't be deleted yet.",
      DeleteProblem.unreachable =>
        "Couldn't reach the server. Nothing was deleted; try again.",
      _ => null,
    };
    return SettingsPage(
      back: 'Settings',
      onBack: () => goBack(context, SettingsRoutes.settings),
      title: 'Delete account',
      footer: PulseButton(
        label: 'Delete my account',
        kind: PulseButtonKind.danger,
        busy: widget.busy,
        onPressed: widget.onDelete == null ? null : _submit,
      ),
      children: [
        SettingsBanner(
          color: (c) => c.muscleSoft,
          icon: PulseIconView(PulseIcon.alert, size: 20, color: c.stateLow),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Text("This can't be undone", style: SettingsText.title(c)),
              const SizedBox(height: 2),
              Text(
                'Every row and file of yours on this server is deleted: days, scores, activities, FIT files, '
                'food, check-ins, cycle data, routines and keys.',
                style: SettingsText.sub(c),
              ),
            ],
          ),
        ),
        SettingsList(
          children: [
            SettingsRow(
              leading: const SettingsIconTile(
                icon: DraftIconView(DraftIcon.download),
              ),
              title: 'Export your data first',
              subtitle: 'Keep a copy as JSON and FIT files',
              onTap: widget.onExport,
              chevron: false,
            ),
          ],
        ),
        _ConfirmPasswordField(
          controller: _password,
          autofocus: widget.autofocus,
          error: wrong,
          message: wrong ? "That password isn't right." : null,
          onChanged: (_) => widget.onEdited?.call(),
          onSubmitted: (_) => _submit(),
        ),
        if (widget.admin || error != null)
          Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              if (widget.admin)
                const SettingsNote(
                  "You're the server's admin. Delete your account only after another admin exists, or the "
                  'server keeps running without one.',
                ),
              if (widget.admin && error != null)
                const SizedBox(height: PulseSpacing.space2),
              if (error != null)
                Semantics(
                  liveRegion: true,
                  child: Text(
                    error,
                    style: SettingsText.sub(c, color: c.stateLow),
                  ),
                ),
            ],
          ),
      ],
    );
  }
}

/// The password field of the card: [PulseTextField]'s look, with no Show button.
class _ConfirmPasswordField extends StatefulWidget {
  const _ConfirmPasswordField({
    required this.controller,
    required this.autofocus,
    required this.error,
    this.message,
    this.onChanged,
    this.onSubmitted,
  });

  final TextEditingController controller;
  final bool autofocus;
  final bool error;
  final String? message;
  final ValueChanged<String>? onChanged;
  final ValueChanged<String>? onSubmitted;

  @override
  State<_ConfirmPasswordField> createState() => _ConfirmPasswordFieldState();
}

class _ConfirmPasswordFieldState extends State<_ConfirmPasswordField> {
  final _focus = FocusNode();

  @override
  void initState() {
    super.initState();
    _focus.addListener(_changed);
    final controller = widget.controller;
    if (controller.text.isNotEmpty && !controller.selection.isValid) {
      controller.selection = TextSelection.collapsed(
        offset: controller.text.length,
      );
    }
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
    final border = widget.error
        ? c.stateLow
        : _focus.hasFocus
        ? c.focus
        : Colors.transparent;
    final label = PulseTextStyle.label.style.copyWith(
      fontWeight: FontWeight.w600,
      fontVariations: const [FontVariation('wght', 600)],
      color: c.inkMuted,
    );
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      mainAxisSize: MainAxisSize.min,
      children: [
        Text('Your password, to confirm', style: label),
        const SizedBox(height: 6),
        AnimatedContainer(
          duration: context.pulseMotion.duration(PulseDurations.instant),
          height: PulseTextField.height,
          padding: const EdgeInsets.symmetric(horizontal: 14),
          decoration: BoxDecoration(
            color: c.surface2,
            borderRadius: BorderRadius.circular(PulseRadius.md),
            border: Border.all(color: border, width: 2),
          ),
          child: TextField(
            controller: widget.controller,
            focusNode: _focus,
            autofocus: widget.autofocus,
            obscureText: true,
            obscuringCharacter: '•',
            enableSuggestions: false,
            autocorrect: false,
            textInputAction: TextInputAction.done,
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
        if (widget.message case final message?) ...[
          const SizedBox(height: 6),
          Semantics(
            liveRegion: true,
            child: Text(message, style: SettingsText.sub(c, color: c.stateLow)),
          ),
        ],
      ],
    );
  }
}
