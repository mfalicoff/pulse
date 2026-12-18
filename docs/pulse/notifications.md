# Notifications

## What needs a notification

| Notification | Detected where | When | Version |
| --- | --- | --- | --- |
| "Strength session 6:10–7:02 pm. Which routine?" | On the **phone** (MacroFactor Workouts wrote a session to Health Connect / HealthKit) or on the **server** (Garmin synced a strength activity) | Minutes to an hour after the workout | v1 |
| Morning recovery is ready, with the day's strain target | Server, after the morning Garmin sync | Once a day | v1 |
| Garmin key expires soon, a sync keeps failing | Server | Rare | v1 |
| Morning check-in reminder | Phone (a scheduled local notification) | Daily, user's time | v1 |
| The plan changed (re-plan after a red day, weather, a missed key session); tomorrow's session | Server | A few a week | v2 |
| Insights ("late dinners cost you sleep") | Server | A few a week | v3 |

The "which routine?" prompt is the one that matters most: it is how strength workouts get their muscles without the user opening the app (data-sources.md, "Strength workouts"). It only fires when the session's title doesn't already name a routine.

## Options

1. **Local notifications only.** The app's background task (WorkManager on Android, BGTaskScheduler on iOS) uploads health data, asks the server for pending notifications and shows them itself. Nothing passes through Google or Apple. Weakness: iOS decides when background tasks run, sometimes hours apart, so server-side events (Garmin detection, morning recovery) arrive late or only when the app opens.
2. **Firebase Cloud Messaging for both platforms** (`firebase_messaging`; FCM delivers to iOS through APNs). Reliable and immediate on both. Needs a Firebase project, a service-account key on the server and an Apple push key. Message content passes through Google (and Apple on iOS).
3. **Self-hosted ntfy / UnifiedPush on Android, APNs on iOS.** Keeps Android traffic on your server, but Android users install a distributor app, and iOS still goes through Apple (ntfy relays to APNs). Two delivery paths to build and test.

## Decision (2026-12-18): local notifications for now

Option 1. Every notification is raised on the phone; Pulse has no push service, no Firebase and no Apple push key.

- When the phone finds a new MacroFactor Workouts session during an upload, it raises the "which routine?" notification at once, with the likely routines as actions.
- Server events (morning recovery, a Garmin-detected session, plan changes in v2) wait in the notification table; the app's background task fetches them after each upload, and the app shows them when it opens. On iOS they can arrive late, which is accepted for now.
- Each notification type can be turned off per user; quiet hours are respected.
- `pulse-api` keeps a notification table (per user, per device, delivered and opened) so the same event is never shown twice and the app can show a notification inbox.

## Later: server push

If late server events become a problem, add option 2 with **content-free payloads**:

- Server events send an FCM message with no health data: just a notification id. The app (on Android in its handler, on iOS through a Notification Service Extension) fetches the text from `pulse-api` over Tailscale and shows it. If the fetch fails, the notification says only "Pulse has an update". Google and Apple never see a score, a workout or a cycle phase.
