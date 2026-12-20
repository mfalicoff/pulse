//! Each user's own muscle half-lives, learned from soreness check-ins ([scoring.md, Muscle readiness](../../../docs/pulse/scoring.md#muscle-readiness-per-muscle-and-overall),
//! Calibration).
//!
//! The muscle model ([`crate::muscle_readiness`]) starts every muscle at its size's default half-life. When a morning
//! check-in reports a region sore (2 or more: `sore` or `very`) while a muscle of that region, trained in the
//! [`TRAINED_WITHIN_DAYS`] days before, shows as ready at the check-in, the model cleared that muscle's fatigue faster
//! than this person recovers: its half-life is raised by [`RAISE`]. Bounds keep one sore week from running it away:
//! at most one raise per muscle every [`DAYS_BETWEEN_RAISES`] days, and never above [`MAX_FACTOR`] times the default.
//!
//! The factors live in `muscle_half_lives`, one row per user and muscle raised; [`factors`] feeds them to the day's
//! scores ([`crate::days`]). The [`MuscleCalibration`] job looks at the last [`WINDOW_DAYS`] days of check-ins once a
//! day, and soon after a check-in that reports soreness. Every public function takes the [`UserScope`] the data
//! belongs to, and every query is scoped to it. Nothing is logged but what ran.

use std::collections::BTreeMap;
use std::time::Duration;

use chrono::{NaiveDate, TimeDelta};
use sqlx::AnyPool;

use crate::app::AppState;
use crate::check_ins::{self, Soreness, SorenessLevel, StoredCheckIn};
use crate::days::{self, DaysError, LastTrained, Model};
use crate::exercises::Muscle;
use crate::jobs::{Job, JobError, JobFuture, Outcome};
use crate::macrofactor::Zone;
use crate::muscle_readiness::{self as mr, MuscleState};
use crate::scope::UserScope;

/// The job's stable name.
pub const KIND: &str = "muscle_calibration";
/// How often it runs for each user; a check-in that reports soreness asks for a run straight away.
pub const EVERY: Duration = Duration::from_secs(24 * 60 * 60);
/// What one raise multiplies a muscle's half-life by.
pub const RAISE: f64 = 1.10;
/// The longest a learned half-life gets, as a multiple of the default.
pub const MAX_FACTOR: f64 = 1.5;
/// A muscle is raised at most once in this many days, so one sore week raises it once.
pub const DAYS_BETWEEN_RAISES: i64 = 7;
/// Soreness counts against a muscle trained this many days before the check-in, or fewer: soreness from training
/// peaks within about 3 days.
pub const TRAINED_WITHIN_DAYS: i64 = 3;
/// How many days of check-ins each run looks back over, so a missed run catches up.
pub const WINDOW_DAYS: i64 = 7;

/// Why reading or writing the half-lives failed. No variant carries a value, so each can be logged as it is.
#[derive(Debug, thiserror::Error)]
pub enum CalibrationError {
    #[error("the database refused the query or could not be reached")]
    Database(#[from] sqlx::Error),
    #[error("a stored half-life could not be read")]
    Corrupt,
}

/// A muscle's learned half-life.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Adjustment {
    /// Multiplies the muscle's default half-life: 1.1 after one raise, at most [`MAX_FACTOR`].
    pub factor: f64,
    /// The local date of the check-in that last raised it.
    pub raised_on: NaiveDate,
}

/// The muscles a check-in region covers. The check-in asks about six regions; muscles no region covers (the delts,
/// abs and adductors) are never raised.
pub fn region_muscles(soreness: &Soreness) -> Vec<(Option<SorenessLevel>, &'static [Muscle])> {
    use Muscle::*;
    vec![
        (soreness.quads, &[Quads]),
        (soreness.hamstrings, &[Hamstrings]),
        (soreness.glutes, &[Glutes]),
        (soreness.calves, &[Calves]),
        (soreness.back, &[Lats, UpperBack, LowerBack]),
        (soreness.chest_arms, &[Chest, Biceps, Triceps, Forearms]),
    ]
}

/// The muscles of every region the check-in reports sore or very sore, in [`Muscle::ALL`]'s order.
pub fn sore_muscles(soreness: &Soreness) -> Vec<Muscle> {
    let sore: Vec<Muscle> = region_muscles(soreness)
        .into_iter()
        .filter(|(level, _)| level.is_some_and(|l| l >= SorenessLevel::Sore))
        .flat_map(|(_, muscles)| muscles.iter().copied())
        .collect();
    Muscle::ALL.into_iter().filter(|m| sore.contains(m)).collect()
}

