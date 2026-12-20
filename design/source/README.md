# Design source

A raw export of Pulse's two design artifacts on claude.ai, committed so that agent sessions, which can't open those artifacts, can build from them. Treat it as read-only input: don't edit files here by hand. When a design changes, export it again over this folder.

| Folder | Exported from | What it holds |
| --- | --- | --- |
| `design-system/` | Design system "Pulse" (<https://claude.ai/artifact/9or6qGRkNHgmzPY4gPqrWn>) | `tokens.json` (colours in a dark and a light theme, type, spacing, radii, shadow, durations, easing), the brand book `README.md`, `Motion.md`, the 14 components (`components/<Name>/README.md` and `preview.html`, styled by `components/bundle.css`), the 16 icons in `assets/Icons/`, and the system's index `design-system.json` |
| `screens/` | Canvas "Pulse app screens" (<https://claude.ai/artifact/VaMmQhmqjkeCe2mEw1hbDg>) | One `.dc.html` file per artboard (the designed v1 and v2 screens, the motion spec and the tab bar) and `canvas.json`, which gives each artboard's title and size |

Notes for building from it:

- `tokens.json` lists every token family as `{"tokens": [{"name", "value", "usage"}]}`. A colour's `value` holds one entry per theme (`dark` first: Pulse is dark first). `design/tokens.json` (M0-5) is generated from this file, not copied by hand.
- The artboards are self-contained HTML with inline styles and invented sample data. They load `./support.js`, the canvas runtime, which isn't exported, so open them for their markup and values rather than in a browser. `product-scope.md` maps each artboard to a screen.
- The icons are 24px stroke SVGs drawn with `currentColor`.
- Six artboards carry a hand edit that a human decided on, made here because agents can't open the canvas: `Main.dc.html` has a Settings gear button in its header, next to sync, and an inbox bell button between them with a dot for unread notifications (decided on 2026-12-19); `Train.dc.html` has a Routines row below the weekly sets, which made it 92 pixels taller (its size in `canvas.json` too), and on 2026-12-20 it grew 7 more pixels (to 2179) so its muscle list's last row keeps its 10-point foot, and a ready muscle's line reads "Mon · 8 sets · Ready", not "ready Ready" (fixed in the drafted `TrainPlan.dc.html` too); `Workout.dc.html` grew 7 pixels (to 1387, in `canvas.json` and its `$preview` too) so the 52-point Log button isn't squeezed, decided on 2026-12-20; and `Zones.dc.html` computes its zone numbers by the rules in `docs/pulse/scoring.md` (heart-rate zone 1 by % of LTHR with no floor, boundaries rounded half to even, swim zones at CSS + 18, + 7, + 3 and − 2 s per 100 m with zone 5 open), decided on 2026-12-19; and `Connect.dc.html` lists "Steps" as its first health permission, not "Heart rate and HRV" (Pulse reads no heart rate from the phone's health store), and its calibration line reads "Recovery and sleep are calibrating" instead of "Recovery and sleep scores are live", decided on 2026-12-19; and `Strain.dc.html` has no "Day stress" row under Activities (Garmin's all-day stress doesn't count toward strain), decided on 2026-12-20. The next export overwrites them, so the canvas needs the same changes first.

Exported on 2026-12-18 from design-system version 1797623327-8942 and canvas version 1797630961-bff6.
