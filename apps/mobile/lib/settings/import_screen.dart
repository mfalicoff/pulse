import 'dart:async';
import 'dart:convert';
import 'dart:typed_data';

import 'package:file_picker/file_picker.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:http/http.dart' as http;
import 'package:material_ui/material_ui.dart';

import '../api/api_client.dart';
import '../auth/auth.dart';
import '../auth/authorized_send.dart';
import '../onboarding/onboarding_layout.dart';
import '../scores/score_routes.dart';
import '../theme/motion.dart';
import '../theme/pulse_theme.dart';
import '../time_zone.dart';
import '../widgets/pulse_controls.dart';
import '../widgets/pulse_icon.dart';
import '../widgets/pulse_list.dart';
import 'export_screen.dart' show formatBytes;
import 'routes.dart';
import 'settings_ui.dart';

/// The largest file the server imports: 50 MB once decoded.
const maxImportBytes = 50 * 1000 * 1000;

/// A file the person picked: its name, its size and a way to read it.
@immutable
class ImportFile {
  const ImportFile({required this.name, required this.bytes, this.read});

  /// As the phone names it, `macrofactor-export.xlsx`.
  final String name;
  final int bytes;

  /// Reads the whole file. Null in the screen's previews.
  final Future<Uint8List> Function()? read;
}

/// Opens the system file picker for an `.xlsx` or `.csv` file; null when the person cancels.
final importFilePickerProvider = Provider<Future<ImportFile?> Function()>(
  (ref) => () async {
    final picked = await FilePicker.pickFile(
      type: FileType.custom,
      allowedExtensions: const ['xlsx', 'csv'],
    );
    if (picked == null) return null;
    return ImportFile(
      name: picked.name,
      bytes: picked.lengthSync() ?? await picked.length() ?? 0,
      read: picked.readAsBytes,
    );
  },
);

enum ImportStep { idle, importing, imported, rejected }

/// Where the import is: nothing picked yet, sending and reading a file, what it stored, or why the server refused it.
@immutable
class ImportState {
  const ImportState({
    this.step = ImportStep.idle,
    this.file,
    this.progress,
    this.result,
    this.last,
    this.rejection,
    this.error,
  });

  final ImportStep step;

  /// The file being imported, or the last one picked.
  final ImportFile? file;

  /// From 0 to 1 while the file is sent; 1 while the server reads it.
  final double? progress;

  /// What the import just stored.
  final MacroFactorImport? result;

  /// The account's last import before this one, from the server.
  final MacroFactorImport? last;

  /// The server's message for a file it can't import (`422 import_rejected`, `413 file_too_large`), as written.
  final String? rejection;

  /// Why the last attempt didn't finish, for the person: no connection, signed out, the server failed.
  final String? error;

  ImportState copyWith({MacroFactorImport? last}) => ImportState(
    step: step,
    file: file,
    progress: progress,
    result: result,
    last: last ?? this.last,
    rejection: rejection,
    error: error,
  );
}

/// The MacroFactor import. It lives with the app rather than the screen, so leaving the screen doesn't stop it.
final importProvider = NotifierProvider<ImportController, ImportState>(
  ImportController.new,
);

class ImportController extends Notifier<ImportState> {
  @override
  ImportState build() => const ImportState();

  /// Reads the account's last import. Leaves the state as it is when the server can't say.
  Future<void> load() async {
    try {
      final last =
          (await ref.read(apiProvider).getMacroFactorImport()).lastImport;
      if (last != null && state.step != ImportStep.imported) {
        state = state.copyWith(last: last);
      }
    } on Object {
      // The screen works without it: the last import just isn't shown.
    }
  }

  /// Opens the file picker and imports the file picked. Does nothing while an import runs.
  Future<void> choose() async {
    if (state.step == ImportStep.importing) return;
    final ImportFile? file;
    try {
      file = await ref.read(importFilePickerProvider)();
    } on Object {
      state = ImportState(
        last: state.last,
        error: "The phone couldn't open the file. Try another one.",
      );
      return;
    }
    if (file != null) await import(file);
  }

