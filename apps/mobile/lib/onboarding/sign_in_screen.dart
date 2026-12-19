import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../api/api_client.dart';
import '../auth/auth.dart';
import '../theme/pulse_theme.dart';
import '../widgets/pulse_controls.dart';
import 'onboarding_layout.dart';
import 'routes.dart';

/// Which field of a form has focus when it opens.
enum SignInField { email, password }

/// Why signing in failed, as the sign-in screen says it.
enum SignInProblem {
  /// The server refused the email and password; both fields are marked.
  wrongCredentials,

  /// The server couldn't be reached.
  unreachable,

  /// An email or a password is missing.
  missing,
}

/// "Sign in" (the sign-in card's sign-in states): email and password for the chosen server. "I have an invite code"
/// opens Create account. Signing in moves the app on by itself, as the router follows the sign-in state.
class SignInScreen extends ConsumerStatefulWidget {
  const SignInScreen({
    super.key,
    this.initialEmail,
    this.initialPassword,
    this.focus = SignInField.email,
    this.problem,
  });

  final String? initialEmail;
  final String? initialPassword;

  /// The field with focus when the screen opens.
  final SignInField focus;

  /// A problem to show from the start.
  final SignInProblem? problem;

  @override
  ConsumerState<SignInScreen> createState() => _SignInScreenState();
}

class _SignInScreenState extends ConsumerState<SignInScreen> {
  late final _email = TextEditingController(text: widget.initialEmail);
  late final _password = TextEditingController(text: widget.initialPassword);
  final _passwordFocus = FocusNode();
  late SignInProblem? _problem = widget.problem;
  bool _busy = false;

  @override
  void dispose() {
    _email.dispose();
    _password.dispose();
    _passwordFocus.dispose();
    super.dispose();
  }

  Future<void> _signIn() async {
    if (_busy) return;
    if (_email.text.trim().isEmpty || _password.text.isEmpty) {
      setState(() => _problem = SignInProblem.missing);
      return;
    }
    setState(() {
      _busy = true;
      _problem = null;
    });
    try {
      await ref
          .read(authProvider.notifier)
          .signIn(email: _email.text, password: _password.text);
    } on ApiException catch (e) {
      if (!mounted) return;
      setState(
        () => _problem = e.isTransient
            ? SignInProblem.unreachable
            : SignInProblem.wrongCredentials,
      );
    } on Object {
      if (!mounted) return;
      setState(() => _problem = SignInProblem.unreachable);
    } finally {
      if (mounted) setState(() => _busy = false);
    }
  }

  void _edited(String _) {
    if (_problem != null) setState(() => _problem = null);
  }

  @override
  Widget build(BuildContext context) {
    final auth = ref.watch(authProvider).value;
    final server = auth?.server;
    final problem = _problem;
    final wrong = problem == SignInProblem.wrongCredentials;
    final missing = problem == SignInProblem.missing;
    return OnboardingPage(
      back: 'Server',
      onBack: () => goBack(context, OnboardingRoutes.server),
      title: 'Sign in',
      lede: server == null ? '' : 'to ${serverLabel(server)}',
      footer: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          PulseButton(label: 'Sign in', busy: _busy, onPressed: _signIn),
          const SizedBox(height: PulseSpacing.space2),
          PulseButton(
            label: 'I have an invite code',
            kind: PulseButtonKind.ghost,
            onPressed: () => context.push(OnboardingRoutes.create),
          ),
        ],
      ),
      children: [
        if (wrong)
          PulseBanner.error(
            title: 'Email or password is wrong',
            message: 'Check both and try again.',
          )
        else if (problem == SignInProblem.unreachable)
          PulseBanner.error(
            title: server == null
                ? "Can't reach the server"
                : "Can't reach ${serverLabel(server)}",
            message: "Check this phone's connection and try again.",
          )
        else if (auth?.sessionExpired ?? false)
          PulseBanner.info(
            icon: PulseIcon.info,
            title: 'Signed out',
            message: 'This phone was signed out of your account. Sign in again to carry on.',
          ),
        PulseTextField(
          label: 'Email',
          controller: _email,
          autofocus: widget.focus == SignInField.email,
          error: wrong || (missing && _email.text.trim().isEmpty),
          keyboardType: TextInputType.emailAddress,
          textInputAction: TextInputAction.next,
          autofillHints: const [AutofillHints.email, AutofillHints.username],
          onChanged: _edited,
          onSubmitted: (_) => _passwordFocus.requestFocus(),
        ),
        PulseTextField(
          label: 'Password',
          controller: _password,
          focusNode: _passwordFocus,
          autofocus: widget.focus == SignInField.password,
          obscure: true,
          error: wrong || (missing && _password.text.isEmpty),
          textInputAction: TextInputAction.done,
          autofillHints: const [AutofillHints.password],
          onChanged: _edited,
          onSubmitted: (_) => _signIn(),
        ),
      ],
    );
  }
}
