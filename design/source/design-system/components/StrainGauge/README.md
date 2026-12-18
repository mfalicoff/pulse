# StrainGauge

Strain on its 0–21 log scale as a 270° arc, with today's target band as a thin inner arc.

- The open side faces down so the number sits in the visual centre.
- Target band = the range the Recovery score allows today (green 14–18, yellow 10–14, red 0–10). When the arc enters the band the label changes to "On target"; past the top, "Over target" in `state-mid`.
- Fills live during a workout; each update animates `dur-quick`.
- Consumer provides: value (one decimal), target low and high.
