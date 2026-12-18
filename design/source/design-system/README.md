# Pulse

Pulse is a personal training, recovery and nutrition app for Android and iOS. It turns Garmin, MacroFactor and workout data into six scores and a short list of things to do today. This system is the single source for its colours, type, spacing, motion and components.

## Principles

1. **One number first.** Every screen leads with one score the user can act on. Everything else sits below it and explains it.
2. **Your baseline, not the population's.** Values are shown against the user's own 7-day or 60-day baseline ("58 ms, +6% vs baseline"), never against a generic norm.
3. **Colour means a domain.** Each score owns one hue: `recovery` green, `strain` orange, `sleep` periwinkle, `fuel` yellow, `muscle` coral. A hue never appears outside its domain, so colour alone tells the user where they are.
4. **Show the why.** Any score or insight opens to the inputs that made it. No black boxes.
5. **Dark first.** Most checks happen at 6 am and 11 pm. The dark theme is primary; the light theme is a full equal.

## Voice

- Short, plain, second person. "Lift first, run tonight." Not "It is recommended that you consider…"
- Numbers with units and a comparison: "HRV 58 ms, 6% above your baseline."
- Suggest, never diagnose: "Signs of illness. Rest today." Never "You are sick."
- No exclamation marks, no emoji, no streak guilt. Praise is specific: "Pace at 140 bpm is 18 s/km faster than in October."
- Sentence case everywhere except the `overline` style, which is uppercase.

## Colour

Semantic tokens only; never a raw hex in product code.

| Role | Tokens | Rule |
| --- | --- | --- |
| Ground | `bg`, `surface-1`, `surface-2`, `surface-3`, `line` | Screens on `bg`; cards on `surface-1`; wells inside cards on `surface-2`. Cards are flat: a 1px `line` border in light theme, none in dark. |
| Text | `ink`, `ink-muted`, `ink-faint` | `ink-faint` is for axis ticks and disabled text only (about 3.5:1). |
| Domains | `recovery`, `strain`, `sleep`, `fuel`, `muscle` and each `-soft` | Full value for rings, lines and numbers; `-soft` for washes and badge grounds. Domain text on its own `-soft` passes 4.5:1. |
| Bands | `state-high`, `state-mid`, `state-low` | Recovery and readiness bands. Always paired with a number or word; in dark theme the three differ in lightness (mid lightest, low darkest) for colour-blind users. |
| Macros | `fuel` (protein), `carbs`, `fat` | Macro bars and the glycogen gauge. |
| Sleep stages | `ink-faint` (awake), `sleep-light` (light), `sleep` (REM), `deep` (deep) | Hypnogram bands, top to bottom. |

Text on a full-value domain colour uses `on-accent`.

## Type

Two families, both from Google Fonts: **Space Grotesk** for numerals (its open, squared figures read at a glance and give scores a face), **Inter** for everything else. Numerals always use tabular figures (`font-variant-numeric: tabular-nums`) so counting numbers don't jitter.

- `score-xl` 64px appears once per app screen at most (Today's hero ring).
- `title-l` once per screen. Cards use `title-m` or an `overline` plus a value.
- Minimum text size is 11px (`overline`); running text never below 15px.

## Space, shape, elevation

A 4px grid. Screen margins `space-4`; gaps between cards `space-3`; between sections `space-6`. Cards use `radius-lg`, buttons `radius-md`, sheets `radius-xl`. Only sheets and the floating tab bar carry `shadow-sheet`; everything else is flat and separated by tone.

## Motion

Motion explains change in the data; it is never decoration. See the Motion section for every pattern and its timing.

- Durations: `dur-instant` 100ms, `dur-quick` 200ms, `dur-base` 320ms, `dur-reveal` 900ms, `dur-ambient` 4s.
- Easing: `ease-standard` default, `ease-enter` for arrivals, `ease-exit` for departures, `ease-spring` only for ring fills and success.
- Reduce Motion: rings and numbers appear at their final value, sheets cross-fade, ambient loops stop.

## Iconography

24px stroke icons, 1.75px stroke, round caps and joins, drawn on a 24 grid with 2px padding. They inherit `currentColor`. Tab bar icons sit in `ink-muted` and switch to `ink` with a filled pill behind them when active. The set is in Assets / Icons.

## Data visualisation

- **Rings** for 0–100 scores; **arc gauge** (270°) for Strain's 0–21 scale.
- **Line with baseline band** for HRV, resting HR, weight: the band is the user's 60-day mean ± 1 SD in the domain's `-soft` tint.
- **Bars** for daily load and weekly sets; the current day is full value, past days at 40% opacity.
- **Body map** for muscle readiness, coloured by band.
- Axis text uses `label` in `ink-faint`; gridlines `line`. No 3D, no gradients on data.

## Components

Score ring, Strain gauge, Metric card, Insight card, Muscle map, Macro bars, Trend chart, Hypnogram, Button, Segmented control, Chip, List row, Tab bar, Bottom sheet. Each has a live preview and usage notes under Components. They are written as plain HTML and CSS (`components/bundle.css`, prefix `pu-`) so they translate directly to Flutter or React Native.
