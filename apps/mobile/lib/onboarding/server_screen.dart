import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../api/api.g.dart' show ServerStatus;
import '../api/api_client.dart' show NetworkException;
import '../auth/auth.dart';
import '../theme/pulse_theme.dart';
import '../widgets/pulse_controls.dart';
import 'onboarding_layout.dart';
import 'routes.dart';

/// Why a server address didn't work, as the server screen words it.
enum ServerProblem {
  empty(
    "Type your server's address, such as pulse.example.net. "
    'Ask whoever hosts Pulse for it.',
  ),
  invalid("That isn't a web address. It looks like pulse.example.net."),
  unsupportedScheme('Use an address that starts with https:// or http://.'),
  extraParts('Leave out anything after ? or # in the address.'),
  unreachable(
    "Can't reach this address. Check how it's typed, and that this phone is on the same network or VPN as the "
    'server.',
  ),
  untrusted(
    "This server's certificate isn't trusted. Check the address, or ask whoever hosts Pulse to fix its "
    'certificate.',
  ),
  notPulse(
    "Something answers at this address, but it isn't a Pulse server. Check the address with whoever hosts it.",
  );

  const ServerProblem(this.message);

  final String message;

  /// The problem behind [error], thrown by [AuthController.checkServer]. A failed TLS handshake is an untrusted
  /// certificate; anything else is taken as a server that couldn't be reached.
  static ServerProblem of(Object error) => switch (error) {
    ServerAddressException(problem: ServerAddressProblem.empty) => empty,
    ServerAddressException(problem: ServerAddressProblem.invalid) => invalid,
    ServerAddressException(problem: ServerAddressProblem.unsupportedScheme) =>
      unsupportedScheme,
    ServerAddressException(problem: ServerAddressProblem.extraParts) =>
      extraParts,
    NotPulseServerException() => notPulse,
    NetworkException(reason: 'tls') => untrusted,
    _ => unreachable,
  };
}

/// A server the screen found at the typed address.
class FoundServer {
  const FoundServer(this.address, this.status);

  final Uri address;
  final ServerStatus status;
}

/// "Your Pulse server" (the sign-in card's server states): the address of the server to use. The screen looks the
/// address up as it's typed and says when it finds a Pulse server; Continue chooses it and goes on to sign in, or to
/// create the first account when the server has none yet.
class ServerScreen extends ConsumerStatefulWidget {
  const ServerScreen({
    super.key,
    this.initialAddress,
    this.found,
    this.problem,
  });

  /// The address to start with. Defaults to the last chosen server.
  final String? initialAddress;

  /// The server already found at [initialAddress], so the screen doesn't look it up again.
  final FoundServer? found;

  /// A problem to show from the start.
  final ServerProblem? problem;

  /// How long typing pauses before the screen looks the address up.
  static const lookupDelay = Duration(milliseconds: 600);

  @override
  ConsumerState<ServerScreen> createState() => _ServerScreenState();
}

class _ServerScreenState extends ConsumerState<ServerScreen> {
  final _address = TextEditingController();
  FoundServer? _found;
  ServerProblem? _problem;
  bool _busy = false;
  Timer? _lookup;

  /// Each lookup's number; a lookup answers only if no newer one started.
  int _generation = 0;

  @override
  void initState() {
    super.initState();
    _found = widget.found;
    _problem = widget.problem;
    final initial =
        widget.initialAddress ??
        switch (ref.read(authProvider).value?.server) {
          final server? => server.toString(),
          null => null,
        };
    if (initial != null) {
      _address.text = initial;
      if (_found == null && _problem == null) _scheduleLookup(Duration.zero);
    }
  }

  @override
  void dispose() {
    _lookup?.cancel();
    _address.dispose();
    super.dispose();
  }

  void _changed(String _) {
    setState(() {
      _found = null;
      _problem = null;
    });
    _scheduleLookup(ServerScreen.lookupDelay);
  }

  void _scheduleLookup(Duration delay) {
    _lookup?.cancel();
    _lookup = Timer(delay, _lookUp);
  }

  /// Looks the typed address up quietly: a found server shows, a problem waits until Continue.
  Future<void> _lookUp() async {
    final text = _address.text;
    final generation = ++_generation;
    try {
      final (address, status) = await ref
          .read(authProvider.notifier)
          .checkServer(text);
      if (!mounted || generation != _generation) return;
      setState(() => _found = FoundServer(address, status));
    } on Object {
      // Said on Continue, not while typing.
    }
  }

  Future<void> _continue() async {
    if (_busy) return;
    _lookup?.cancel();
    ++_generation;
    setState(() {
      _busy = true;
      _problem = null;
    });
    try {
      final status = await ref
          .read(authProvider.notifier)
          .chooseServer(_address.text);
      if (!mounted) return;
      setState(() => _busy = false);
      unawaited(
        context.push(
          status.setupRequired
              ? OnboardingRoutes.createFirst
              : OnboardingRoutes.signIn,
        ),
      );
    } on Object catch (error) {
      if (!mounted) return;
      setState(() {
        _busy = false;
        _found = null;
        _problem = ServerProblem.of(error);
      });
    }
  }

  @override
  Widget build(BuildContext context) {
    final colors = context.pulseColors;
    final found = _found;
    return OnboardingPage(
      back: 'Welcome',
      onBack: () => goBack(context, OnboardingRoutes.welcome),
      title: 'Your Pulse server',
      lede: 'Pulse runs on a server that you or someone you trust hosts. Ask them for its address.',
      footer: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Text(
            'Your data stays on this server. Pulse has no cloud of its own.',
            textAlign: TextAlign.center,
            style: PulseTextStyle.label.style.copyWith(
              fontWeight: FontWeight.w400,
              fontVariations: const [FontVariation('wght', 400)],
              color: colors.inkMuted,
            ),
          ),
          const SizedBox(height: PulseSpacing.space3),
          PulseButton(label: 'Continue', busy: _busy, onPressed: _continue),
        ],
      ),
      children: [
        PulseTextField(
          label: 'Server address',
          controller: _address,
          autofocus: true,
          error: _problem != null,
          message: _problem?.message,
          keyboardType: TextInputType.url,
          textInputAction: TextInputAction.go,
          autofillHints: const [AutofillHints.url],
          onChanged: _changed,
          onSubmitted: (_) => _continue(),
        ),
        if (found != null)
          PulseBanner.info(
            icon: PulseIcon.check,
            gap: 0,
            title: 'Pulse server found',
            message: found.status.setupRequired
                ? '${serverLabel(found.address)} · a new server: create its first account'
                : '${serverLabel(found.address)} · sign in or join with an invite',
          ),
      ],
    );
  }
}