  /// Sends [file] with the phone's time zone, reporting how much of it went.
  Future<void> import(ImportFile file) async {
    if (state.step == ImportStep.importing) return;
    if (file.bytes > maxImportBytes) {
      // The server would refuse it with the same words: don't send 50 MB to hear it.
      state = ImportState(
        step: ImportStep.rejected,
        file: file,
        last: state.last,
        rejection: 'The file is larger than 50 MB.',
      );
      return;
    }
    state = ImportState(
      step: ImportStep.importing,
      file: file,
      progress: 0,
      last: state.last,
    );
    try {
      final bytes = await file.read!();
      final zone =
          await ref.read(timeZoneProvider).at(ref.read(clockProvider)()) ??
          'Etc/UTC';
      final head = utf8.encode(
        '{"time_zone":${jsonEncode(zone)},"file_base64":"',
      );
      final tail = utf8.encode('"}');
      final length =
          head.length + base64EncodedLength(bytes.length) + tail.length;
      final response = await sendAuthorized(
        ref,
        '/api/v1/imports/macrofactor',
        (url) =>
            _Upload(url, () async* {
                var sent = 0;
                void report(int n) {
                  sent += n;
                  state = ImportState(
                    step: ImportStep.importing,
                    file: file,
                    progress: (sent / length).clamp(0, 1).toDouble(),
                    last: state.last,
                  );
                }

                yield head;
                report(head.length);
                for (final chunk in base64Chunks(bytes)) {
                  yield chunk;
                  report(chunk.length);
                }
                yield tail;
                report(tail.length);
              })
              ..contentLength = length
              ..headers['content-type'] = 'application/json'
              ..headers['accept'] = 'application/json',
      );
      if (response.statusCode != 200) throw await apiExceptionOf(response);
      final json = jsonDecode(await response.stream.bytesToString());
      final result = MacroFactorImport.fromJson(
        json as Map<String, dynamic>,
        'importMacroFactor',
      );
      state = ImportState(
        step: ImportStep.imported,
        file: file,
        result: result,
        last: result,
      );
    } on Object catch (e) {
      if (e is ApiException &&
          (e.code == 'import_rejected' || e.code == 'file_too_large')) {
        state = ImportState(
          step: ImportStep.rejected,
          file: file,
          last: state.last,
          rejection: e.error.message,
        );
      } else {
        state = ImportState(file: file, last: state.last, error: _describe(e));
      }
    }
  }

  static String _describe(Object e) => switch (e) {
    NetworkException() || http.ClientException() =>
      "Pulse couldn't reach the server. Check the connection and try again.",
    SessionExpiredException() || NotSignedInException() =>
      'You were signed out. Sign in again to import your data.',
    ApiException(isTransient: false) =>
      "The server couldn't import the file. Try again later.",
    ApiException() => "The server didn't answer in time. Try again later.",
    _ => "The phone couldn't read the file. Try again, or choose another.",
  };
}

/// A request whose body is made as it is sent, so the import can tell how much of the file went.
class _Upload extends http.BaseRequest {
  _Upload(Uri url, this._body) : super('POST', url);

  final Stream<List<int>> Function() _body;

  @override
  http.ByteStream finalize() {
    super.finalize();
    return http.ByteStream(_body());
  }
}

/// The length of [bytes] bytes in standard, padded base64.
int base64EncodedLength(int bytes) => (bytes + 2) ~/ 3 * 4;

/// [bytes] in standard base64, a chunk at a time: each chunk but the last encodes a multiple of 3 bytes, so the
/// chunks joined are the file's base64.
Iterable<List<int>> base64Chunks(
  Uint8List bytes, {
  int chunk = 3 * 16384,
}) sync* {
  for (var start = 0; start < bytes.length; start += chunk) {
    final end = start + chunk < bytes.length ? start + chunk : bytes.length;
    yield ascii.encode(base64Encode(Uint8List.sublistView(bytes, start, end)));
  }
}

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

/// `Mar 2`, with the year after it when [withYear].
String formatMonthDay(DateTime date, {bool withYear = false}) =>
    '${_months[date.month - 1]} ${date.day}${withYear ? ', ${date.year}' : ''}';

/// An import's first to last date, `Mar 2 – Dec 18`, each with its year when they're in different years.
String importRange(MacroFactorImport import) {
  final first = DateTime.parse(import.first);
  final last = DateTime.parse(import.last);
  if (first == last) return formatMonthDay(first);
  final years = first.year != last.year;
  return '${formatMonthDay(first, withYear: years)} – '
      '${formatMonthDay(last, withYear: years)}';
}

