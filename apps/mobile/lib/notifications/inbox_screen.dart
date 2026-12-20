import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../routines/routines_data.dart' show problemMessage;
import '../settings/routes.dart';
import '../theme/pulse_theme.dart';
import '../train/train_screen.dart' show numStyle, sansStyle;
import '../widgets/draft_icons.dart';
import '../widgets/pulse_controls.dart';
import '../widgets/pulse_icon.dart';
import '../widgets/pulse_list.dart';
import '../widgets/pulse_page.dart';
import 'inbox_data.dart';

/// The inbox's route.
abstract final class InboxRoutes {
  static const inbox = '/inbox';
}

/// The inbox, loading the notifications from the server. Opened from the bell in Today's header.
class InboxRoute extends ConsumerWidget {
  const InboxRoute({super.key});

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final value = ref.watch(inboxViewProvider);
    final inbox = ref.read(inboxProvider.notifier);
    void push(String route) => GoRouter.maybeOf(context)?.push(route);
    return InboxScreen(
      view: value.value,
      error: value.hasError && !value.isLoading ? value.error : null,
      onRetry: () => ref.invalidate(inboxProvider),
      onBack: () => goBack(context, '/'),
      onOpen: (entry) {
        inbox.open(entry.id);
        if (entry.target case final target?) push(target);
      },
      onChoose: (entry, choice) {
        final sessionId = entry.sessionId;
        if (choice.routineId == null || sessionId == null) {
          inbox.open(entry.id);
          if (entry.target case final target?) push(target);
        } else {
          inbox.pick(entry.id, sessionId, choice);
        }
      },
      onMarkAllRead: inbox.markAllRead,
      onSettings: () => push(SettingsRoutes.notifications),
      onEnd: inbox.loadMore,
    );
  }
}

/// The notification inbox (the inbox card): the notifications by day, newest first, a dot on the unread ones, and
/// "Mark all read". Built from [view]; with none it shows [error] or a spinner.
class InboxScreen extends StatelessWidget {
  const InboxScreen({
    super.key,
    required this.view,
    this.error,
    this.onRetry,
    this.onBack,
    this.onOpen,
    this.onChoose,
    this.onMarkAllRead,
    this.onSettings,
    this.onEnd,
  });

  final InboxView? view;
  final Object? error;
  final VoidCallback? onRetry;
  final VoidCallback? onBack;

  /// A tap on an entry: mark it read and open its target.
  final void Function(InboxEntry entry)? onOpen;

  /// A routine picked on a "which routine?" entry, or "Other".
  final void Function(InboxEntry entry, InboxChoice choice)? onChoose;
  final VoidCallback? onMarkAllRead;

  /// The empty inbox's "Notification settings".
  final VoidCallback? onSettings;

  /// The list scrolled near its end, while older notifications are left to load.
  final VoidCallback? onEnd;

  @override
  Widget build(BuildContext context) {
    final colors = context.pulseColors;
    final view = this.view;
    final error = this.error;
    final page = PulsePage(
      back: 'Today',
      onBack: onBack ?? () => goBack(context, '/'),
      title: 'Inbox',
      action: view != null && view.unread
          ? _MarkAllRead(onTap: onMarkAllRead)
          : null,
      children: [
        if (view != null && view.isEmpty) _Empty(onSettings: onSettings),
        if (view != null && !view.isEmpty) ...[
          for (final group in view.groups)
            PulseSection(
              title: group.title,
              child: PulseListCard(
                children: [
                  for (final entry in group.entries)
                    _EntryRow(
                      entry: entry,
                      onTap: onOpen == null ? null : () => onOpen!(entry),
                      onChoose: onChoose == null
                          ? null
                          : (choice) => onChoose!(entry, choice),
                    ),
                ],
              ),
            ),
          Text(
            'Pulse raises these on your phone and keeps them here. Cycle data never appears in a notification.',
            style: sansStyle(colors.inkMuted, size: 13, height: 18),
          ),
        ],
        if (view == null && error != null) ...[
          PulseBanner.error(
            title: "Couldn't load the inbox",
            message: problemMessage(error),
          ),
          PulseButton(
            label: 'Try again',
            kind: PulseButtonKind.secondary,
            onPressed: onRetry,
          ),
        ],
        if (view == null && error == null)
          Center(
            child: SizedBox.square(
              dimension: PulseSpacing.space5,
              child: CircularProgressIndicator(
                strokeWidth: 2,
                color: colors.inkMuted,
              ),
            ),
          ),
      ],
    );
    if (view == null || !view.hasMore || onEnd == null) return page;
    return NotificationListener<ScrollNotification>(
      onNotification: (n) {
        if (n.metrics.extentAfter < 600) onEnd!();
        return false;
      },
      child: page,
    );
  }
}

