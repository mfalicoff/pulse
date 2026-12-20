/// The background upload: a periodic task (WorkManager on Android, BGTaskScheduler on iOS, both through the
/// `workmanager` package) that runs [HealthSync] every few hours, in its own isolate, even when the app is closed,
/// then asks "which routine?" about new strength sessions ([RoutinePrompts]) and shows the server's pending
/// notifications ([ServerNotifications]).
/// Opening the app runs it too (`app.dart`), so a phone that rarely runs background tasks still catches up.
library;

import 'dart:async';
import 'dart:io' show Platform;

import 'package:flutter/foundation.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_riverpod/misc.dart' show Override;
import 'package:workmanager/workmanager.dart';

import '../notifications/routine_prompts.dart';
import '../notifications/server_notifications.dart';
import 'health_sync.dart';

/// The task's unique name and its task name. On iOS this is also the BGTaskScheduler identifier, listed under
/// `BGTaskSchedulerPermittedIdentifiers` in `Info.plist`.
const healthSyncTask = 'com.mfalicoff.pulse.health-sync';

/// How often the system is asked to run the upload. It may run it later; never earlier than every 15 minutes.
const healthSyncFrequency = Duration(hours: 3);

/// Whether this platform has the background upload wired: Android, and iOS, where `AppDelegate.swift` registers the
/// task's handler with BGTaskScheduler at launch and `Info.plist` permits [healthSyncTask] under the `fetch`
/// background mode. iOS runs background tasks when it sees fit, sometimes rarely, which is why opening the app also
/// uploads.
bool get backgroundSyncSupported =>
    !kIsWeb && (Platform.isAndroid || Platform.isIOS);

/// Asks the system to run the upload every [healthSyncFrequency] when the network is up. Safe to call on every
/// launch: the existing schedule is updated, not duplicated.
Future<void> scheduleBackgroundSync() async {
  if (!backgroundSyncSupported) return;
  final workmanager = Workmanager();
  await workmanager.initialize(healthSyncDispatcher);
  await workmanager.registerPeriodicTask(
    healthSyncTask,
    healthSyncTask,
    frequency: healthSyncFrequency,
    constraints: Constraints(networkType: NetworkType.connected),
    existingWorkPolicy: ExistingPeriodicWorkPolicy.update,
  );
}

/// The background isolate's entry point.
@pragma('vm:entry-point')
void healthSyncDispatcher() {
  Workmanager().executeTask((task, _) => runBackgroundSync());
}

/// One background run, with its own providers (the app's may not exist): the upload, then "which routine?" about new
/// strength sessions and the server's pending notifications shown on the phone. Returns whether the task succeeded; false asks the system to retry it later.
Future<bool> runBackgroundSync({List<Override> overrides = const []}) async {
  final container = ProviderContainer(overrides: overrides);
  try {
    final outcome = await container.read(healthSyncProvider).run();
    await container.read(routinePromptsProvider).prompt();
    await container.read(serverNotificationsProvider).deliver();
    return switch (outcome) {
      HealthSyncOutcome.done ||
      HealthSyncOutcome.idle ||
      HealthSyncOutcome.busy => true,
      HealthSyncOutcome.retryLater => false,
    };
  } on Object {
    return false;
  } finally {
    container.dispose();
  }
}
