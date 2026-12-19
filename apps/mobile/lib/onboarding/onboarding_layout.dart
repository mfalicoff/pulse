import 'package:material_ui/material_ui.dart';

import '../widgets/pulse_page.dart';

export '../widgets/pulse_page.dart' show BackLink, goBack;

/// The page the server, sign-in and create-account screens share (the sign-in card): a [PulsePage] with a lede and
/// the actions at the foot of the screen.
class OnboardingPage extends StatelessWidget {
  const OnboardingPage({
    super.key,
    required this.back,
    required this.onBack,
    required this.title,
    required this.lede,
    required this.children,
    required this.footer,
  });

  /// The back link's label: where it goes.
  final String back;
  final VoidCallback onBack;
  final String title;
  final String lede;

  /// The content between the lede and the footer.
  final List<Widget> children;

  /// The actions at the bottom of the screen.
  final Widget footer;

  @override
  Widget build(BuildContext context) => PulsePage(
    back: back,
    onBack: onBack,
    title: title,
    lede: lede,
    footer: footer,
    children: children,
  );
}

/// How the screens name a server: its address without the scheme, such as `pulse.example.net`.
String serverLabel(Uri server) {
  final port = server.hasPort ? ':${server.port}' : '';
  return '${server.host}$port${server.path}';
}
