# Drafted artboards

Artboards for screens that aren't on the screens canvas, drafted by an agent from the Pulse design system. Nobody draws these screens on the canvas, so a human decided the agent designs them (the v1 and v3 "Needs design" screens in [product-scope.md](../../docs/pulse/product-scope.md), and the v2 plans screens in [plans.md](../../docs/pulse/plans.md#screens-to-design-design-cards-needed-before-building)). Each one is a design card like the canvas's, and is built only once a human has reviewed it.

They are drafted from:

- the design system in [`../source/design-system/`](../source/design-system): the tokens, the components, the brand book's principles and voice ([README.md](../source/design-system/README.md)) and [Motion.md](../source/design-system/Motion.md);
- the layouts and patterns of the designed screens in [`../source/screens/`](../source/screens) and their [cards](../cards/README.md): the header with its back link, cards on `surface-1`, lists with hairline rows, segmented controls, the bottom sheet, the zone bars and line charts of the workout details;
- what [docs/pulse](../../docs/pulse/README.md) lists for each screen, with invented sample data only.

| Path | What |
| --- | --- |
| `*.dc.html` | One artboard per screen, in the canvas's format (`{{…}}`, `<sc-for>`, `<sc-if>` and a `Component` with `renderVals()`), so [`scripts/design_cards.py`](../../scripts/design_cards.py) renders it like a canvas artboard. Shared styles sit in each file's `<helmet>` as classes |
| `canvas.json` | Each artboard's size and title, as the canvas's `canvas.json` gives them |

A card made from one of these has `"drafted": true` in [`cards.json`](../cards/cards.json), and its page says it was drafted by an agent. `check` fails when an artboard here isn't a card or isn't in `canvas.json`.

Unlike `../source/`, these files are edited here. If a drafted screen is later drawn on the canvas, export the canvas, point the card at the canvas's artboard, drop `"drafted"` and remove the file here.

`CheckInCycle.dc.html` is the canvas's `CheckIn.dc.html` with a Cycle section added; the rest of it is unchanged. The route maps on the walk and swim details use the run detail's map placeholder colours, which aren't tokens (map tiles may differ anyway), with the route drawn in a fixed light colour so it shows on the dark map in both themes.

`ImportMacroFactor.dc.html` (Settings, Import from MacroFactor) uses an upload icon, for its row on Settings, drawn in the same style that isn't in [`../icons`](../icons) yet: the export's download arrow turned upward (`M12 20V9M7 13.5l5-5 5 5M5 4h14`). The file picker the button opens is the system's (platform chrome).
`TodayPlan.dc.html` and `TrainPlan.dc.html` are the canvas's `Main.dc.html` and `Train.dc.html` with the plan's session of the day added (and, on Train, a Plans row); the rest of them is unchanged, apart from Today's first insight and its timeline's planned row, which now name the plan's session. The plans screens tag each session with its plan: every endurance plan takes the `strain` hue (cardio load), the primary plan at full value and a secondary plan at 45% opacity, with strength routines in `muscle`, and the plan's name always goes with its colour. Their icons bike, flag, calendar, watch, pause, skip and minus, first drawn here, are now in the design system's set ([`../icons`](../icons)), like the settings drafts' zones, units, bell, phone, tablet, download, trash and users.

`Fitness.dc.html`, `TabBarFitness.dc.html` and `TodayDay.dc.html` draft the owner's decisions of 2026-12-20: the Train tab becomes Fitness, with the activity history and Train as its first section, and Today steps back through past days. `TabBarFitness.dc.html` is the canvas's `TabBar.dc.html` with Fitness in Train's place, icon and all, and `TodayDay.dc.html` is the canvas's `Main.dc.html` with the day stepper in its header and a past day; the rest of them is unchanged. They are drafted variants, not edits to the canvas's artboards, so the built today and tab-bar cards stay as they are until a human approves the drafts. Fitness draws a swim icon (a swimmer over two waves) in the system's style that isn't in [`../icons`](../icons) yet.

`PlanSessionMove.dc.html` (the move or skip sheet) follows the owner's decision of 2026-12-20: a session moves only to a day of its own week that isn't over, as the API offers, so the sheet lists no day of the next week; and the skip line says what changes this week (from the API's changes: sessions moved, shortened, lengthened, dropped or placed), adding only that next week's plan takes the skip into account, not a specific change such as repeating a block.
