# send_workouts

Golden cases for `apps/planner/src/tri_planner/send_workouts.py`: sending planned swim, bike and run workouts to the
watch through intervals.icu. Each placed session becomes one intervals.icu event per watch workout (two for a brick,
one per part for a session on the commute), and a send brings intervals.icu's calendar in line with the plan: it
creates what is new, updates what moved or changed, removes what the re-plan dropped and leaves the rest alone.

Every athlete, session, key and event id here is invented.

- `planned` takes `settings` (only the fields it reads), `week_start` (the week's Monday), `placement` (a
  `scheduler.Placement`: `session`, `day` 0 to 6 from Monday, `window`, `start` as `HH:MM`, `minutes`, `indoor`,
  `shortened` and `legs`, each `direction`, `start` and `minutes`), `weight_kg` (or `null`), `hot` and `effort`, the
  race effort for the session's day (`races.race_pace`, as `pulse-planner`'s solve gives each placement in its
  `race_effort`: `swim_css_plus_s`, `bike_ftp`, `run_threshold`). It gives each
  workout's `key` (`<week_start>/<session_id>`, then `/<part>` for a brick's `bike` and `run` or a commute's
  `to_work`, `home` and `window`), `week_start`, `session_id`, `part`, `day` and `event`, the intervals.icu event:
  `category`, `start_date_local` (the day at the start of the session or its part), `type` (`Swim`, `Ride`, `Run`),
  `name`, `description` (the workout text, as in `watch_workouts/intervals_text`), `moving_time` (seconds), `indoor`
  (a swim always is), `target` (`POWER`, then `PACE`, then `HR` by the first the steps use, else `AUTO`) and
  `external_id` (the key). Race-pace steps are held to the race effort for the session's day (`races.race_pace`): the
  race type's usual effort without a goal time, the goal's with one. Long sessions carry the fuelling sentence
  (`nutrition.session_fuelling` with `weight_kg` and `hot`).
- `fingerprint` is the first 32 hex digits of the SHA-256 of the event as Python's `json.dumps(event,
  sort_keys=True)` writes it: keys sorted, `", "` and `": "` between items, non-ASCII characters as `\uXXXX`
  escapes (the en dash in "RPE 1–2" is `\u2013`), `true`, `false` and `null`, integers without a decimal point.
- `send` and `withdraw` run on a store holding the rows in `sent` (what was sent before: `key`, `week_start`,
  `session_id`, `part`, `day`, `event_id`, `fingerprint`, `sent_at`, `updated_at`, `error`, `failed_at`) and an
  intervals.icu calendar holding the event ids in `calendar.events`. A created event gets the id `calendar.next_id`,
  then the ones after it. `calendar.answers` makes some calls fail: each matches a `verb` (`POST`, `PUT`, `DELETE`)
  and, when given, the `event_id` (or for `POST` the event's `external_id`), and answers its `status`, or a reply
  without an id (`"no_id": true`). `calendar.unreachable` makes every call fail to connect. An event id not on the
  calendar answers 404.
- `send` takes `today`, `now` (UTC) and `only` (the session keys of "Send now", without a part, or `null` for the
  daily send), and `plan`: every watch workout of the solved weeks, as `planned` gives them. The send reads the ones
  in the weeks it asks for from `today` on: the 7 days from `today`, and every later week holding a workout already
  sent. `connected` is `false` when no intervals.icu key is saved. Its output is the `result` (`connected` and the
  `created`, `updated`, `removed` and `unchanged` counts, or `null` when the send failed), `raised` (the failure's
  message, the first of the send, or `null`), the `calls` made in order (`verb`, `event_id` for `PUT` and `DELETE`,
  `external_id` for `POST` and `PUT`), the `sent` rows afterwards by key, and `last_send`, the summary Settings shows
  (`null` after a "Send now" or when nothing was sent).
- `withdraw` takes `today` and `key_saved`; its output is the `result` (`removed`, `left`, `error`), the `calls` and
  the `sent` rows afterwards. `withdrawn_text` is the Settings sentence for a `withdraw` result.

Failures are worded for the athlete; a refused key (401, 403) or an unreachable server stops the send, and every
workout still to send is marked failed with that message without a call. Any other failure marks only its workout
and the send goes on. A refused removal keeps the row, so the next send removes it.

Tolerance: none needed. Every output is a string, an integer, a boolean or `null`.

## Functions

- `planned/`: `easy_run_outdoors`, `ride_indoors_power`, `swim_always_indoors`, `long_ride_with_fuelling`, `long_run_hot`, `brick`, `race_pace_run_with_a_goal`, `race_pace_run_without_a_goal`, `no_thresholds`, `heart_rate_only`, `miles`, `commute_legs_and_window`, `commute_both_legs`, `strength_not_sent`
- `fingerprint/`: `minimal`, `non_ascii_escaped`, `booleans_nulls_and_nesting`, `event_run_1`, `event_brick_1_bike`, `event_brick_1_run`, `event_bike_1_to_work`, `event_bike_1_home`, `event_bike_1`
- `send/`: `not_connected`, `first_send`, `nothing_changed`, `moved_session_updated`, `dropped_session_removed`, `deleted_on_intervals_sent_again`, `removal_already_gone`, `later_session_kept_up_to_date`, `later_session_dropped`, `earlier_failure_cleared`, `failed_send_tried_again`, `key_refused`, `key_refused_on_removal`, `unreachable`, `one_workout_turned_down`, `update_rate_limited`, `server_error_on_removal`, `unexpected_reply`, `send_now_beyond_the_7_days`, `send_now_resends_unchanged`, `brick_part_dropped`
- `withdraw/`: `nothing_sent`, `removes_today_on`, `failed_sends_forgotten`, `already_gone`, `one_refused`, `key_refused`, `no_key_saved`
- `withdrawn_text/`: `nothing`, `one_removed`, `several_removed`, `one_left_with_reason`, `several_left_without_reason`

## Generating

Generated by `apps/planner/src/tri_planner/fixtures/send_workouts.py`; never edit these files by hand. From `apps/planner`:

```bash
uv run python -m tri_planner.fixtures            # write every module's fixtures
uv run python -m tri_planner.fixtures --check    # fail when they are out of date
```