/// "Mark all read", at the right of the back link.
class _MarkAllRead extends StatelessWidget {
  const _MarkAllRead({this.onTap});

  final VoidCallback? onTap;

  @override
  Widget build(BuildContext context) => Semantics(
    button: true,
    child: GestureDetector(
      behavior: HitTestBehavior.opaque,
      onTap: onTap,
      child: SizedBox(
        height: 44,
        child: Center(
          child: Text(
            'Mark all read',
            style: sansStyle(context.pulseColors.ink, weight: 600),
          ),
        ),
      ),
    ),
  );
}

/// The tile's icon and colours.
(Widget, Color, Color) _tile(PulseColors colors, InboxIcon icon) =>
    switch (icon) {
      InboxIcon.routine => (
        const PulseIconView(PulseIcon.train, size: 20),
        colors.muscleSoft,
        colors.muscle,
      ),
      InboxIcon.plan => (
        const PulseIconView(PulseIcon.run, size: 20),
        colors.strainSoft,
        colors.strain,
      ),
      InboxIcon.recovery => (
        const PulseIconView(PulseIcon.heart, size: 20),
        colors.recoverySoft,
        colors.recovery,
      ),
      InboxIcon.sleep => (
        const PulseIconView(PulseIcon.sleep, size: 20),
        colors.sleepSoft,
        colors.sleep,
      ),
      InboxIcon.warning => (
        const PulseIconView(PulseIcon.alert, size: 20),
        colors.fuelSoft,
        colors.stateMid,
      ),
      InboxIcon.sync => (
        const PulseIconView(PulseIcon.sync, size: 20),
        colors.surface2,
        colors.inkMuted,
      ),
    };

/// One notification: its tile, title and time, its text, the routines to pick or the pick, and the unread dot.
class _EntryRow extends StatelessWidget {
  const _EntryRow({required this.entry, this.onTap, this.onChoose});

  final InboxEntry entry;
  final VoidCallback? onTap;
  final void Function(InboxChoice choice)? onChoose;