String _count(int n, String one, String many) => '$n ${n == 1 ? one : many}';

/// The skipped values' sentence, or null when none were skipped.
String? skippedSentence(int skipped) => switch (skipped) {
  0 => null,
  1 => '1 value skipped: no one could have it, or its day hadn\'t come yet.',
  _ =>
    '$skipped values skipped: no one could have them, or their day hadn\'t come yet.',
};

/// Import from MacroFactor (the `settings-import` card), on [importProvider].
class ImportRoute extends ConsumerStatefulWidget {
  const ImportRoute({super.key});

  @override
  ConsumerState<ImportRoute> createState() => _ImportRouteState();
}

class _ImportRouteState extends ConsumerState<ImportRoute> {
  @override
  void initState() {
    super.initState();
    Future.microtask(() => ref.read(importProvider.notifier).load());
  }

  @override
  Widget build(BuildContext context) {
    final state = ref.watch(importProvider);
    final result = state.result;
    return ImportScreen(
      state: state,
      onChoose: () => ref.read(importProvider.notifier).choose(),
      onWorkouts: result == null
          ? null
          : () => context.push(ScoreRoutes.on(ScoreRoutes.strain, result.last)),
    );
  }
}

/// The import screen, for [state].
class ImportScreen extends StatelessWidget {
  const ImportScreen({
    super.key,
    required this.state,
    this.onChoose,
    this.onWorkouts,
  });

  final ImportState state;
  final VoidCallback? onChoose;

  /// Opens the imported workouts.
  final VoidCallback? onWorkouts;

  @override
  Widget build(BuildContext context) {
    final file = state.file;
    final result = state.result;
    final last = state.last;
    final button = switch (state.step) {
      ImportStep.importing => const PulseButton(
        label: 'Importing…',
        kind: PulseButtonKind.secondary,
        onPressed: null,
      ),
      ImportStep.imported => PulseButton(
        label: 'Import another file',
        kind: PulseButtonKind.secondary,
        onPressed: onChoose,
      ),
      ImportStep.rejected => PulseButton(
        label: 'Choose another file',
        onPressed: onChoose,
      ),
      ImportStep.idle => PulseButton(
        label: 'Choose a file',
        onPressed: onChoose,
      ),
    };
    return SettingsPage(
      back: 'Settings',
      onBack: () => goBack(context, SettingsRoutes.settings),
      title: 'Import from MacroFactor',
      lede: 'Fill in your food history and the sets you really did. Optional: Pulse works without it.',
      footer: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          button,
          const SizedBox(height: PulseSpacing.space3),
          const SettingsNote(
            'An .xlsx or .csv file, up to 50 MB',
            textAlign: TextAlign.center,
          ),
        ],
      ),
      children: [
        if (state.step == ImportStep.idle) ...[
          SettingsSection(
            title: 'Either file',
            child: SettingsList(
              children: [
                _FileRow(
                  icon: PulseIcon.fuel,
                  background: (c) => c.fuelSoft,
                  color: (c) => c.fuel,
                  title: 'MacroFactor export',
                  extension: '.xlsx',
                  subtitle: 'Daily food, your workouts with their sets, and leg volume per day.',
                ),
                _FileRow(
                  icon: PulseIcon.train,
                  background: (c) => c.muscleSoft,
                  color: (c) => c.muscle,
                  title: 'Workout Log',
                  extension: '.csv',
                  subtitle: 'Just your workouts: date, exercise, sets, reps and weight.',
                ),
              ],
            ),
          ),
          const SettingsNote(
            'Re-importing replaces the days a file covers, so nothing counts twice. A workout lands on its day and joins the session your watch recorded that day.',
          ),
        ],
        if (state.step == ImportStep.importing && file != null)
          _Importing(file: file, progress: state.progress),
        if (state.step == ImportStep.imported && result != null) ...[
          _Imported(result: result),
          if (result.workouts > 0)
            SettingsList(
              children: [
                SettingsRow(
                  leading: SettingsIconTile(
                    icon: const PulseIconView(PulseIcon.train),
                    background: (c) => c.muscleSoft,
                    color: (c) => c.muscle,
                  ),
                  title: 'See your workouts',
                  subtitle: "Real sets replace the routine's template",
                  onTap: onWorkouts,
                  chevron: true,
                ),
              ],
            ),
        ],
        if (state.step == ImportStep.rejected)
          PulseBanner.error(
            title: "Pulse can't import this file",
            message: state.rejection ?? '',
          ),
        if (state.error case final error?)
          PulseBanner.error(title: "The import didn't finish", message: error),
        if (last != null &&
            (state.step == ImportStep.idle ||
                state.step == ImportStep.rejected))
          SettingsSection(
            title: 'Last import',
            child: SettingsList(
              children: [
                SettingsRow(
                  leading: const SettingsIconTile(
                    icon: PulseIconView(PulseIcon.check),
                  ),
                  title: formatMonthDay(last.importedAt.toLocal()),
                  subtitle:
                      '${importRange(last)} · ${_count(last.workouts, 'workout', 'workouts')}',
                ),
              ],
            ),
          ),
      ],
    );
  }
}

