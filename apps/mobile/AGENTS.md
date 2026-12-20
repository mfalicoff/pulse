# apps/mobile

Guide for the Flutter app. Read the root [AGENTS.md](../../AGENTS.md) first; its rules apply here too.

One Flutter codebase for Android and iOS, with the same features on both. State is Riverpod and navigation go_router. The API client is generated from `contracts/openapi.yaml`, and the theme is generated from `design/tokens.json`. It reads Health Connect (Android) and HealthKit (iOS) through the `health` package, or platform channels where that falls short. A background task (WorkManager on Android, BGTaskScheduler on iOS, and every app open) uploads new samples to `pulse-api`. Notifications are local: the app raises them itself ([notifications.md](../../docs/pulse/notifications.md)). See [architecture.md, "The app"](../../docs/pulse/architecture.md#the-app).

## Commands

Flutter 3.50 or newer (Dart 3.14). Run from `apps/mobile`:

```bash
flutter pub get
dart format --set-exit-if-changed .
flutter analyze
flutter test                             # unit, widget and golden tests, and the generated-theme and API client checks
dart run tool/generate_theme.dart        # after design/tokens.json changes; --check only compares
dart run tool/generate_api.dart          # after contracts/openapi.yaml changes; --check only compares
```

On the Mac (Xcode and its iOS simulators):

```bash
tool/patch_flutter_tool.sh               # once per Flutter SDK: the simulator VM service fix (below)
swift test --package-path packages/pulse_health/ios/pulse_health/PulseHealthCore  # the plugin's Swift tests
flutter build ios --debug --no-codesign  # the device build, without signing
xcrun simctl list devices available      # pick an iPhone, then boot it
flutter test integration_test -d <udid>  # integration_test/ on that simulator
```

All of them must pass before you push. CI (`.github/workflows/tests.yml`) runs them on the Flutter version it pins: on Linux the checks above and a debug APK (`flutter build apk --debug`, which needs the Android SDK and JDK 17 or newer); on a macOS runner the plugin's Swift tests, the iOS build without signing, `flutter test` (so the design-card goldens for `ios` run on macOS; their captures are the `design-cards-ios` artifact) and the integration tests on the newest iPhone simulator. Native dependencies come through Swift Package Manager; there is no Podfile. On the Mac, an `ios` change runs the Mac commands too.

Flutter 3.50 can launch the app on a simulator before it listens to the simulator's log, miss the Dart VM service URL, and wait forever after "Waiting for VM Service port to be available..." ([flutter#181771](https://github.com/flutter/flutter/issues/181771)). `tool/patch_flutter_tool.sh` applies the upstream fix from `tool/flutter_patches/` to the Flutter SDK, and CI runs it before the iOS steps. It fails when a patch no longer applies: when the pinned Flutter contains the fix, delete the patch.

## Layout

| Path | What |
| --- | --- |
| `lib/main.dart`, `lib/app.dart` | Entry point, the `ProviderScope`, `PulseApp` (`MaterialApp.router`) and `themeModeProvider` (follows the system until a setting changes it) |
| `lib/router.dart` | `routerProvider`, the go_router routes. Each screen issue adds its route. `onboardingRedirect` keeps a signed-out app on the onboarding routes (Welcome on a first launch, Sign in once a server is known) and sends a signed-in one to `/` |
| `lib/onboarding/` | Welcome, the server address, Sign in and Create account (the `welcome` and `sign-in` cards), their shared page (`OnboardingPage`) and their routes (`OnboardingRoutes`) |
| `lib/settings/` | Settings and the admin's Users and invites (the `settings*` and `admin` cards): each screen is a view built from its data (what the golden tests pump) and a route that loads it. `settings_ui.dart` has the pieces they share (the page, lists of hairline rows, cards, switches, segmented controls); `preferences.dart` the units the phone keeps itself, and the notification settings, which the server holds and the phone keeps a copy of (a change made offline is sent the next time they are read) |
| `lib/theme/tokens.g.dart` | Generated from `design/tokens.json`: `PulseColors` and `PulseShadows` (theme extensions, dark and light), `PulseTextStyle`, `PulseFonts`, `PulseSpacing`, `PulseRadius`, `PulseDurations`, `PulseCurves` and `PulseIcon`. Never edit it |
| `lib/theme/pulse_theme.dart` | `pulseTheme(brightness)`: the `ThemeData` built from the tokens, `context.pulseColors`, `context.pulseShadows`, and the screen push transition |
| `lib/theme/motion.dart` | `context.pulseMotion`: reduced motion |
| `lib/connect/` | Connect data and the Garmin key sheet (the `connect` and `connect-garmin-key` cards): `connectProvider` (`ConnectController`: the Garmin status, saving and disconnecting the key, the health store's permissions and the types asked for), and `ConnectRoutes`. Opened from Settings, after creating an account, and by Health Connect's permission rationale links (`MainActivity` opens `/connect?explain=true`) |
| `lib/today/` | Today, the home screen at `/` (the `today` card): `todayProvider` reads the day through `dayCacheProvider` (offline, the cached day with when it was fetched), `todayView` words the server's `Day` (each score says what it is missing), and `TodayScreen` draws it. The server sends no insights or planned sessions yet, so "For you" and the timeline's planned row show only when the view has them |
| `lib/routines/` | Routines, Edit a routine and Map an exercise (the `routines`, `routine-edit` and `exercise-muscles` cards), the exercise search that Add exercise opens, `routinesProvider` and `exercisesProvider`, the hard-sets maths (`muscles.dart`) and their routes (`RoutineRoutes`, `routinesRoute`) |
| `lib/train/` | Train and Log a routine (the `train` and `log-routine` cards): `trainProvider` (`GET /days/{date}/train` and the routines, worded by `trainView`), `logRoutineProvider` (a strength session, its suggestions and each routine's readiness preview, by `logRoutineView`), the body map (`body_map.dart`) and their routes (`TrainRoutes`, `trainRoute`). Log a routine sends the pick through the write queue. Dates go to the server in the phone's fixed-offset zone (`timeZoneOf`) |
| `lib/scores/` | Recovery, Strain and Sleep (the `recovery`, `strain` and `sleep` cards): `recoveryProvider`, `strainProvider` and `sleepProvider` (`GET /days/{date}/recovery`, `/strain` and `/sleep`, worded and placed by `recoveryView`, `strainView` and `sleepView`), the pieces the three share (`score_widgets.dart`: the page with its range control, the score ring, line and bar charts, icon rows) and their routes (`ScoreRoutes`, `scoreRoutes`; each takes `?date=`, today without one). Sleep is also the Sleep tab. Only the Day (Night) range is served, so Week, Month and 6M do nothing yet; sections the server doesn't send (Recovery's "Things that moved it", the hypnogram, the captions) are left out |
| `lib/workouts/` | The strength, walk or hike, swim and other workout details (the `strength-detail`, `walk-detail`, `swim-detail` and `other-detail` cards), opened from Strain's activity rows at `/workouts/<id>?date=` (`WorkoutRoutes`, `workoutRoute`): one `WorkoutScreen` draws a `WorkoutView` (workout_view.dart) whose sections show only when set, and `workoutProvider` builds it with `workoutView` from the workout, its streams, its strain that day, the zones and, for strength, the session, the exercises and today's readiness. Change and Pick a routine open Log a routine. Runs and rides have cards of their own and aren't opened yet. The API has no weather, steps, pool sets or way to set effort or the activity type, so those sections are left out (follow-up deviations) |
| `lib/zones/` | Training zones (the `zones` card), opened from Settings: `zonesProvider` (`ZonesController`: the zones from `GET /zones`, and the method, threshold, boundary, suggestion and Update from Garmin changes, each read back after it is saved), `kindView` (one kind's thresholds, zones and pending suggestion, worded, with paces in the user's units) and `ZonesRoute`. The server computes every zone; the phone only words them |
| `lib/widgets/` | Shared widgets: `PulseIconView`; `PulseTabBar` (the tab-bar card; a tab whose screen isn't built yet does nothing); the design system's `PulseButton`, `PulseTextField` and `PulseBanner`; `PulsePage` (a pushed screen: back link, title, lede, content and foot actions) with `BackLink`; and the cards' `PulseCard`, `PulseListCard`, `PulseRow`, `PulseSection` and `PulseBadge`. `draft_icons.dart` draws the drafted cards' icons that the design system doesn't have yet |
| `lib/api/api.g.dart` | Generated from `contracts/openapi.yaml`: a class or enum per schema (`Error` is `ApiError`) and `PulseApi`, a method per operation. Never edit it |
| `lib/api/api_client.dart` | The runtime under the generated client: `ApiRequest`, `ApiResponse`, `ApiTransport`, `HttpApiTransport`, and the errors, `ApiException` (the contract's `code`; `isTransient` for 5xx, 408 and 429) and `NetworkException` (no answer) |
| `lib/auth/` | Signing in: `authProvider` (`AuthController`: `checkServer`, `chooseServer`, `signIn`, `register`, `signOut`), `deviceNameProvider` (the phone's model, sent as the device name), `apiProvider` (the `PulseApi` to use), the tokens in the Keychain or Keystore (`SecureSessionStore`), and `parseServerAddress` |
| `lib/offline/` | `DayCache` (the last fetched day, shown with its timestamp offline) and `WriteQueue` (writes that wait for the server, each attempt sent with the write's id as its `Idempotency-Key`) |
| `lib/storage/` | `JsonStore`: small JSON files in the app's support directory. Never tokens. `NamedIsolateLock`: a lock shared by the app's isolate and the background task's |
| `lib/health/` | The phone's health data, shared by Android and iOS: `HealthSync` (`healthSyncProvider`) uploads new, changed and deleted records to `POST /health/samples`, page by page from a saved anchor per type, and `background_sync.dart` schedules it (WorkManager on Android; BGTaskScheduler on iOS, its handler registered in `ios/Runner/AppDelegate.swift`) next to the upload on every app open |
| `lib/notifications/` | The server's notifications raised on the phone: `ServerNotifications` (`serverNotificationsProvider`) fetches what this device hasn't shown after each upload (the background task and every app open), shows each through `LocalNotifier` (`flutter_local_notifications`) with a payload of its id and route only, and tells the server; a tap marks it opened and opens its route. Permission is asked once after signing in. `RoutinePrompts` (`routinePromptsProvider`) raises "Strength session … Which routine?" itself: the upload notes the workouts of the last day it sent, and after it the phone asks the server which of them are strength sessions with no routine, and shows each once with its two likeliest routines as actions. An action picks the routine in a background isolate (`routineActionHandler`, registered with the plugin; `ActionBroadcastReceiver` in the Android manifest), kept on the phone until the server has it. Android only for now |
| `packages/pulse_health/` | The plugin that reads the health store over the `pulse/health` channel (documented in its `lib/pulse_health.dart`): pages of samples already in the contract's `HealthSample` shape, with an opaque anchor. Android reads Health Connect in Kotlin, iOS reads HealthKit in Swift (`ios/pulse_health`, a Swift package). Its pure logic (grouping nutrient samples into foods, their record ids, the food index) is the nested package `ios/pulse_health/PulseHealthCore`, which needs neither HealthKit nor Flutter, so `swift test` runs its tests on the Mac without a simulator. Put new pure logic there, with tests, and only invented samples |
| `tool/` | The theme and API client generators, and `patch_flutter_tool.sh` with the Flutter SDK patches in `flutter_patches/` |
| `integration_test/` | Tests of the built app on a device or simulator: it starts, loads its bundled assets and draws in the theme. CI runs them on an iPhone simulator |
| `test/design_cards/` | The golden-test harness: `testDesignCard` renders a screen at its card's size and compares it with the card's render ([design cards, golden tests](../../design/cards/README.md#golden-tests)) |
| `assets/fonts/` | Inter and Space Grotesk, variable fonts under the SIL Open Font License, registered with the app's licences |
| `assets/icons/` | The design system's icons, copied by the generator. Never edit them |

## Theme and motion

- Material is imported from `package:material_ui/material_ui.dart`, as Flutter's template does now.
- Read colours with `context.pulseColors.<token>` and shadows with `context.pulseShadows`, never `Colors.*` or a hex. A domain colour stays in its domain; read each token's doc comment, which is its usage rule from the design system.
- Text: `PulseTextStyle.<name>.style` with a colour from `pulseColors`. Show text through `PulseTextStyle.<name>.text(value)` so the overline is in capitals. The theme's `textTheme` maps the stock Material slots to the same styles.
- Sizes: `PulseSpacing.space4`, `PulseRadius.lg`. Icons: `PulseIconView(PulseIcon.heart)`, drawn in the ambient icon colour unless given one.
- Motion: durations from `PulseDurations` and curves from `PulseCurves`, through `context.pulseMotion`. Under reduced motion (Remove animations on Android, Reduce Motion on iOS) `duration()` is instant unless you pass the pattern's reduced variant, `curve()` is linear, and `ambient` is false, so loops (the hero glow, the muscle pulse, the sync spinner) don't run. Each pattern's reduced variant is in [Motion.md](../../design/source/design-system/Motion.md). Screen pushes rise and fade over `dur-base` and only fade under reduced motion; theme changes are instant under reduced motion.
- The generator reads only `design/tokens.json` (format 1). A new token kind or shape changes `tool/theme_generator.dart` and the tests in `test/theme/`.

## Platforms

- Linux (`mobile`): shared Dart code, Android, and Android emulators.
- The Mac (`ios`): only what needs Xcode, the iOS simulators, HealthKit, entitlements or signing. Put everything else in a Linux issue, so the Mac only builds, signs and checks.
- The application id, the bundle id, entitlements (HealthKit), signing and provisioning are human-only.

## Rules

- **Design cards.** Every screen is built from its card in `design/cards`. The goal is parity in dark and light, on a 390 pt wide phone unless the card names other sizes. Golden tests check it against the card's render: each screen calls `testDesignCard` for its card, with the card's invented data in every state, and `scripts/design_cards.py record` turns the captures into the verdict ([how](../../design/cards/README.md#golden-tests)). A screen, sheet, dialog or state with no card is not built: hand the issue over ([dev worker, design cards](../../docs/development/agents/dev-worker.md#design-cards)). Small additions inside a carded screen, in its style, are fine. Never approve a deviation; record one you can't close as a `follow-up`.
- **Tokens only.** Colors, type, spacing, radii and motion come from the generated theme and the motion constants, never literals. Respect reduced motion. Dark first, light supported.
- **Generated code.** The API client and the theme are generated; regenerate them, never edit them by hand. The API generator reads only the OpenAPI constructs the contract uses and refuses anything else, so a new construct in `contracts/openapi.yaml` changes `tool/api_generator.dart` and `test/api/generated_test.dart` first. Responses are JSON, except a download (one non-JSON media type holding a `string` of `format: binary`, such as the account export's zip), whose method returns the body's bytes (`ApiResponse.bodyBytes`).
- **Talking to the server.** Use `ref.watch(apiProvider)`, never a client of your own: it adds the access token, renews it a minute before it expires, and on a `401` renews it once and retries. Concurrent renewals share one request, because a refresh token works once and a reused one revokes the device. When the server refuses the refresh token the app signs out (`AuthState.sessionExpired`) and the request throws `SessionExpiredException`. Read a day through `dayCacheProvider.fetch`, and send check-ins and routine taps through `writeQueueProvider.enqueue`, which keeps them on the phone until the server accepts them, in order, retrying with backoff and whenever the app opens or comes back. A write the server refuses for good (a `4xx`) is dropped and listed under `rejected()`, so a screen can say so. Signing out forgets the day and the writes; signing in as another account forgets the previous one's.
- **Health data.** Read it only through `healthStoreProvider` and upload it only through `healthSyncProvider`, which runs on app open and in the background task. The phone keeps no health values, only where each type's upload stopped. Each platform maps its records to the contract's `HealthSample` in the plugin, so a new type changes the contract, both platform sides and `HealthDataType` together. Permissions are asked per type, only for what a feature uses, and any subset works. The background task runs in another isolate: anything it shares with the app (the tokens, the upload's anchors) is changed under a `NamedIsolateLock`, and the app re-reads the stored tokens before renewing them.
- **Offline.** The last fetched day is cached and shown with its timestamp. Writes (check-ins, routine taps) queue and retry. No scores are computed on the phone in v1.
- **Tokens and keys.** The refresh token lives in the Keychain or Keystore, never in plain preferences or logs. `toString` of the API errors leaves out the server's message, so an error can be logged. No health values, emails or keys in logs, crash reports or notification payloads.
- **Test data.** Tests and goldens use invented users and data, never real health data.