/// The factor a raise on `on` takes a muscle to, or `None` when it can't be raised: it was raised fewer than
/// [`DAYS_BETWEEN_RAISES`] days before (the same check-in included), or is at [`MAX_FACTOR`] already.
pub fn raised(current: Option<&Adjustment>, on: NaiveDate) -> Option<f64> {
    let factor = current.map_or(1.0, |a| a.factor);
    if current.is_some_and(|a| on < a.raised_on + TimeDelta::days(DAYS_BETWEEN_RAISES)) {
        return None;
    }
    let next = (factor * RAISE).min(MAX_FACTOR);
    (next > factor + 1e-9).then_some(next)
}

/// The muscles a check-in on `on` raises, with their new factors: each sore muscle that `last_trained` within
/// [`TRAINED_WITHIN_DAYS`] days before `on` and that `muscles` (its readiness at the check-in) shows as ready.
pub fn decide(
    on: NaiveDate,
    sore: &[Muscle],
    muscles: &[MuscleState],
    last_trained: &BTreeMap<Muscle, LastTrained>,
    adjustments: &BTreeMap<Muscle, Adjustment>,
) -> Vec<(Muscle, f64)> {
    let recent = on - TimeDelta::days(TRAINED_WITHIN_DAYS);
    sore.iter()
        .filter(|m| last_trained.get(m).is_some_and(|l| l.date >= recent && l.date <= on))
        .filter(|m| muscles.iter().any(|s| s.muscle == **m && s.band == mr::Band::Ready))
        .filter_map(|m| raised(adjustments.get(m), on).map(|f| (*m, f)))
        .collect()
}

#[derive(sqlx::FromRow)]
struct Row {
    muscle: String,
    factor: f64,
    raised_on: String,
}

/// `user`'s learned half-lives, by muscle.
pub async fn list(pool: &AnyPool, user: &UserScope) -> Result<BTreeMap<Muscle, Adjustment>, CalibrationError> {
    let rows = crate::query_as!(
        Row,
        "SELECT muscle, factor, raised_on FROM muscle_half_lives WHERE user_id = $1 ORDER BY muscle",
        user.user_id()
    )
    .fetch_all(pool)
    .await?;
    rows.into_iter()
        .map(|r| {
            let muscle = Muscle::from_name(&r.muscle).ok_or(CalibrationError::Corrupt)?;
            let raised_on =
                NaiveDate::parse_from_str(&r.raised_on, "%Y-%m-%d").map_err(|_| CalibrationError::Corrupt)?;
            Ok((muscle, Adjustment { factor: r.factor, raised_on }))
        })
        .collect()
}

/// `user`'s half-life factors by muscle, as the muscle model takes them ([`mr::Settings::half_life_factors`]).
pub async fn factors(pool: &AnyPool, user: &UserScope) -> Result<BTreeMap<Muscle, f64>, CalibrationError> {
    Ok(list(pool, user).await?.into_iter().map(|(m, a)| (m, a.factor)).collect())
}

/// Stores `user`'s half-life for `muscle`, replacing the one before.
pub async fn save(
    pool: &AnyPool,
    user: &UserScope,
    muscle: Muscle,
    adjustment: &Adjustment,
    at: i64,
) -> Result<(), CalibrationError> {
    let raised_on = adjustment.raised_on.format("%Y-%m-%d").to_string();
    crate::query!(
        "INSERT INTO muscle_half_lives (user_id, muscle, factor, raised_on, updated_at) VALUES ($1, $2, $3, $4, $5)
         ON CONFLICT (user_id, muscle) DO UPDATE SET
            factor = excluded.factor, raised_on = excluded.raised_on, updated_at = excluded.updated_at",
        user.user_id(),
        muscle.as_str(),
        adjustment.factor,
        raised_on,
        at
    )
    .execute(pool)
    .await?;
    Ok(())
}

/// What one run did.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Report {
    /// The check-ins that reported soreness, looked at.
    pub sore_check_ins: usize,
    /// Each raise, in order: the muscle, the check-in's date and the new factor.
    pub raised: Vec<(Muscle, NaiveDate, f64)>,
}

/// The muscle calibration job.
#[derive(Debug, Clone, Copy, Default)]
pub struct MuscleCalibration;

