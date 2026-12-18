# ScoreRing

A 0–100 score drawn as a ring in its domain colour, with the number in the centre.

- **Sizes:** hero `xl` (220px, 16px stroke, `score-xl` numeral, breathing glow) once on Today; compact `md` (88px, 8px stroke, `metric` numeral) in rows of three or in cards.
- **Colour:** the arc uses the domain token (`recovery`, `sleep`, `fuel`, `muscle`); the track is `surface-2`. For Recovery the number takes the band colour (`state-high/mid/low`) so the band reads without the ring.
- **Motion:** arc fills from 0 with `dur-reveal` and `ease-spring` on the first view of the day; under Reduce Motion it appears at its value.
- **Accessibility:** expose as one element, "Recovery 82 of 100, ready to push". Set `--val` to the score.
- Consumer provides: value, domain, label line.
