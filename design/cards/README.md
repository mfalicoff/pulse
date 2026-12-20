# Design cards

A design card is one screen, sheet or component of the app as it must look: every state it lists, in the dark and the light theme, at its full scrolling height on a phone 390 logical pixels wide. Screens are built from cards only, and the goal is parity: the card's verdict is `matches` ([root AGENTS.md](../../AGENTS.md), "Design before screens"). What has to match and what may differ is in [visual-acceptance.md](../visual-acceptance.md).

Cards are made from the screens canvas exported to [`design/source/screens`](../source/screens), or, for a screen nobody drew there, from an artboard an agent drafted from the design system in [`design/drafts`](../drafts/README.md) (`"drafted": true`; its page says so). `cards.json` says which artboard each card comes from, which states it has and how to reach them. [`scripts/design_cards.py`](../../scripts/design_cards.py) renders them.

| Path | What |
| --- | --- |
| `cards.json` | The cards: id, title, the screen it covers (as named in [product-scope.md](../../docs/pulse/product-scope.md)), artboard, kind (`screen`, `sheet`, `component`), size, notes and states. Each state sets the artboard's `state` or `props`. Artboards that aren't cards are listed under `notCards`, with why. Edited by hand |
| `<card>/README.md` | The card's page: notes, and every state in dark and light side by side. Generated |
| `<card>/<state>.<theme>.png` | The renders, at 1× (one pixel per logical pixel), the size of the artboard. Generated |
| `renders.json` | What each card's renders were made from (a hash of the artboard, its imports, the card's entry, the renderer and the tokens) and the hash of each render. Generated |
| [`../visual-comparisons.json`](../visual-comparisons.json) | Each card's verdict on Android and iOS, the captures behind it and its deviations. Updated by the issue that builds or changes the screen, with `record` |
| `../captures/<platform>/<card>/<state>.<theme>.png` | The golden tests' captures behind the verdicts, kept by `record`. Generated |

## Commands

From the repository root:

```bash
uv run --script scripts/design_cards.py render [CARD ...]   # after a new canvas export or a change to cards.json
uv run --script scripts/design_cards.py check               # CI runs this
uv run --script scripts/design_cards.py compare CARD STATE THEME capture.png --diff diff.png
uv run --script scripts/design_cards.py record PLATFORM [CARD ...]  # after the golden tests, to record the verdicts
```

`render` needs Chromium and the network (the artboards load Inter and Space Grotesk from Google Fonts). It uses `--chromium PATH`, `$PULSE_CHROMIUM`, `chromium` or `google-chrome` on the PATH, or Playwright's own browser. It rewrites the named cards' renders and pages, `renders.json` and the index below.

`check` needs no browser. It fails when an artboard on the canvas is neither a card nor in `notCards`, when a drafted artboard isn't a card or isn't in `design/drafts/canvas.json`, when a card's size isn't its artboard's, when a card's renders are stale (its artboard, an import, its entry, the renderer or the tokens changed since they were made), when a render was changed by hand, when a page or this index is out of date, and when [`visual-comparisons.json`](../visual-comparisons.json) breaks its rules (below). It compares every capture kept in `design/captures` with its card again, so a verdict fails the check once its card's render changes, and it fails on a capture no comparison names.

`compare` is the parity check for one appearance: it compares a capture of the built screen with the card's render, pixel by pixel. A pixel differs when a colour channel is more than 24 away; the screen matches when at most 0.5% of its pixels differ (`--tolerance` and `--threshold` change them). Text rendering may differ (Flutter draws glyph edges with about 10% more ink than the browser that renders the cards), so a differing pixel is left out when it differs only as an edge does: it is within 1 point of an edge in both images, and each image's colour there is a blend of the colours the other has within that point. Text in the wrong colour, size or weight, or moved by more than a point, still differs. It prints the share, the box the differences fall in and how many pixels it left out on edges, and `--diff` writes the capture with the differing pixels in red. The capture is the whole scrolling content at the card's width with no status bar, at 1× or a whole multiple of it (a 2× or 3× capture is scaled down). Platform chrome and the other "may differ" items in [visual-acceptance.md](../visual-acceptance.md) are left out of the capture or masked to the card. The Flutter golden tests make the same comparison (below).

`record` turns the golden tests' captures of one platform (`android` or `ios`) into verdicts. For each card it is given, or every card the tests captured, it needs a capture of every state in both themes; it compares each one with the card again, keeps it in `design/captures`, replaces that platform's comparisons in `visual-comparisons.json`, and sets the platform's verdict: `matches` when every comparison matches and no `follow-up` deviation is open on that platform, else `deviates`. It never adds or changes a deviation.

## Golden tests

A screen proves parity with Flutter golden tests in `apps/mobile/test`, built on [`apps/mobile/test/design_cards/design_cards.dart`](../../apps/mobile/test/design_cards/design_cards.dart):

```dart
import '../design_cards/design_cards.dart';

void main() {
  testDesignCard('log-routine', (state) => LogRoutineScreen(
    data: switch (state.state) {
      'legs-not-ready' => sampleLegsNotReady,
      'logged' => sampleLogged,
      _ => sampleDefault,
    },
  ));
}
```

