import 'dart:async';
import 'dart:io';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:http/http.dart' as http;
import 'package:material_ui/material_ui.dart';
import 'package:path_provider/path_provider.dart';
import 'package:share_plus/share_plus.dart';

import '../api/api_client.dart';
import '../auth/auth.dart';
import '../notifications/server_notifications.dart';
import '../onboarding/onboarding_layout.dart';
import '../theme/motion.dart';
import '../theme/pulse_theme.dart';
import '../widgets/pulse_controls.dart';
import '../widgets/pulse_icon.dart';
import 'routes.dart';
import 'settings_ui.dart';

/// A downloaded export, kept on the phone until [readyUntil].
@immutable
class ExportFile {
  const ExportFile({
    required this.path,
    required this.name,
    required this.bytes,
    required this.readyUntil,
  });

  final String path;

  /// As the server names it, `pulse-export-YYYY-MM-DD.zip`.
  final String name;
  final int bytes;

  /// When the phone deletes it: [ExportController.keepFor] after it finished downloading.
  final DateTime readyUntil;
}

enum ExportStep { idle, preparing, ready }

/// Where the export is: not started, downloading (with its progress, when the server says how big it is), or saved.
@immutable
class ExportState {
  const ExportState({
    this.step = ExportStep.idle,
    this.progress,
    this.file,
    this.error,
  });

  final ExportStep step;

  /// From 0 to 1 while preparing, or null when the size isn't known.
  final double? progress;
  final ExportFile? file;

  /// Why the last attempt failed, for the person.
  final String? error;
}

/// The folder the export is saved in: the app's temporary directory, which the system may clear.
final exportDirectoryProvider = Provider<Future<Directory>>(
  (ref) async => Directory('${(await getTemporaryDirectory()).path}/export'),
);

/// Shares a saved file through the platform's share sheet.
final shareFileProvider = Provider<Future<void> Function(String path)>(
  (ref) =>
      (path) => SharePlus.instance.share(ShareParams(files: [XFile(path)])),
);

/// The account export. It lives with the app rather than the screen, so leaving the screen doesn't stop it.
final exportProvider = NotifierProvider<ExportController, ExportState>(
  ExportController.new,
);

/// Whether the app is in the foreground. Read when an export finishes, to tell whether the user sees it.
final appInForegroundProvider = Provider<bool Function()>(
  (ref) => () {
    try {
      return WidgetsBinding.instance.lifecycleState ==
          AppLifecycleState.resumed;
    } on Object {
      return true;
    }
  },
);

class ExportController extends Notifier<ExportState> {
  /// How long a downloaded export stays on the phone.
  static const keepFor = Duration(days: 7);

  /// The id of the "Your export is ready" notification: a newer export replaces it.
  static final readyNotificationId = ServerNotifications.notificationId(
    'export_ready',
  );

  /// How many export screens are showing ([ExportRoute] counts itself in and out).
  int _screens = 0;

  @override
  ExportState build() => const ExportState();

  /// The export screen opened or closed: while one shows in the foreground, a finished export needs no notification.
  void screenShown(bool shown) => _screens += shown ? 1 : -1;

  DateTime _now() => ref.read(clockProvider)();

  /// Finds an export saved earlier, and deletes one older than [keepFor]. Does nothing while one downloads.
  Future<void> restore() async {
    if (state.step == ExportStep.preparing) return;
    final dir = await ref.read(exportDirectoryProvider);
    if (!await dir.exists()) {
      if (state.step == ExportStep.ready) state = const ExportState();
      return;
    }
    ExportFile? kept;
    await for (final entity in dir.list()) {
      if (entity is! File || !entity.path.endsWith('.zip')) continue;
      final modified = await entity.lastModified();
      final until = modified.add(keepFor);
      if (!_now().isBefore(until)) {
        await entity.delete();
        continue;
      }
      kept = ExportFile(
        path: entity.path,
        name: entity.uri.pathSegments.last,
        bytes: await entity.length(),
        readyUntil: until,
      );
    }
    state = kept == null
        ? const ExportState()
        : ExportState(step: ExportStep.ready, file: kept);
  }