/// One of the two files Pulse reads: its icon, name and extension over what it holds.
class _FileRow extends StatelessWidget {
  const _FileRow({
    required this.icon,
    required this.background,
    required this.color,
    required this.title,
    required this.extension,
    required this.subtitle,
  });

  final PulseIcon icon;
  final Color Function(PulseColors colors) background;
  final Color Function(PulseColors colors) color;
  final String title;
  final String extension;
  final String subtitle;

  @override
  Widget build(BuildContext context) {
    final c = context.pulseColors;
    return Padding(
      padding: const EdgeInsets.symmetric(
        horizontal: PulseSpacing.space4,
        vertical: 14,
      ),
      child: Row(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          SettingsIconTile(
            icon: PulseIconView(icon),
            background: background,
            color: color,
          ),
          const SizedBox(width: PulseSpacing.space3),
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                Row(
                  children: [
                    Expanded(child: Text(title, style: SettingsText.title(c))),
                    const SizedBox(width: PulseSpacing.space2),
                    Text(
                      extension,
                      style: SettingsText.numerals(
                        c,
                        size: 13,
                        height: 18,
                        color: c.inkMuted,
                      ),
                    ),
                  ],
                ),
                const SizedBox(height: 2),
                Text(subtitle, style: SettingsText.sub(c)),
              ],
            ),
          ),
        ],
      ),
    );
  }
}

class _Importing extends StatelessWidget {
  const _Importing({required this.file, required this.progress});

  final ImportFile file;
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
                'Importing ${file.name}',
                style: SettingsText.title(c),
              ),
            ),
            const SizedBox(width: PulseSpacing.space3),
            Text(
              formatBytes(file.bytes),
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
          label: 'Import progress',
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
          "Reading your days and workouts. Keep Pulse open until it's done.",
          style: SettingsText.sub(c),
        ),
      ],
    );
  }
}

class _Imported extends StatelessWidget {
  const _Imported({required this.result});

  final MacroFactorImport result;

  @override
  Widget build(BuildContext context) {
    final c = context.pulseColors;
    final big = SettingsText.numerals(
      c,
      size: 22,
      height: 28,
      weight: FontWeight.w600,
    );
    final stats = [
      (result.days, result.days == 1 ? 'day of food' : 'days of food', c.fuel),
      (
        result.workouts,
        result.workouts == 1 ? 'workout' : 'workouts',
        c.muscle,
      ),
      (result.skipped, 'skipped', c.inkMuted),
    ];
    final skipped = skippedSentence(result.skipped);
    return SettingsCard(
      children: [
        Row(
          children: [
            Expanded(child: Text('Imported', style: SettingsText.title(c))),
            const SizedBox(width: PulseSpacing.space3),
            PulseBadge('Done', ink: c.recovery, fill: c.recoverySoft),
          ],
        ),
        Text(importRange(result), style: big),
        Row(
          children: [
            for (final (i, (value, unit, color)) in stats.indexed) ...[
              if (i > 0) const SizedBox(width: PulseSpacing.space2),
              Expanded(
                child: Container(
                  padding: const EdgeInsets.all(PulseSpacing.space3),
                  decoration: BoxDecoration(
                    color: c.surface2,
                    borderRadius: BorderRadius.circular(14),
                  ),
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Text('$value', style: big.copyWith(color: color)),
                      Text(unit, style: SettingsText.sub(c)),
                    ],
                  ),
                ),
              ),
            ],
          ],
        ),
        if (skipped != null) Text(skipped, style: SettingsText.sub(c)),
      ],
    );
  }
}