`testDesignCard` makes one test per state, theme and platform (Android and iOS as the target platform). Each pumps the screen with the card's invented data inside Pulse's theme, at the card's size at 1× with no system padding, with the design system's fonts loaded and reduced motion on, so it settles at rest as the card shows it. It captures the whole content, compares it with the card's render as `compare` does (same tolerance, threshold and edges), writes the capture to `apps/mobile/build/design_cards/<platform>/<card>/<state>.<theme>.png` (and `<state>.<theme>.diff.png` when it differs), and fails when it deviates. A deviation recorded for the card on that platform in `visual-comparisons.json` (a `follow-up` or an approved one) turns the failure into a printed difference, so a recorded deviation doesn't break the build.

The renders come from the canvas, never from the app, so there is nothing to `--update-goldens`: when a screen differs, the screen changes. With the tests passing, `record` the platform's captures (`android` on Linux; the Mac records `ios` when it verifies the screen on the simulators), and commit `design/captures` with `visual-comparisons.json`.

## How a render is made

The canvas runtime (`support.js`) isn't part of the export, so [`scripts/design_cards/runtime.js`](../../scripts/design_cards/runtime.js) stands in for it: it fills in the artboard's template (`{{…}}`, `<sc-for>`, `<sc-if>`, `<dc-import>`) from the component's `renderVals()`, with the state and props of the card's state. Interactive artboards (log-routine, check-in, zones, run-detail, the tab bar) reach each state this way, the same as tapping through them on the canvas. Animations are frozen at their final frame, so a card shows the screen at rest. How screens move is in the motion spec (`Motion.dc.html`) and [Motion.md](../source/design-system/Motion.md).

### Light theme

The canvas draws every artboard in the dark theme only. The light render is derived from [tokens.json](../tokens.json): each colour the artboard takes from a dark token is replaced by the same token's light value. Where two tokens share a dark value (`bg` and `on-accent` are both `#0b0d0c`), text colour becomes `on-accent` and anything else `bg`. Pure black becomes the light `scrim` behind sheets and the light `shadow-sheet` colour in shadows. The brand book's rule "Cards are flat: a 1px `line` border in light theme, none in dark" is applied to every rounded `surface-1` block without a shadow, as an inset hairline so nothing moves. Colours that aren't tokens are left as they are; only the run detail's map placeholder has them, and map tiles may differ anyway.

A light render therefore follows the tokens and the brand book, not a separate drawing. If a light screen looks wrong in a way the tokens can't fix, that's a design decision for a human (a `Design decision:` follow-up), not a change to the renderer.

## Verdicts

[`../visual-comparisons.json`](../visual-comparisons.json) has one entry per card:

```json
"today": {
  "verdict": {"android": "matches", "ios": "not-built"},
  "comparisons": [
    {"platform": "android", "state": "default", "theme": "dark", "verdict": "matches",
     "capture": "https://github.com/…/today-default-dark.png", "date": "2027-01-10"}
  ],
  "deviations": [
    {"description": "…", "platforms": ["android"], "status": "follow-up", "link": "…"}
  ]
}
```

- A platform's verdict is `not-built` until the screen exists there, then `matches` or `deviates`.
- `matches` needs a comparison with the verdict `matches` for every state of the card in both themes on that platform, none that `deviates`, and no open `follow-up` deviation on that platform. Claim it only for appearances you captured.
- Each comparison names its capture: a path in the repository or an `https://` link (an image attached to the pull request).
- A deviation is a difference the issue couldn't close. Agents record it as `follow-up` and post a `Design decision:` follow-up, and the verdict stays `deviates`. Only a human approves one: `approved`, with `approvedIn` naming where (an issue with the `design-approved` label). Approved deviations are also listed in [design/README.md](../README.md#approved-deviations).

## Missing cards

A screen with no card isn't built ([product-scope.md](../../docs/pulse/product-scope.md) lists which still need a design). New cards come from new artboards on the canvas: export the canvas over `design/source/screens`, add the card to `cards.json` and render it. A screen nobody will draw on the canvas is drafted as an artboard in [`design/drafts`](../drafts/README.md), listed in its `canvas.json`, and added to `cards.json` with `"drafted": true`; a human reviews it before it's built.

## Cards

<!-- cards:start (generated by scripts/design_cards.py render) -->

