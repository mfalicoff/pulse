# MetricCard

One measured signal: label, value with unit, change against the user's own baseline, and a 7-day sparkline over the baseline band.

- Delta colour follows meaning, not direction: a higher resting HR is `state-mid`, a higher HRV is `state-high`. Neutral changes (weight on plan) stay `ink-muted`.
- The grey band in the spark is the baseline mean ± 1 SD; the last point is the dot.
- Two per row on phones (168px each at 360px width).
- Tap opens the metric's detail with a shared-element transition on the value.
