# MuscleMap

Front and back figures built from capsules (one per muscle region, `radius-pill` geometry), each filled by its readiness band: `state-high`, `state-mid`, `state-low`, or `surface-3` when untrained for 14 days.

- Muscles under 40 pulse twice (`dur-ambient`) when the map first appears, then stay still.
- Tap a muscle: it outlines in `ink`, others dim to 40%, and a sheet shows readiness, last trained, hard sets this week vs target, and when it will be ready.
- Paired muscles share one value. Always offer the list view toggle for screen readers: "Quads 31, rest; Glutes 29, rest; …".