  @override
  Widget build(BuildContext context) {
    final colors = context.pulseColors;
    final (icon, fill, ink) = _tile(colors, entry.icon);
    final answered = entry.answered;
    final row = Padding(
      padding: const EdgeInsets.symmetric(vertical: 14),
      child: Row(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Container(
            width: 40,
            height: 40,
            alignment: Alignment.center,
            decoration: BoxDecoration(
              color: fill,
              borderRadius: BorderRadius.circular(12),
            ),
            child: IconTheme.merge(
              data: IconThemeData(color: ink),
              child: icon,
            ),
          ),
          const SizedBox(width: PulseSpacing.space3),
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Row(
                  crossAxisAlignment: CrossAxisAlignment.baseline,
                  textBaseline: TextBaseline.alphabetic,
                  children: [
                    Expanded(
                      child: Text(
                        entry.title,
                        style: sansStyle(
                          colors.ink,
                          weight: entry.unread ? 600 : 500,
                        ),
                      ),
                    ),
                    const SizedBox(width: PulseSpacing.space2),
                    Text(
                      entry.time,
                      style: numStyle(colors.inkMuted, size: 12, height: 18),
                    ),
                  ],
                ),
                const SizedBox(height: 2),
                Text(
                  entry.subtitle,
                  style: sansStyle(colors.inkMuted, size: 13, height: 18),
                ),
                if (entry.choices.isNotEmpty) ...[
                  const SizedBox(height: 10),
                  Wrap(
                    spacing: PulseSpacing.space2,
                    runSpacing: PulseSpacing.space2,
                    children: [
                      for (final choice in entry.choices)
                        _Chip(
                          label: choice.label,
                          onTap: onChoose == null
                              ? null
                              : () => onChoose!(choice),
                        ),
                    ],
                  ),
                ],
                if (answered != null) ...[
                  const SizedBox(height: 6),
                  // The card sets it inline in a 15-point line: the line box runs 5 points under its text.
                  Padding(
                    padding: const EdgeInsets.only(bottom: 5),
                    child: Row(
                      mainAxisSize: MainAxisSize.min,
                      children: [
                        PulseIconView(
                          PulseIcon.check,
                          size: 16,
                          color: colors.recovery,
                        ),
                        const SizedBox(width: PulseSpacing.space1),
                        Text(
                          answered,
                          style: sansStyle(
                            colors.recovery,
                            size: 13,
                            height: 18,
                            weight: 600,
                          ),
                        ),
                      ],
                    ),
                  ),
                ],
              ],
            ),
          ),
          const SizedBox(width: PulseSpacing.space3),
          Padding(
            padding: const EdgeInsets.only(top: 7),
            child: Container(
              width: 8,
              height: 8,
              decoration: BoxDecoration(
                shape: BoxShape.circle,
                color: entry.unread ? colors.ink : null,
              ),
            ),
          ),
        ],
      ),
    );
    return Semantics(
      button: onTap != null,
      label: entry.unread ? 'Unread' : null,
      child: GestureDetector(
        behavior: HitTestBehavior.opaque,
        onTap: onTap,
        child: row,
      ),
    );
  }
}

/// A routine to pick: a 36-point `surface-2` pill.
class _Chip extends StatelessWidget {
  const _Chip({required this.label, this.onTap});

  final String label;
  final VoidCallback? onTap;

  @override
  Widget build(BuildContext context) {
    final colors = context.pulseColors;
    return Semantics(
      button: true,
      child: GestureDetector(
        behavior: HitTestBehavior.opaque,
        onTap: onTap,
        child: Container(
          height: 36,
          padding: const EdgeInsets.symmetric(horizontal: 14),
          decoration: BoxDecoration(
            color: colors.surface2,
            borderRadius: BorderRadius.circular(PulseRadius.pill),
          ),
          child: Center(
            widthFactor: 1,
            child: Text(
              label,
              style: sansStyle(
                colors.inkMuted,
                size: 13,
                height: 18,
                weight: 600,
              ),
            ),
          ),
        ),
      ),
    );
  }
}

/// Before Pulse has sent anything: what will show here, and the way to the notification settings.
class _Empty extends StatelessWidget {
  const _Empty({this.onSettings});

  final VoidCallback? onSettings;

  @override
  Widget build(BuildContext context) {
    final colors = context.pulseColors;
    return PulseCard(
      padding: const EdgeInsets.all(20),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Align(
            alignment: Alignment.centerLeft,
            child: Container(
              width: 40,
              height: 40,
              alignment: Alignment.center,
              decoration: BoxDecoration(
                color: colors.surface2,
                borderRadius: BorderRadius.circular(12),
              ),
              child: DraftIconView(DraftIcon.bell, size: 20, color: colors.ink),
            ),
          ),
          const SizedBox(height: PulseSpacing.space3),
          Text(
            'Nothing here yet',
            style: sansStyle(colors.ink, size: 17, weight: 600),
          ),
          const SizedBox(height: PulseSpacing.space1),
          Text(
            'Morning recovery, routine questions and sync problems show here once Pulse sends them. '
            'Choose which ones in Settings.',
            style: sansStyle(colors.inkMuted),
          ),
          const SizedBox(height: PulseSpacing.space3),
          PulseButton(
            label: 'Notification settings',
            kind: PulseButtonKind.secondary,
            onPressed: onSettings,
          ),
        ],
      ),
    );
  }
}