impl Job for MuscleCalibration {
    fn kind(&self) -> &'static str {
        KIND
    }

    fn every(&self) -> Duration {
        EVERY
    }

    fn run<'a>(&'a self, state: &'a AppState, user: &'a UserScope) -> JobFuture<'a> {
        Box::pin(async move {
            let report = calibrate(&state.db, user, crate::db::now_ms()).await.map_err(|e| match e {
                DaysError::Database => JobError::DATABASE,
                DaysError::Corrupt => JobError::new("corrupt_data"),
            })?;
            tracing::info!(job = KIND, raised = report.raised.len(), "muscle half-lives checked");
            Ok(if report.sore_check_ins == 0 { Outcome::NothingToDo } else { Outcome::Done })
        })
    }
}

fn parse(d: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(d, "%Y-%m-%d").ok()
}

/// The moment a check-in speaks for: when it was last saved, within its own local day and not after `now`.
fn check_in_at(c: &StoredCheckIn, date: NaiveDate, zone: &Zone, now: i64) -> i64 {
    let start = days::day_start(zone, date);
    let end = days::day_start(zone, date + TimeDelta::days(1)) - 1;
    c.updated_at.clamp(start, end.max(start)).min(now)
}

/// Raises `user`'s half-lives from their check-ins of the last [`WINDOW_DAYS`] days, oldest first, at `now`.
pub async fn calibrate(pool: &AnyPool, user: &UserScope, now: i64) -> Result<Report, DaysError> {
    // A local date can be a day either side of UTC's.
    let today_utc = days::local_date(&Zone::utc(), now);
    let from = today_utc - TimeDelta::days(WINDOW_DAYS + 1);
    let fmt = |d: NaiveDate| d.format("%Y-%m-%d").to_string();
    let sore: Vec<(NaiveDate, StoredCheckIn, Vec<Muscle>)> =
        check_ins::list(pool, user, &fmt(from), &fmt(today_utc + TimeDelta::days(1)))
            .await?
            .into_iter()
            .filter_map(|c| {
                let muscles = sore_muscles(&c.check_in.soreness);
                (!muscles.is_empty()).then_some((parse(&c.local_date)?, c, muscles))
            })
            .collect();
    let mut report = Report { sore_check_ins: sore.len(), raised: Vec::new() };
    let Some((latest, last_check_in, _)) = sore.last() else {
        return Ok(report);
    };
    let zone = Zone::fixed(last_check_in.check_in.utc_offset_min).unwrap_or_else(Zone::utc);
    let date = days::local_date(&zone, now).max(*latest);

    let mut adjustments = list(pool, user).await?;
    let inputs = days::load(pool, user, date, zone.clone(), now).await?;
    let mut model = Model::new(&inputs);
    let sessions = model.strength_sessions();
    let sets = mr::work_sets(&sessions, &inputs.resolver);
    let cardio = model.cardio();

    for (on, c, muscles) in &sore {
        if *on < date - TimeDelta::days(WINDOW_DAYS) {
            continue;
        }
        let at = check_in_at(c, *on, &zone, now);
        model.muscle_settings.half_life_factors = adjustments.iter().map(|(m, a)| (*m, a.factor)).collect();
        let readiness = model.muscles_at(at, &sets, &cardio);
        let last = days::last_trained(&sets, &cardio, &model.muscle_settings, &zone, at);
        for (muscle, factor) in decide(*on, muscles, &readiness.muscles, &last, &adjustments) {
            let adjustment = Adjustment { factor, raised_on: *on };
            save(pool, user, muscle, &adjustment, now).await?;
            adjustments.insert(muscle, adjustment);
            report.raised.push((muscle, *on, factor));
        }
    }
    Ok(report)
}