  /// Downloads the export straight to a file, reporting progress. Replaces any earlier one.
  Future<void> prepare() async {
    if (state.step == ExportStep.preparing) return;
    state = const ExportState(step: ExportStep.preparing);
    final dir = await ref.read(exportDirectoryProvider);
    final partial = File('${dir.path}/download.part');
    try {
      final auth = ref.read(authProvider.notifier);
      final server = (await auth.current()).server;
      if (server == null) throw const NotSignedInException();
      var token = await auth.accessToken();
      var response = await _send(server, token);
      if (response.statusCode == 401) {
        await response.stream.drain<void>();
        token = await auth.renewAfterRejected(token);
        response = await _send(server, token);
        if (response.statusCode == 401) {
          await response.stream.drain<void>();
          await auth.expire();
          throw const SessionExpiredException();
        }
      }
      if (response.statusCode != 200) {
        final body = await response.stream.bytesToString();
        throw ApiException.fromResponse(
          ApiResponse(response.statusCode, body, headers: response.headers),
        );
      }

      await dir.create(recursive: true);
      final total = response.contentLength;
      var received = 0;
      final sink = partial.openWrite();
      try {
        await for (final chunk in response.stream) {
          sink.add(chunk);
          received += chunk.length;
          if (total != null && total > 0) {
            state = ExportState(
              step: ExportStep.preparing,
              progress: (received / total).clamp(0, 1).toDouble(),
            );
          }
        }
        await sink.flush();
      } finally {
        await sink.close();
      }

      final name = exportFileName(
        response.headers['content-disposition'],
        _now(),
      );
      // One export at a time: the new one replaces the old.
      await for (final entity in dir.list()) {
        if (entity is File && entity.path.endsWith('.zip')) {
          await entity.delete();
        }
      }
      final saved = await partial.rename('${dir.path}/$name');
      state = ExportState(
        step: ExportStep.ready,
        file: ExportFile(
          path: saved.path,
          name: name,
          bytes: received,
          readyUntil: _now().add(keepFor),
        ),
      );
      await _tellReady();
    } on Object catch (e) {
      if (await partial.exists()) await partial.delete();
      state = ExportState(error: _describe(e));
    }
  }

  /// "Your export is ready", when the export screen isn't in front of the user: the card says Pulse tells them.
  Future<void> _tellReady() async {
    if (_screens > 0 && ref.read(appInForegroundProvider)()) return;
    try {
      await ref
          .read(localNotifierProvider)
          .show(
            id: readyNotificationId,
            title: 'Your export is ready',
            body: 'Pulse keeps it on this phone for 7 days.',
            payload: const NotificationPayload.route(SettingsRoutes.export)
                .encode(),
          );
    } on Object {
      // The export is ready all the same; the screen shows it.
    }
  }

  Future<http.StreamedResponse> _send(Uri server, String token) async {
    final base = server.path.endsWith('/')
        ? server.path.substring(0, server.path.length - 1)
        : server.path;
    final request =
        http.Request('GET', server.replace(path: '$base/api/v1/me/export'))
          ..headers['authorization'] = 'Bearer $token'
          ..headers['accept'] = 'application/zip';
    try {
      return await ref.read(httpClientProvider).send(request);
    } on http.ClientException {
      throw const NetworkException('connection');
    } on SocketException {
      throw const NetworkException('connection');
    }
  }

  static String _describe(Object e) => switch (e) {
    NetworkException() || http.ClientException() || SocketException() =>
      "Pulse couldn't reach the server. Check the connection and try again.",
    SessionExpiredException() || NotSignedInException() =>
      'You were signed out. Sign in again to export your data.',
    FileSystemException() =>
      "The phone couldn't save the export. Free up some space and try again.",
    _ => "The server couldn't prepare the export. Try again later.",
  };
}

/// The file name from a `Content-Disposition` header, or `pulse-export-YYYY-MM-DD.zip` for [now]'s UTC date. Only
/// a plain file name is accepted.
String exportFileName(String? contentDisposition, DateTime now) {
  final match = RegExp(r'filename="?([A-Za-z0-9._-]+)"?')
      .firstMatch(contentDisposition ?? '');
  final name = match?.group(1);
  if (name != null && name.endsWith('.zip') && !name.startsWith('.')) {
    return name;
  }
  final d = now.toUtc();
  String two(int v) => v.toString().padLeft(2, '0');
  return 'pulse-export-${d.year}-${two(d.month)}-${two(d.day)}.zip';
}

/// A size as the card writes it: `412 MB`, `3.4 MB`, `820 KB`.
String formatBytes(int bytes) {
  const kb = 1000, mb = kb * 1000, gb = mb * 1000;
  String unit(double v, String u) =>
      '${v >= 10 ? v.round() : (v * 10).round() / 10} $u';
  if (bytes >= gb) return unit(bytes / gb, 'GB');
  if (bytes >= mb) return unit(bytes / mb, 'MB');
  if (bytes >= kb) return unit(bytes / kb, 'KB');
  return '$bytes B';
}

