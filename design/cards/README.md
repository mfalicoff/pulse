# Design cards

A design card is one screen, sheet or component of the app as it must look: every state it lists, in the dark and the light theme, at its full scrolling height on a phone 390 logical pixels wide. Screens are built from cards only, and the goal is parity: the card's verdict is `matches` ([root AGENTS.md](../../AGENTS.md), "Design before screens"). What has to match and what may differ is in [visual-acceptance.md](../visual-acceptance.md).

Cards are made from the screens canvas exported to [`design/source/screens`](../source/screens). `cards.json` says which artboard each card comes from, which states it has and how to reach them. [`scripts/design_cards.py`](../../scripts/design_cards.py) renders them.

| Path | What |
| --- | --- |
| `cards.json` | The cards: id, title, the screen it covers (as named in [product-scope.md](../../docs/pulse/product-scope.md)), artboard, kind (`screen`, `sheet`, `component`), size, notes and states. Each state sets the artboard's `state` or `props`. Artboards that aren't cards are listed under `notCards`, with why. Edited by hand |
| `<card>/README.md` | The card's page: notes, and every state in dark and light side by side. Generated |
| `<card>/<state>.<theme>.png` | The renders, at 1× (one pixel per logical pixel), the size of the artboard. Generated |
| `renders.json` | What each card's renders were made from (a hash of the artboard, its imports, the card's entry, the renderer and the tokens) and the hash of each render. Generated |
| [`../visual-comparisons.json`](../visual-comparisons.json) | Each card's verdict on Android and iOS, the captures behind it and its deviations. Updated by the issue that builds or changes the screen |

## Commands

From the repository root:

```bash
uv run --script scripts/design_cards.py render [CARD ...]   # after a new canvas export or a change to cards.json
uv run --script scripts/design_cards.py check               # CI runs this
uv run --script scripts/design_cards.py compare CARD STATE THEME capture.png --diff diff.png
```

`render` needs Chromium and the network (the artboards load Inter and Space Grotesk from Google Fonts). It uses `--chromium PATH`, `$PULSE_CHROMIUM`, `chromium` or `google-chrome` on the PATH, or Playwright's own browser. It rewrites the named cards' renders and pages, `renders.json` and the index below.

`check` needs no browser. It fails when an artboard on the canvas is neither a card nor in `notCards`, when a card's size isn't its artboard's, when a card's renders are stale (its artboard, an import, its entry, the renderer or the tokens changed since they were made), when a render was changed by hand, when a page or this index is out of date, and when [`visual-comparisons.json`](../visual-comparisons.json) breaks its rules (below).

`compare` is the parity check for one appearance: it compares a capture of the built screen with the card's render, pixel by pixel. A pixel differs when a colour channel is more than 24 away; the screen matches when at most 0.5% of its pixels differ (`--tolerance` and `--threshold` change them). It prints the share and the box the differences fall in, and `--diff` writes the capture with the differing pixels in red. The capture is the whole scrolling content at the card's width with no status bar, at 1× or a whole multiple of it (a 2× or 3× capture is scaled down). Platform chrome and the other "may differ" items in [visual-acceptance.md](../visual-acceptance.md) are left out of the capture or masked to the card. The Flutter golden tests compare against the same renders.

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

A screen with no card isn't built ([product-scope.md](../../docs/pulse/product-scope.md) lists which still need a design). New cards come from new artboards on the canvas: export the canvas over `design/source/screens`, add the card to `cards.json` and render it.

## Cards

<!-- cards:start (generated by scripts/design_cards.py render) -->

| Card | Screen | Artboard | States |
| --- | --- | --- | --- |
| [today](today/README.md) | Today | `Main.dc.html` | default |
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
| [run-detail](run-detail/README.md) | Run detail | `Activity.dc.html` | default, pace, elevation |
| [ride-detail](ride-detail/README.md) | Ride detail | `Ride.dc.html` | default |
| [zones](zones/README.md) | Training zones | `Zones.dc.html` | default, hr-cycling, hr-reserve, pace, power, power-accepted, swim, auto-off |

<!-- cards:end -->