| Card | Screen | Artboard | States |
| --- | --- | --- | --- |
| [today](today/README.md) | Today | `Main.dc.html` | default |
| [today-days](today-days/README.md) | Today, any day | `TodayDay.dc.html` | today, past |
| [recovery](recovery/README.md) | Recovery detail | `Recovery.dc.html` | default |
| [strain](strain/README.md) | Strain detail | `Strain.dc.html` | default |
| [sleep](sleep/README.md) | Sleep | `Sleep.dc.html` | default |
| [fuel](fuel/README.md) | Fuel | `Fuel.dc.html` | default |
| [train](train/README.md) | Train | `Train.dc.html` | default |
| [log-routine](log-routine/README.md) | Log a routine | `Workout.dc.html` | default, legs-not-ready, logged |
| [trends](trends/README.md) | Trends | `Trends.dc.html` | default |
| [insight](insight/README.md) | Insight evidence sheet | `Insight.dc.html` | default |
| [check-in](check-in/README.md) | Morning check-in | `CheckIn.dc.html` | default, plan-stands, drinks, ill, saved |
| [welcome](welcome/README.md) | Welcome | `Onboarding.dc.html` | default |
| [connect](connect/README.md) | Connect data sources | `Connect.dc.html` | default |
| [tab-bar](tab-bar/README.md) | Tab bar | `TabBar.dc.html` | today, train, fuel, sleep, trends |
| [tab-bar-fitness](tab-bar-fitness/README.md) | Tab bar with Fitness | `TabBarFitness.dc.html` | today, fitness, fuel, sleep, trends |
| [fitness](fitness/README.md) | Fitness | `Fitness.dc.html` | default, filtered, loading, empty, offline |
| [run-detail](run-detail/README.md) | Run detail | `Activity.dc.html` | default, pace, elevation |
| [ride-detail](ride-detail/README.md) | Ride detail | `Ride.dc.html` | default |
| [zones](zones/README.md) | Training zones | `Zones.dc.html` | default, hr-cycling, hr-reserve, pace, power, power-accepted, swim, auto-off |
| [sign-in](sign-in/README.md) | Sign in | `SignIn.dc.html` | server, server-error, sign-in, sign-in-error, create, create-invalid, first-admin |
| [connect-garmin-key](connect-garmin-key/README.md) | Garmin key | `GarminKey.dc.html` | entry, invalid, saved, expiring |
| [strength-detail](strength-detail/README.md) | Strength workout | `Strength.dc.html` | default, imported, unlinked |
| [walk-detail](walk-detail/README.md) | Walk or hike | `Walk.dc.html` | default, no-map |
| [swim-detail](swim-detail/README.md) | Swim | `Swim.dc.html` | default, open-water |
| [other-detail](other-detail/README.md) | Other workout | `OtherWorkout.dc.html` | default, no-heart-rate |
| [routines](routines/README.md) | Routines | `Routines.dc.html` | default, empty |
| [routine-edit](routine-edit/README.md) | Edit a routine | `RoutineEdit.dc.html` | default, unmapped |
| [exercise-muscles](exercise-muscles/README.md) | Map an exercise | `ExerciseMuscles.dc.html` | default |
| [settings](settings/README.md) | Settings | `Settings.dc.html` | default, member |
| [settings-account](settings-account/README.md) | Account | `SettingsAccount.dc.html` | default, change-password |
| [settings-devices](settings-devices/README.md) | Devices | `SettingsDevices.dc.html` | default, signed-out |
| [settings-notifications](settings-notifications/README.md) | Notifications | `SettingsNotifications.dc.html` | default, blocked |
| [settings-units](settings-units/README.md) | Units | `SettingsUnits.dc.html` | default |
| [settings-cycle](settings-cycle/README.md) | Cycle tracking | `SettingsCycle.dc.html` | default, on |
| [settings-export](settings-export/README.md) | Export your data | `SettingsExport.dc.html` | default, preparing, ready |
| [settings-import](settings-import/README.md) | Import from MacroFactor | `ImportMacroFactor.dc.html` | default, importing, imported, rejected |
| [settings-delete](settings-delete/README.md) | Delete account | `SettingsDelete.dc.html` | default, admin |
| [admin](admin/README.md) | Users and invites | `Admin.dc.html` | default, invite-created |
| [check-in-cycle](check-in-cycle/README.md) | Morning check-in with cycle tracking | `CheckInCycle.dc.html` | default, period |
| [today-plan](today-plan/README.md) | Today with a plan | `TodayPlan.dc.html` | default |
| [train-plan](train-plan/README.md) | Train with a plan | `TrainPlan.dc.html` | default |
| [plans](plans/README.md) | Plans | `Plans.dc.html` | default, empty |
| [plan-catalogue](plan-catalogue/README.md) | Choose a plan | `PlanCatalogue.dc.html` | running, cycling, triathlon |
| [plan-setup](plan-setup/README.md) | Set up a plan | `PlanSetup.dc.html` | goal, schedule, priority, review |
| [plan-week](plan-week/README.md) | This week | `PlanWeek.dc.html` | default |
| [planned-session](planned-session/README.md) | Planned session | `PlanSession.dc.html` | default, run, sent |
| [planned-session-move](planned-session-move/README.md) | Move or skip a session | `PlanSessionMove.dc.html` | default, skip |
| [plan-detail](plan-detail/README.md) | Plan detail | `PlanDetail.dc.html` | default, paused, end |
| [plan-conflict](plan-conflict/README.md) | This week's trade-offs | `PlanConflict.dc.html` | default |
| [correlations](correlations/README.md) | What your data shows | `Correlations.dc.html` | default, early |
| [correlation](correlation/README.md) | Pattern evidence | `Correlation.dc.html` | default |
| [insights](insights/README.md) | Insights | `Insights.dc.html` | default, empty |
| [inbox](inbox/README.md) | Inbox | `Inbox.dc.html` | default, answered, empty |

<!-- cards:end -->
