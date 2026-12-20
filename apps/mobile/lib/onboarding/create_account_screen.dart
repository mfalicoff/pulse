import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../api/api_client.dart';
import '../auth/auth.dart';
import '../connect/routes.dart';
import '../theme/pulse_theme.dart';
import '../widgets/pulse_controls.dart';
import 'onboarding_layout.dart';
import 'routes.dart';

/// The fields of Create account.
enum CreateAccountField { invite, name, email, password }

/// The password rule from `docs/pulse/architecture.md`, "Multi-user": 8 to 256 characters.
const minPasswordLength = 8;
const maxPasswordLength = 256;

/// The longest name the server keeps (`contracts/openapi.yaml`, `Account.name`).
const maxNameLength = 100;

/// "Create your account" (the sign-in card's create states): joining a server with an invite code from its admin,
/// or, on a server with no accounts yet, creating its first account, which becomes the admin and needs no invite.
/// Creating the account signs this phone in, and the router moves on by itself.
class CreateAccountScreen extends ConsumerStatefulWidget {
  const CreateAccountScreen({
    super.key,
    this.first = false,
    this.initialInvite,
    this.initialName,
    this.initialEmail,
    this.initialPassword,
    this.focus,
    this.inviteRefused = false,
  });

  /// The server waits for its first account.
  final bool first;

  final String? initialInvite;
  final String? initialName;
  final String? initialEmail;
  final String? initialPassword;

  /// The field with focus when the screen opens; by default the first one.
  final CreateAccountField? focus;

  /// Show from the start that the server refused the invite code.
  final bool inviteRefused;

  @override
  ConsumerState<CreateAccountScreen> createState() =>
      _CreateAccountScreenState();
}

class _CreateAccountScreenState extends ConsumerState<CreateAccountScreen> {
  late final _invite = TextEditingController(text: widget.initialInvite);
  late final _name = TextEditingController(text: widget.initialName);
  late final _email = TextEditingController(text: widget.initialEmail);
  late final _password = TextEditingController(text: widget.initialPassword);
  final _nameFocus = FocusNode();
  final _emailFocus = FocusNode();
  final _passwordFocus = FocusNode();

  /// The message under each field the server or the form refused.
  late Map<CreateAccountField, String> _errors = {
    if (widget.inviteRefused) CreateAccountField.invite: _inviteRefused,
  };

  /// The server couldn't be reached.
  bool _unreachable = false;
  bool _busy = false;

  static const _inviteRefused =
      "This invite has expired or was already used. Ask the server's admin for a new one.";

  @override
  void dispose() {
    _invite.dispose();
    _name.dispose();
    _email.dispose();
    _password.dispose();
    _nameFocus.dispose();
    _emailFocus.dispose();
    _passwordFocus.dispose();
    super.dispose();
  }

  Map<CreateAccountField, String> _check() => {
    if (!widget.first && _invite.text.trim().isEmpty)
      CreateAccountField.invite:
          "Type the invite code from the server's admin.",
    if (_name.text.trim().length > maxNameLength)
      CreateAccountField.name: 'Use at most $maxNameLength characters.',
    if (!_email.text.contains('@') || _email.text.trim().length < 3)
      CreateAccountField.email: 'Type the email you want to sign in with.',
    if (_password.text.length < minPasswordLength)
      CreateAccountField.password:
          'Use at least $minPasswordLength characters.',
    if (_password.text.length > maxPasswordLength)
      CreateAccountField.password: 'Use at most $maxPasswordLength characters.',
  };

  Future<void> _create() async {
    if (_busy) return;
    final problems = _check();
    if (problems.isNotEmpty) {
      setState(() {
        _errors = problems;
        _unreachable = false;
      });
      return;
    }
    setState(() {
      _busy = true;
      _errors = {};
      _unreachable = false;
    });
    try {
      await ref
          .read(authProvider.notifier)
          .register(
            email: _email.text,
            password: _password.text,
            name: _name.text,
            inviteCode: widget.first ? null : _invite.text,
          );
      // A new account starts by connecting its data, as the welcome card leads on to the connect card.
      if (mounted) GoRouter.maybeOf(context)?.go(ConnectRoutes.connect);
    } on ApiException catch (e) {
      if (!mounted) return;
      setState(() {
        if (e.isTransient) {
          _unreachable = true;
        } else {
          _errors = _refused(e);
        }
      });
    } on Object {
      if (!mounted) return;
      setState(() => _unreachable = true);
    } finally {
      if (mounted) setState(() => _busy = false);
    }
  }

