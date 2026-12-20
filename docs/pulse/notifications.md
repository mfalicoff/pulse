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
  - How (`apps/mobile/lib/notifications/routine_prompts.dart`): the upload notes each workout it sent that ended in the last 24 hours. After the upload, the phone asks `GET /api/v1/strength-sessions` for the days around them and raises the prompt for each that is part of a strength session with no routine (its title names none and nobody picked one) and at least one routine to suggest, once per recording. The two likeliest routines are its actions; tapping one sends `PUT /api/v1/strength-sessions/{id}/routine` for the phone's recording without opening the app, and a pick made offline is sent after the next upload. The "which routine?" setting turns it off, and during the quiet hours it waits for them to end.
  - Android for now: on iOS an action answered in the background still needs the plugin's registrant in `AppDelegate.swift` and checking on the simulators, so the phone doesn't raise it there yet.
- The Garmin sync raises the server's v1 events once it has stored what it pulled (`apps/backend/src/garmin/notify.rs`, `garmin/sync.rs`), each once per event:
  - **Morning recovery:** when the night's data for the watch's latest day has arrived (the night ended within the last 18 hours) and that morning's recovery has a score: "Your recovery is ready", "Recovery 72. Today's strain target is 14–18." Tapping it opens Recovery for that date. A morning still calibrating, or with nothing to score, raises nothing. The text carries the score and the target, no other value and never the cycle.
  - **Which routine?:** a strength session the watch recorded that ended in the last 24 hours, with no routine and at least one to suggest: "Strength session this morning", "Which routine? Tap to pick it.", opening Log a routine for it. The server doesn't know the phone's 12- or 24-hour clock, so it names the part of the day instead of the times. A session Health Connect recorded too is left to the Android phone's prompt, which has the routines as actions.
  - **Garmin key and sync:** the key expiring within 14 days, the key expired, and a sync failing for a day (once per failing streak). Tapping one opens Connect data.
- Server events (these, plan changes in v2) wait in the notification table; the app's background task fetches them after each upload, and the app shows them when it opens. On iOS they can arrive late, which is accepted for now.
- Each notification type can be turned off per user; quiet hours are respected.
- `pulse-api` keeps a notification table (per user, per device, delivered and opened) so the same event is never shown twice and the app can show a notification inbox.

## Later: server push

If late server events become a problem, add option 2 with **content-free payloads**:

- Server events send an FCM message with no health data: just a notification id. The app (on Android in its handler, on iOS through a Notification Service Extension) fetches the text from `pulse-api` over Tailscale and shows it. If the fetch fails, the notification says only "Pulse has an update". Google and Apple never see a score, a workout or a cycle phase.
