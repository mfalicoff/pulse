# Motion

Every animation in Pulse has a job: show that a number changed, show where something came from, or confirm an action. Durations and curves are tokens; nothing uses a raw value.

| Pattern | Trigger | What moves | Duration / easing | Reduce Motion |
| --- | --- | --- | --- | --- |
| Ring fill | First view of a score each day; pull to refresh | Ring arc draws from 0 to value with a 4% overshoot; number counts up in step | `dur-reveal`, `ease-spring` | Arc and number appear at final value |
| Score count | Any score value change | Digits roll vertically one step per digit | `dur-quick`, `ease-standard` | Cross-fade |
| Hero breathe | Today screen idle | Soft glow behind the hero ring scales 1.00 to 1.04 and back | `dur-ambient`, ease-in-out, loops | Static glow |
| Card expand | Tap a metric or score card | Card grows into the detail screen (shared element: ring and number keep their place) | `dur-base`, `ease-standard` | Cross-fade |
| Sheet | Open insight evidence, log set, filters | Slides up from bottom over `scrim`; drag to dismiss follows the finger | `dur-base`, `ease-enter` / `ease-exit` | Fade in place |
| Tab change | Tab bar tap | Indicator pill slides to the new tab; content cross-fades with 8px rise | `dur-quick`, `ease-standard` | Instant |
| Chart draw | Chart scrolls into view | Line draws left to right; bars grow from the baseline, staggered 20ms | `dur-base`, `ease-enter` | Appear |
| Muscle pulse | Muscle map shows a muscle under 40 | That muscle's fill pulses opacity 1.0 to 0.7 | `dur-ambient`, loops 2 times then stops | Static |
| Set logged | Tap check on a set | Check draws, row tints `muscle-soft`, body map muscle deepens one step | `dur-quick`, `ease-spring` | Instant tint |
| Sync | Pull to refresh | Ring track rotates once as a spinner, then ring fill plays | 1 turn per 1200ms, linear | Static "Syncing" label |
| Insight arrive | New insight after sync | Card slides in from 12px below and fades in, stagger 60ms | `dur-base`, `ease-enter` | Appear |

Haptics pair with motion on Android and iOS: light tick on tab change and segmented control, medium on set logged, success pattern when a daily target is hit.