  /// What the server refused, by field.
  Map<CreateAccountField, String> _refused(ApiException e) {
    switch (e.code) {
      case 'invalid_invite':
        return {CreateAccountField.invite: _inviteRefused};
      case 'email_taken':
        return {
          CreateAccountField.email: 'An account already uses this email. Sign in instead, or use another email.',
        };
    }
    final fields = {for (final f in e.error.fields ?? const []) f.field};
    return {
      if (fields.contains('name'))
        CreateAccountField.name:
            'Use up to $maxNameLength letters, spaces and punctuation.',
      if (fields.contains('email'))
        CreateAccountField.email: 'Check this email address.',
      if (fields.contains('password'))
        CreateAccountField.password:
            'Use $minPasswordLength to $maxPasswordLength characters.',
      if (fields.contains('invite_code'))
        CreateAccountField.invite: _inviteRefused,
      if (fields.isEmpty) CreateAccountField.email: "The server couldn't create this account. Check each field and try again.",
    };
  }

  void _edited(CreateAccountField field) {
    if (_errors.containsKey(field) || _unreachable) {
      setState(() {
        _errors = {..._errors}..remove(field);
        _unreachable = false;
      });
    }
  }

  @override
  Widget build(BuildContext context) {
    final server = ref.watch(authProvider).value?.server;
    final first = widget.first;
    final focus =
        widget.focus ??
        (first ? CreateAccountField.name : CreateAccountField.invite);
    return OnboardingPage(
      back: first ? 'Server' : 'Sign in',
      onBack: () => goBack(
        context,
        first ? OnboardingRoutes.server : OnboardingRoutes.signIn,
      ),
      title: 'Create your account',
      lede: !first
          ? "Your invite code came from the server's admin."
          : server == null
          ? ''
          : 'to ${serverLabel(server)}',
      footer: PulseButton(
        label: 'Create account',
        busy: _busy,
        onPressed: _create,
      ),
      children: [
        if (_unreachable)
          PulseBanner.error(
            title: server == null
                ? "Can't reach the server"
                : "Can't reach ${serverLabel(server)}",
            message: "Check this phone's connection and try again.",
          ),
        if (first)
          PulseBanner.info(
            icon: PulseIcon.info,
            title: "You're the first one here",
            message:
                'The first account on a new server is its admin. The admin creates invites and sees who syncs, never '
                "anyone's health data.",
          )
        else
          PulseTextField(
            label: 'Invite code',
            controller: _invite,
            autofocus: focus == CreateAccountField.invite,
            numerals: true,
            error: _errors.containsKey(CreateAccountField.invite),
            message: _errors[CreateAccountField.invite],
            textCapitalization: TextCapitalization.characters,
            textInputAction: TextInputAction.next,
            onChanged: (_) => _edited(CreateAccountField.invite),
            onSubmitted: (_) => _nameFocus.requestFocus(),
          ),
        PulseTextField(
          label: 'Name',
          controller: _name,
          focusNode: _nameFocus,
          autofocus: focus == CreateAccountField.name,
          error: _errors.containsKey(CreateAccountField.name),
          message: _errors[CreateAccountField.name],
          textCapitalization: TextCapitalization.words,
          textInputAction: TextInputAction.next,
          autofillHints: const [AutofillHints.name],
          onChanged: (_) => _edited(CreateAccountField.name),
          onSubmitted: (_) => _emailFocus.requestFocus(),
        ),
        PulseTextField(
          label: 'Email',
          controller: _email,
          focusNode: _emailFocus,
          autofocus: focus == CreateAccountField.email,
          error: _errors.containsKey(CreateAccountField.email),
          message: _errors[CreateAccountField.email],
          keyboardType: TextInputType.emailAddress,
          textInputAction: TextInputAction.next,
          autofillHints: const [AutofillHints.email],
          onChanged: (_) => _edited(CreateAccountField.email),
          onSubmitted: (_) => _passwordFocus.requestFocus(),
        ),
        PulseTextField(
          label: 'Password',
          controller: _password,
          focusNode: _passwordFocus,
          autofocus: focus == CreateAccountField.password,
          obscure: true,
          error: _errors.containsKey(CreateAccountField.password),
          message: _errors[CreateAccountField.password],
          note: 'At least $minPasswordLength characters.',
          textInputAction: TextInputAction.done,
          autofillHints: const [AutofillHints.newPassword],
          onChanged: (_) => _edited(CreateAccountField.password),
          onSubmitted: (_) => _create(),
        ),
      ],
    );
  }
}