/// `25 Dec`.
String formatDayMonth(DateTime date) {
  const months = [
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
  final d = date.toLocal();
  return '${d.day} ${months[d.month - 1]}';
}

/// Export your data (the `settings-export` card), on [exportProvider].
class ExportRoute extends ConsumerStatefulWidget {
  const ExportRoute({super.key});

  @override
  ConsumerState<ExportRoute> createState() => _ExportRouteState();
}

class _ExportRouteState extends ConsumerState<ExportRoute> {
  @override
  void initState() {
    super.initState();
    _controller = ref.read(exportProvider.notifier)..screenShown(true);
    Future.microtask(() => _controller.restore());
  }

  late final ExportController _controller;

  @override
  void dispose() {
    _controller.screenShown(false);
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final state = ref.watch(exportProvider);
    return ExportScreen(
      state: state,
      onPrepare: () => ref.read(exportProvider.notifier).prepare(),
      onDownload: (file) => ref.read(shareFileProvider)(file.path),
    );
  }
}

/// The export screen, for [state].
class ExportScreen extends StatelessWidget {
  const ExportScreen({
    super.key,
    required this.state,
    this.onPrepare,
    this.onDownload,
  });

  final ExportState state;
  final VoidCallback? onPrepare;
  final ValueChanged<ExportFile>? onDownload;

  static const _items = [
    ('Account, settings and routines', 'JSON'),
    ('Days, scores and check-ins', 'JSON'),
    ('Food, weight and health samples', 'JSON'),
    ('Activities', 'JSON + FIT files'),
  ];

  @override
  Widget build(BuildContext context) {
    final c = context.pulseColors;
    final file = state.file;
    final item = PulseTextStyle.body.style.copyWith(
      fontSize: 14,
      height: 22 / 14,
      color: c.ink,
    );
    final footer = switch (state.step) {
      ExportStep.preparing => PulseButton(
        label: 'Preparing…',
        kind: PulseButtonKind.secondary,
        onPressed: null,
      ),
      ExportStep.ready when file != null => PulseButton(
        label: 'Download',
        onPressed: onDownload == null ? null : () => onDownload!(file),
      ),
      _ => PulseButton(label: 'Prepare export', onPressed: onPrepare),
    };
    return SettingsPage(
      back: 'Settings',
      onBack: () => goBack(context, SettingsRoutes.settings),
      title: 'Export your data',
      footer: footer,
      children: [
        SettingsCard(
          gap: 10,
          children: [
            const SettingsOverline("What's in it"),
            for (final (i, (title, format)) in _items.indexed)
              Container(
                padding: const EdgeInsets.only(top: 10),
                decoration: BoxDecoration(
                  border: Border(
                    top: BorderSide(
                      color: i == 0 ? Colors.transparent : c.line,
                    ),
                  ),
                ),
                child: Row(
                  children: [
                    Expanded(child: Text(title, style: item)),
                    const SizedBox(width: PulseSpacing.space3),
                    Text(format, style: item.copyWith(color: c.inkMuted)),
                  ],
                ),
              ),
          ],
        ),
        const SettingsNote(
          "Your keys aren't included. Cycle data is included only while cycle tracking is on.",
        ),
        if (state.step == ExportStep.preparing)
          _Preparing(progress: state.progress),
        if (state.step == ExportStep.ready && file != null)
          SettingsList(
            children: [
              SettingsRow(
                leading: const SettingsIconTile(
                  icon: PulseIconView(PulseIcon.check),
                ),
                title: file.name,
                subtitle:
                    '${formatBytes(file.bytes)} · ready until ${formatDayMonth(file.readyUntil)}',
              ),
            ],
          ),
        if (state.error case final error?)
          PulseBanner.error(title: "The export didn't finish", message: error),
      ],
    );
  }
}

class _Preparing extends StatelessWidget {
  const _Preparing({required this.progress});

  final double? progress;

  @override
  Widget build(BuildContext context) {
    final c = context.pulseColors;
    final p = progress;
    return SettingsCard(
      children: [
        Row(
          crossAxisAlignment: CrossAxisAlignment.baseline,
          textBaseline: TextBaseline.alphabetic,
          children: [
            Expanded(
              child: Text(
                'Preparing your export',
                style: SettingsText.title(c),
              ),
            ),
            if (p != null)
              Text(
                '${(p * 100).round()}%',
                style: SettingsText.numerals(
                  c,
                  size: 13,
                  height: 18,
                  color: c.inkMuted,
                ),
              ),
          ],
        ),
        Semantics(
          label: 'Export progress',
          value: p == null ? null : '${(p * 100).round()}%',
          child: ClipRRect(
            borderRadius: BorderRadius.circular(PulseRadius.pill),
            child: Container(
              height: 10,
              color: c.surface2,
              alignment: Alignment.centerLeft,
              child: p == null
                  ? null
                  : TweenAnimationBuilder<double>(
                      tween: Tween(end: p),
                      duration: context.pulseMotion.duration(
                        PulseDurations.base,
                      ),
                      curve: context.pulseMotion.curve(PulseCurves.enter),
                      builder: (context, value, _) => FractionallySizedBox(
                        widthFactor: value,
                        heightFactor: 1,
                        child: DecoratedBox(
                          decoration: BoxDecoration(
                            color: c.inkMuted,
                            borderRadius: BorderRadius.circular(
                              PulseRadius.pill,
                            ),
                          ),
                        ),
                      ),
                    ),
            ),
          ),
        ),
        Text(
          "You can leave this screen. Pulse tells you when it's ready.",
          style: SettingsText.sub(c),
        ),
      ],
    );
  }
}
