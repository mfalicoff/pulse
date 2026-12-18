# apps/mobile

Guide for the Flutter app. Read the root [AGENTS.md](../../AGENTS.md) first; its rules apply here too.

One Flutter codebase for Android and iOS, with the same features on both. State is Riverpod and navigation go_router. The API client is generated from `contracts/openapi.yaml`, and the theme is generated from `design/tokens.json`. It reads Health Connect (Android) and HealthKit (iOS) through the `health` package, or platform channels where that falls short. A background task (WorkManager on Android, BGTaskScheduler on iOS, and every app open) uploads new samples to `pulse-api`. Notifications are local: the app raises them itself ([notifications.md](../../docs/pulse/notifications.md)). See [architecture.md, "The app"](../../docs/pulse/architecture.md#the-app).

The Flutter project issue creates this app. Until then this guide describes the target, and that issue makes the commands below real and updates them.

## Commands

Run from `apps/mobile`:

```bash
flutter pub get
dart format --set-exit-if-changed .
flutter analyze
flutter test                             # unit, widget and golden tests
```

All of them must pass before you push. On the Mac, an `ios` change also builds for iOS and runs its tests on the simulators.

## Platforms

- Linux (`mobile`): shared Dart code, Android, and Android emulators.
- The Mac (`ios`): only what needs Xcode, the iOS simulators, HealthKit, entitlements or signing. Put everything else in a Linux issue, so the Mac only builds, signs and checks.
- The application id, the bundle id, entitlements (HealthKit), signing and provisioning are human-only.

## Rules

- **Design cards.** Every screen is built from its card in `design/cards`. The goal is parity in dark and light, on a 390 pt wide phone unless the card names other sizes. Golden tests check it against the card's render. A screen, sheet, dialog or state with no card is not built: hand the issue over ([dev worker, design cards](../../docs/development/agents/dev-worker.md#design-cards)). Small additions inside a carded screen, in its style, are fine. Never approve a deviation; record one you can't close as a `follow-up`.
- **Tokens only.** Colors, type, spacing, radii and motion come from the generated theme and the motion constants, never literals. Respect reduced motion. Dark first, light supported.
- **Generated code.** The API client and the theme are generated; regenerate them, never edit them by hand.
- **Offline.** The last fetched day is cached and shown with its timestamp. Writes (check-ins, routine taps) queue and retry. No scores are computed on the phone in v1.
- **Tokens and keys.** The refresh token lives in the Keychain or Keystore, never in plain preferences or logs. No health values, emails or keys in logs, crash reports or notification payloads.
- **Test data.** Tests and goldens use invented users and data, never real health data.