/// Whether a check-in reports soreness that could raise a half-life, so saving it asks for a run.
pub fn reports_soreness(soreness: &Soreness) -> bool {
    !sore_muscles(soreness).is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::muscle_readiness::band;

    fn date(d: &str) -> NaiveDate {
        parse(d).unwrap()
    }

    fn state(muscle: Muscle, readiness: f64) -> MuscleState {
        MuscleState {
            muscle,
            fatigue: 0.0,
            readiness,
            band: band(readiness),
            estimated: false,
            range: None,
            recent_load: 1.0,
        }
    }

    fn trained(pairs: &[(Muscle, &str)]) -> BTreeMap<Muscle, LastTrained> {
        pairs.iter().map(|(m, d)| (*m, LastTrained { date: date(d), sets: Some(3.0), what: None })).collect()
    }

    #[test]
    fn sore_regions_map_to_their_muscles_from_sore_up() {
        let s = Soreness {
            quads: Some(SorenessLevel::Light),
            back: Some(SorenessLevel::Sore),
            chest_arms: Some(SorenessLevel::Very),
            calves: Some(SorenessLevel::None),
            ..Soreness::default()
        };
        assert_eq!(
            sore_muscles(&s),
            [
                Muscle::Chest,
                Muscle::Biceps,
                Muscle::Triceps,
                Muscle::Forearms,
                Muscle::Lats,
                Muscle::UpperBack,
                Muscle::LowerBack
            ]
        );
        assert!(reports_soreness(&s));
        assert!(!reports_soreness(&Soreness { quads: Some(SorenessLevel::Light), ..Soreness::default() }));
        assert!(!reports_soreness(&Soreness::default()));
    }

    #[test]
    fn a_raise_is_ten_percent_a_week_apart_and_capped() {
        let on = date("2026-03-10");
        assert!((raised(None, on).unwrap() - 1.1).abs() < 1e-12);
        let a = Adjustment { factor: 1.1, raised_on: on };
        // The same check-in, and any within the week, can't raise it again.
        assert_eq!(raised(Some(&a), on), None);
        assert_eq!(raised(Some(&a), date("2026-03-16")), None);
        assert_eq!(raised(Some(&a), date("2026-03-01")), None);
        assert!((raised(Some(&a), date("2026-03-17")).unwrap() - 1.21).abs() < 1e-12);
        // Capped at 1.5, and no further.
        let near = Adjustment { factor: 1.45, raised_on: on };
        assert_eq!(raised(Some(&near), date("2026-04-01")), Some(MAX_FACTOR));
        let top = Adjustment { factor: MAX_FACTOR, raised_on: on };
        assert_eq!(raised(Some(&top), date("2026-04-01")), None);

        // A sore week, every day, raises once; a sore month stays under the cap.
        let mut current: Option<Adjustment> = None;
        let start = date("2026-03-01");
        for day in 0..120 {
            let on = start + TimeDelta::days(day);
            if let Some(factor) = raised(current.as_ref(), on) {
                current = Some(Adjustment { factor, raised_on: on });
            }
            if day == 6 {
                assert!((current.unwrap().factor - 1.1).abs() < 1e-12);
            }
        }
        assert_eq!(current.unwrap().factor, MAX_FACTOR);
    }

    #[test]
    fn only_ready_recently_trained_sore_muscles_are_raised() {
        let on = date("2026-03-10");
        let sore = [Muscle::Glutes, Muscle::Quads, Muscle::Hamstrings, Muscle::Calves];
        let muscles = [
            state(Muscle::Quads, 92.0),      // ready, trained 2 days before: raised
            state(Muscle::Hamstrings, 70.0), // trainable: the model already says it is tired
            state(Muscle::Glutes, 95.0),     // ready, but trained 5 days before
            state(Muscle::Calves, 99.0),     // ready, never trained
        ];
        let last = trained(&[
            (Muscle::Quads, "2026-03-08"),
            (Muscle::Hamstrings, "2026-03-08"),
            (Muscle::Glutes, "2026-03-05"),
        ]);
        let none = BTreeMap::new();
        let out = decide(on, &sore, &muscles, &last, &none);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].0, Muscle::Quads);
        assert!((out[0].1 - 1.1).abs() < 1e-12);

        // Trained on the check-in's own day (before it) counts; already raised this week doesn't.
        let last = trained(&[(Muscle::Quads, "2026-03-10")]);
        assert_eq!(decide(on, &[Muscle::Quads], &muscles, &last, &none).len(), 1);
        let raised = BTreeMap::from([(Muscle::Quads, Adjustment { factor: 1.1, raised_on: date("2026-03-07") })]);
        assert!(decide(on, &[Muscle::Quads], &muscles, &last, &raised).is_empty());
    }

    #[test]
    fn a_fixed_zone_is_named_by_its_offset() {
        assert_eq!(Zone::fixed(60).unwrap().name(), "UTC+01:00");
        assert_eq!(Zone::fixed(-330).unwrap().name(), "UTC-05:30");
        assert!(Zone::fixed(26 * 60).is_none());
    }
}
