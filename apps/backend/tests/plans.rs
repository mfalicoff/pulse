//! Plans (`src/plans.rs`) and the week solve (`src/plans/job.rs`) on SQLite and Postgres, with two invented users and
//! a fake planner:
//!
//! - the plans stored per user, the rules' changes written together, and the planning settings with their time zone;
//! - the week solve: nothing to do without plans or solved weeks; a triathlon plan's weeks built once, then this week
//!   and the next solved with the primary plan's week; a plan ended, the weeks ahead solved again with none; a change
//!   of planning settings building the weeks again from this week on, keeping the ones before;
//! - the adaptation rules: nothing to do without an active plan or a solved week; this week and the next sent as last
//!   solved, with the signals; each change added to its week's edits and the week solve asked for; a change for a week
//!   not sent left out; the next solve sending the edits;
//! - neither user's run reading or writing the other's plans or weeks.

mod common;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::{StatusCode, Uri};
use chrono::NaiveDate;
use common::fixtures;
use pulse_api::app::AppState;
use pulse_api::jobs::Outcome;
use pulse_api::plans::{
    self, Change, Goal, GoalType, NewPlan, PlanSport, Priority, RaceType, RecentRace, RunTemplate, Status, adapt, job,
};
use pulse_api::scope::UserScope;
use pulse_api::solved_weeks;
use serde_json::{Map, Value, json};

/// What the fake planner was asked: each request's path and body.
type Seen = Arc<Mutex<Vec<(String, Value)>>>;

fn fixture(function: &str, name: &str) -> Value {
    fixtures::cases("planner", function)
        .into_iter()
        .find(|c| c.name == format!("{function}/{name}.json"))
        .unwrap_or_else(|| panic!("no case {function}/{name}"))
        .output
}

/// A planner that builds every running plan as the half marathon fixture's weeks, every other plan as the Olympic fixture's weeks with a realistic goal time and solves every week as an unstarted week.
async fn fake(State(seen): State<Seen>, uri: Uri, body: Bytes) -> (StatusCode, String) {
    let body: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    seen.lock().unwrap().push((uri.path().to_owned(), body.clone()));
    match uri.path() {
        "/build-plan" if body["goal"]["kind"] == "run" => {
            (StatusCode::OK, fixture("build-plan", "half_marathon_running_plan").to_string())
        }
        "/build-plan" => (StatusCode::OK, fixture("build-plan", "goal_time_realistic").to_string()),
        "/solve-week" => {
            let mut out = fixture("solve-week", "week_not_started");
            out["week_start"] = body["week_start"].clone();
            // The placements are the first plan's sent, if any.
            if let Some(plan_id) = body["plans"].get(0).map(|p| p["plan_id"].clone()) {
                for p in out["placements"].as_array_mut().unwrap() {
                    p["plan_id"] = plan_id.clone();
                }
            }
            (StatusCode::OK, out.to_string())
        }
        "/adapt" => {
            // Red readiness eases this week's session, deep fatigue cuts the next week's hours, and a change for a week
            // that wasn't sent.
            let mut eased = fixture("adapt", "red_readiness_eases_today")["changes"][0].clone();
            eased["week_start"] = body["weeks"][0]["plan"]["week"]["start"].clone();
            let mut changes = vec![eased];
            if let Some(next) = body["weeks"].get(1) {
                let mut cut = fixture("adapt", "deep_fatigue_cuts_next_week")["changes"][0].clone();
                cut["week_start"] = next["plan"]["week"]["start"].clone();
                changes.push(cut);
            }
            let mut stray = changes[0].clone();
            stray["week_start"] = json!("2030-01-07");
            changes.push(stray);
            (StatusCode::OK, json!({ "changes": changes }).to_string())
        }
        _ => (StatusCode::NOT_FOUND, String::new()),
    }
}

async fn state(pool: &sqlx::AnyPool) -> (AppState, Seen) {
    let seen: Seen = Arc::default();
    let app = Router::new().fallback(fake).with_state(seen.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let state = AppState {
        db: pool.clone(),
        http: reqwest::Client::new(),
        planner: pulse_api::planner::Planner::new(&format!("http://{addr}/")).unwrap(),
        ready_timeout: Duration::from_millis(500),
        files_dir: std::env::temp_dir().join("pulse-test-files-unused"),
        secret_key: None,
        garmin: pulse_api::garmin::Garmin::new("http://127.0.0.1:9").unwrap(),
        intervals_url: "http://127.0.0.1:9".into(),
        auth_limiter: pulse_api::auth::limits::AuthLimiter::new(Default::default()),
    };
    (state, seen)
}

fn date(s: &str) -> NaiveDate {
    NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
}

fn ms(rfc3339: &str) -> i64 {
    chrono::DateTime::parse_from_rfc3339(rfc3339).unwrap().timestamp_millis()
}

fn olympic() -> NewPlan {
    NewPlan {
        name: "Invented Olympic".into(),
        sport: PlanSport::Triathlon,
        goal_type: GoalType::Event,
        goal: Goal { race_type: Some(RaceType::Olympic), event_name: Some("Lakeside".into()), ..Goal::default() },
        start_date: date("2027-02-01"),
        end_date: Some(date("2027-06-20")),
        priority: None,
    }
}

fn run_habit(name: &str) -> NewPlan {
    NewPlan {
        name: name.into(),
        sport: PlanSport::Run,
        goal_type: GoalType::Habit,
        goal: Goal { sessions_per_week: Some(3), ..Goal::default() },
        start_date: date("2027-02-01"),
        end_date: None,
        priority: None,
    }
}

/// An invented half marathon, as the planner's half marathon fixture plans it.
fn half_marathon() -> NewPlan {
    NewPlan {
        name: "Invented half".into(),
        sport: PlanSport::Run,
        goal_type: GoalType::Event,
        goal: Goal {
            template: Some(RunTemplate::HalfMarathon),
            event_name: Some("Riverside Half".into()),
            target_seconds: Some(6300),
            sessions_per_week: Some(4),
            long_run_day: Some(5),
            recent_race: Some(RecentRace { distance_km: 10.0, seconds: 2880 }),
            ..Goal::default()
        },
        start_date: date("2027-02-01"),
        end_date: Some(date("2027-05-02")),
        priority: None,
    }
}

fn paths(seen: &Seen) -> Vec<String> {
    seen.lock().unwrap().iter().map(|(p, _)| p.clone()).collect()
}

#[tokio::test]
async fn plans_and_their_rules_are_stored_per_user() {
    for test_db in common::databases_with_users(&["user-a", "user-b"]).await {
        let (pool, kind) = (&test_db.pool, test_db.kind);
        let (a, b) = (UserScope::system("user-a"), UserScope::system("user-b"));
        let today = date("2027-02-03");

        let (run, created) = plans::create(pool, &a, run_habit("Invented runs"), false, today).await.unwrap();
        assert!(created, "{kind}");
        assert_eq!(run.priority, Priority::Primary, "{kind}");
        let refused = plans::create(pool, &a, olympic(), false, today).await;
        assert!(matches!(refused, Err(plans::PlanError::Rule(plans::RuleError::SameSport { .. }))), "{kind}");
        // B's own running plan doesn't count against A's.
        let (b_plan, _) = plans::create(pool, &b, run_habit("Invented B runs"), false, today).await.unwrap();

        // The triathlon takes in A's running plan, which ends: both rows written together.
        let (tri, created) = plans::create(pool, &a, olympic(), true, today).await.unwrap();
        assert!(created, "{kind}");
        assert_eq!((tri.priority, tri.targets.len()), (Priority::Primary, 1), "{kind}");
        let run = plans::get(pool, &a, &run.id).await.unwrap().unwrap();
        assert_eq!((run.status, run.merged_into.as_deref()), (Status::Ended, Some(tri.id.as_str())), "{kind}");
        assert_eq!(plans::list(pool, &a).await.unwrap().len(), 2, "{kind}");

        // Neither user reaches the other's plans.
        assert_eq!(plans::get(pool, &b, &tri.id).await.unwrap(), None, "{kind}");
        let change = Change { status: Some(Status::Ended), ..Change::default() };
        assert!(matches!(plans::update(pool, &b, &tri.id, &change, today).await, Err(plans::PlanError::NotFound)));
        let b_plans = plans::list(pool, &b).await.unwrap();
        assert_eq!(b_plans.len(), 1, "{kind}");
        assert_eq!((b_plans[0].id.as_str(), b_plans[0].status), (b_plan.id.as_str(), Status::Active), "{kind}");

        // Planning settings and the time zone, each user's own.
        let mut settings = Map::new();
        settings.insert("rest_days".into(), json!([0]));
        plans::set_planning_settings(pool, &a, &settings, 5).await.unwrap();
        plans::set_time_zone(pool, &a, "Europe/Paris", 6).await.unwrap();
        plans::set_time_zone(pool, &b, "America/Toronto", 6).await.unwrap();
        let mine = plans::planning_settings(pool, &a).await.unwrap();
        assert_eq!((mine.settings, mine.time_zone.as_deref()), (settings, Some("Europe/Paris")), "{kind}");
        let theirs = plans::planning_settings(pool, &b).await.unwrap();
        assert_eq!((theirs.settings, theirs.time_zone.as_deref()), (Map::new(), Some("America/Toronto")), "{kind}");
        test_db.close().await;
    }
}

#[tokio::test]
async fn the_week_solve_builds_the_plans_weeks_and_solves_the_weeks_ahead() {
    for test_db in common::databases_with_users(&["user-a", "user-b"]).await {
        let (pool, kind) = (&test_db.pool, test_db.kind);
        let (a, b) = (UserScope::system("user-a"), UserScope::system("user-b"));
        let (state, seen) = state(pool).await;
        let wednesday = ms("2027-02-03T12:00:00Z");

        // Nothing to do without plans or solved weeks, and nothing asked of the planner.
        let report = job::run_at(&state, &a, wednesday).await.unwrap();
        assert_eq!(report.outcome, Outcome::NothingToDo, "{kind}");
        assert!(paths(&seen).is_empty(), "{kind}");

        let (tri, _) = plans::create(pool, &a, olympic(), false, date("2027-02-03")).await.unwrap();
        let report = job::run_at(&state, &a, wednesday).await.unwrap();
        assert_eq!(report.outcome, Outcome::Done, "{kind}");
        assert_eq!(report.built, std::slice::from_ref(&tri.id), "{kind}");
        assert_eq!(report.solved, [date("2027-02-01"), date("2027-02-08")], "{kind}");
        assert_eq!(paths(&seen), ["/build-plan", "/solve-week", "/solve-week"], "{kind}");
        {
            let seen = seen.lock().unwrap();
            let build = &seen[0].1;
            assert_eq!(build["goal"]["race_type"], "olympic", "{kind}");
            assert_eq!(build["goal"]["race_date"], "2027-06-20", "{kind}");
            assert_eq!(build["settings"]["activities"], json!([]), "{kind}: no one else's activities");
            assert!(build.get("finished_weeks").is_none(), "{kind}");
            let solve = &seen[1].1;
            assert_eq!(solve["week_start"], "2027-02-01", "{kind}");
            let plan = &solve["plans"][0];
            assert_eq!((&plan["plan_id"], &plan["priority"]), (&json!(tri.id), &json!("primary")), "{kind}");
            assert_eq!(plan["name"], json!(tri.name), "{kind}: the week's words name the plan");
            assert_eq!(plan["week"]["start"], "2027-02-01", "{kind}");
            assert!(plan["week"].get("sessions").is_none(), "{kind}: a solve takes the week without its sessions");
        }
        let stored = plans::get(pool, &a, &tri.id).await.unwrap().unwrap();
        assert_eq!(stored.weeks.as_ref().map(Vec::len), Some(20), "{kind}");
        let check = stored.goal_check.as_ref().expect("the goal check is stored with the weeks");
        assert_eq!(check.verdict, pulse_api::planner::Verdict::Realistic, "{kind}");
        // The thresholds in force go to the build, as to a solve: none set up here.
        assert!(seen.lock().unwrap()[0].1["settings"].get("ftp_w").is_none(), "{kind}");
        let weeks = solved_weeks::list(pool, &a, "2027-01-01", "2027-12-31").await.unwrap();
        assert_eq!(weeks.len(), 2, "{kind}");
        assert_eq!(weeks[1].plans[0]["week"]["start"], "2027-02-08", "{kind}");
        // B has nothing, and A's run reached none of B's data.
        assert!(solved_weeks::list(pool, &b, "2027-01-01", "2027-12-31").await.unwrap().is_empty(), "{kind}");
        assert_eq!(job::run_at(&state, &b, wednesday).await.unwrap().outcome, Outcome::NothingToDo, "{kind}");

        // The next run builds nothing again.
        seen.lock().unwrap().clear();
        job::run_at(&state, &a, wednesday).await.unwrap();
        assert_eq!(paths(&seen), ["/solve-week", "/solve-week"], "{kind}");

        // New planning settings: the weeks are built again from this week on, keeping the ones before.
        seen.lock().unwrap().clear();
        plans::set_planning_settings(pool, &a, &Map::new(), 7).await.unwrap();
        assert!(plans::get(pool, &a, &tri.id).await.unwrap().unwrap().weeks_stale, "{kind}");
        let next_wednesday = ms("2027-02-17T12:00:00Z");
        let report = job::run_at(&state, &a, next_wednesday).await.unwrap();
        assert_eq!(report.built, std::slice::from_ref(&tri.id), "{kind}");
        {
            let seen = seen.lock().unwrap();
            let finished = seen[0].1["finished_weeks"].as_array().unwrap();
            let starts: Vec<&str> = finished.iter().map(|w| w["start"].as_str().unwrap()).collect();
            assert_eq!(starts, ["2027-02-01", "2027-02-08"], "{kind}");
            assert!(finished[0].get("sessions").is_none(), "{kind}");
        }
        assert!(!plans::get(pool, &a, &tri.id).await.unwrap().unwrap().weeks_stale, "{kind}");
        // Past weeks keep what was planned: only this week and the next are solved.
        assert_eq!(report.solved, [date("2027-02-15"), date("2027-02-22")], "{kind}");

        // The plan ended: the weeks ahead are solved again with no plan, and past ones stay.
        seen.lock().unwrap().clear();
        let end = Change { status: Some(Status::Ended), ..Change::default() };
        plans::update(pool, &a, &tri.id, &end, date("2027-02-17")).await.unwrap();
        let report = job::run_at(&state, &a, next_wednesday).await.unwrap();
        assert_eq!(report.solved, [date("2027-02-15"), date("2027-02-22")], "{kind}");
        for (_, body) in seen.lock().unwrap().iter() {
            assert_eq!(body["plans"], json!([]), "{kind}");
        }
        let weeks = solved_weeks::list(pool, &a, "2027-01-01", "2027-12-31").await.unwrap();
        assert_eq!(weeks.len(), 4, "{kind}");
        assert_eq!(weeks[0].plans[0]["plan_id"], json!(tri.id), "{kind}: a past week keeps its plan");
        test_db.close().await;
    }
}

#[tokio::test]
async fn the_week_solve_runs_on_the_users_clock() {
    for test_db in common::databases_with_users(&["user-a"]).await {
        let (pool, kind) = (&test_db.pool, test_db.kind);
        let a = UserScope::system("user-a");
        let (state, seen) = state(pool).await;
        plans::create(pool, &a, olympic(), false, date("2027-02-03")).await.unwrap();
        // Sunday 23:30 in UTC is already Monday in Auckland: the week solved first is the new one.
        plans::set_time_zone(pool, &a, "Pacific/Auckland", 1).await.unwrap();
        let report = job::run_at(&state, &a, ms("2027-02-07T23:30:00Z")).await.unwrap();
        assert_eq!(report.solved, [date("2027-02-08"), date("2027-02-15")], "{kind}");
        let timezone = seen.lock().unwrap()[0].1["settings"]["timezone"].clone();
        assert_eq!(timezone, "Pacific/Auckland", "{kind}");
        test_db.close().await;
    }
}

#[tokio::test]
async fn the_adaptation_rules_add_their_changes_to_the_weeks_and_ask_for_a_solve() {
    for test_db in common::databases_with_users(&["user-a", "user-b"]).await {
        let (pool, kind) = (&test_db.pool, test_db.kind);
        let (a, b) = (UserScope::system("user-a"), UserScope::system("user-b"));
        let (state, seen) = state(pool).await;
        let wednesday = ms("2027-02-03T12:00:00Z");

        // No active plan, then a plan whose weeks aren't solved yet: nothing to do, nothing asked of the planner.
        assert_eq!(adapt::run_at(&state, &a, wednesday).await.unwrap().outcome, Outcome::NothingToDo, "{kind}");
        let (tri, _) = plans::create(pool, &a, olympic(), false, date("2027-02-03")).await.unwrap();
        assert_eq!(adapt::run_at(&state, &a, wednesday).await.unwrap().outcome, Outcome::NothingToDo, "{kind}");
        assert!(paths(&seen).is_empty(), "{kind}");

        job::run_at(&state, &a, wednesday).await.unwrap();
        let before = solved_weeks::list(pool, &a, "2027-01-01", "2027-12-31").await.unwrap();
        seen.lock().unwrap().clear();
        let report = adapt::run_at(&state, &a, wednesday).await.unwrap();
        assert_eq!(report.outcome, Outcome::Done, "{kind}");
        assert_eq!((report.changes, report.weeks), (2, vec![date("2027-02-01"), date("2027-02-08")]), "{kind}");
        assert_eq!(paths(&seen), ["/adapt"], "{kind}");
        {
            let seen = seen.lock().unwrap();
            let body = &seen[0].1;
            assert_eq!(body["today"], "2027-02-03", "{kind}");
            assert_eq!(body["settings"]["activities"], json!([]), "{kind}");
            // No training yet: no form or ramp; under-fuelling isn't read yet.
            let signals = &body["signals"];
            assert_eq!(
                (&signals["form"], &signals["ramp"], &signals["fuelling"]),
                (&Value::Null, &Value::Null, &Value::Null)
            );
            assert!(signals["readiness"].is_array(), "{kind}");
            let weeks = body["weeks"].as_array().unwrap();
            assert_eq!(weeks.len(), 2, "{kind}");
            for (sent, stored) in weeks.iter().zip(&before) {
                assert_eq!(sent["plan"], stored.plans[0], "{kind}: the week as last solved");
                assert_eq!(sent["plan"]["plan_id"], json!(tri.id), "{kind}");
                assert_eq!(sent["placements"], json!(stored.solution.placements), "{kind}");
                assert_eq!(sent["results"], json!([]), "{kind}");
            }
        }
        let after = solved_weeks::list(pool, &a, "2027-01-01", "2027-12-31").await.unwrap();
        let changes = |i: usize| after[i].edits.as_ref().unwrap()["changes"].as_array().unwrap().clone();
        assert_eq!(changes(0).len(), 1, "{kind}");
        assert_eq!((&changes(0)[0]["rule"], &changes(0)[0]["kind"]), (&json!("readiness"), &json!("easier")), "{kind}");
        assert_eq!((&changes(1)[0]["rule"], &changes(1)[0]["hours"]), (&json!("fatigue"), &json!(8.1)), "{kind}");
        assert_eq!(after.len(), 2, "{kind}: the stray week isn't stored");
        assert_eq!(after[0].solution, before[0].solution, "{kind}: the solve waits for the week solve");
        // The week solve is asked for now.
        let states = pulse_api::jobs::repo::states(pool, &a, wednesday).await.unwrap();
        let solve = states.iter().find(|s| s.kind == job::KIND).unwrap();
        assert!(solve.next_run_at <= wednesday, "{kind}");

        // The solve sends the week's edits with the rules' changes.
        seen.lock().unwrap().clear();
        job::run_at(&state, &a, wednesday).await.unwrap();
        {
            let seen = seen.lock().unwrap();
            assert_eq!(seen[0].1["edits"]["changes"][0]["rule"], "readiness", "{kind}");
            assert_eq!(seen[1].1["edits"]["changes"][0]["rule"], "fatigue", "{kind}");
        }

        // B has no plan: nothing to do, and A's runs reached none of B's data.
        assert_eq!(adapt::run_at(&state, &b, wednesday).await.unwrap().outcome, Outcome::NothingToDo, "{kind}");
        assert!(solved_weeks::list(pool, &b, "2027-01-01", "2027-12-31").await.unwrap().is_empty(), "{kind}");
        assert!(
            pulse_api::jobs::repo::states(pool, &b, wednesday).await.unwrap().iter().all(|s| s.kind != job::KIND),
            "{kind}"
        );
        test_db.close().await;
    }
}

#[tokio::test]
async fn a_plans_weeks_read_as_phases_targets_and_progress() {
    for test_db in common::databases_with_users(&["user-a"]).await {
        let (pool, kind) = (&test_db.pool, test_db.kind);
        let a = UserScope::system("user-a");
        let (state, _) = state(pool).await;
        let (tri, _) = plans::create(pool, &a, olympic(), false, date("2027-02-03")).await.unwrap();
        let view = plans::handlers::view(tri.clone(), date("2027-02-03"));
        assert!(view.progress.is_none() && view.phases.is_none() && view.goal_check.is_none(), "{kind}: not built");

        job::run_at(&state, &a, ms("2027-02-03T12:00:00Z")).await.unwrap();
        let tri = plans::get(pool, &a, &tri.id).await.unwrap().unwrap();
        // Week 3 of the fixture's 20, in Base.
        let view = serde_json::to_value(plans::handlers::view(tri, date("2027-02-17"))).unwrap();
        assert_eq!(
            view["progress"],
            json!({"stage": "in_progress", "week": 3, "weeks": 20, "phase": "base", "weeks_left": 17})
        );
        let phases = view["phases"].as_array().unwrap();
        assert_eq!(phases[0]["first_week"], 1, "{kind}");
        assert_eq!(phases.last().unwrap()["last_week"], 20, "{kind}");
        let weeks = view["weeks"].as_array().unwrap();
        assert_eq!(weeks.len(), 20, "{kind}");
        let when: Vec<&str> = weeks[..4].iter().map(|w| w["when"].as_str().unwrap()).collect();
        assert_eq!(when, ["past", "past", "current", "ahead"], "{kind}");
        assert!(weeks[2]["sessions"].as_u64().unwrap() > 0 && weeks[2]["tss"].as_u64().unwrap() > 0, "{kind}");
        assert_eq!(view["goal_check"]["verdict"], "realistic", "{kind}");
        test_db.close().await;
    }
}

#[tokio::test]
async fn a_preview_builds_and_solves_without_storing_anything() {
    for test_db in common::databases_with_users(&["user-a", "user-b"]).await {
        let (pool, kind) = (&test_db.pool, test_db.kind);
        let (a, b) = (UserScope::system("user-a"), UserScope::system("user-b"));
        let (state, seen) = state(pool).await;
        let zone = pulse_api::macrofactor::Zone::get("Europe/Lisbon").unwrap();
        let wednesday = ms("2027-02-03T12:00:00Z");

        // A's running plan is there; B's triathlon doesn't count against A's preview.
        let (b_tri, _) = plans::create(pool, &b, olympic(), false, date("2027-02-03")).await.unwrap();
        let (run, _) = plans::create(pool, &a, run_habit("Invented runs"), false, date("2027-02-03")).await.unwrap();
        let refused = plans::preview::preview(&state, &a, olympic(), false, &zone, wednesday).await;
        assert!(
            matches!(refused, Err(plans::preview::PreviewError::Plan(plans::PlanError::Rule(_)))),
            "{kind}: a plan of the same sport is refused"
        );
        assert!(paths(&seen).is_empty(), "{kind}");

        let preview = plans::preview::preview(&state, &a, olympic(), true, &zone, wednesday).await.unwrap();
        assert!(!preview.merged, "{kind}: a triathlon takes the running plan in, as a new plan");
        assert_eq!(preview.plan.priority, Priority::Primary, "{kind}");
        assert_eq!(paths(&seen), ["/build-plan", "/solve-week"], "{kind}");
        let overview = preview.overview.as_ref().unwrap();
        assert_eq!(overview.weeks.len(), 20, "{kind}");
        assert_eq!(overview.progress.week, Some(1), "{kind}");
        assert_eq!(preview.goal_check.as_ref().unwrap().verdict, pulse_api::planner::Verdict::Realistic, "{kind}");
        {
            let seen = seen.lock().unwrap();
            let solve = &seen[1].1;
            assert_eq!(solve["week_start"], "2027-02-01", "{kind}: the first week that isn't over");
            assert_eq!(solve["plans"].as_array().unwrap().len(), 1, "{kind}");
            assert_eq!(solve["plans"][0]["plan_id"], plans::preview::PREVIEW_ID, "{kind}");
        }
        // The week's sessions are the preview's placements, by day and time, with their minutes and stress.
        let first = preview.first_week.as_ref().unwrap();
        assert_eq!(first.start_date, date("2027-02-01"), "{kind}");
        assert!(!first.sessions.is_empty(), "{kind}");
        let days: Vec<_> = first.sessions.iter().map(|s| s.day).collect();
        assert!(days.windows(2).all(|w| w[0] <= w[1]) && days.iter().all(Option::is_some), "{kind}");
        assert_eq!(first.minutes, first.sessions.iter().map(|s| s.minutes).sum::<u32>(), "{kind}");
        assert!(first.tss > 0, "{kind}");

        // Nothing stored: A's plans and weeks as they were, no job asked for; B's untouched.
        let mine = plans::list(pool, &a).await.unwrap();
        assert_eq!((mine.len(), mine[0].id.as_str(), mine[0].status), (1, run.id.as_str(), Status::Active), "{kind}");
        assert!(solved_weeks::list(pool, &a, "2027-01-01", "2027-12-31").await.unwrap().is_empty(), "{kind}");
        let states = pulse_api::jobs::repo::states(pool, &a, wednesday).await.unwrap();
        assert!(states.iter().all(|s| s.kind != job::KIND), "{kind}");
        assert_eq!(plans::list(pool, &b).await.unwrap()[0].weeks, None, "{kind}");

        // A cycling plan isn't built yet: no planner call, no weeks.
        seen.lock().unwrap().clear();
        let mut ride = run_habit("Invented rides");
        ride.sport = PlanSport::Bike;
        let preview = plans::preview::preview(&state, &a, ride, false, &zone, wednesday).await.unwrap();
        assert_eq!(preview.plan.priority, Priority::Secondary, "{kind}");
        assert!(!preview.merged && preview.overview.is_none() && preview.first_week.is_none(), "{kind}");
        assert!(paths(&seen).is_empty(), "{kind}");

        // Merged into B's triathlon, the preview is that plan's.
        let preview = plans::preview::preview(&state, &b, run_habit("Invented B runs"), true, &zone, wednesday).await;
        let preview = preview.unwrap();
        assert!(preview.merged, "{kind}");
        assert_eq!(preview.plan.id, b_tri.id, "{kind}");
        assert_eq!(preview.plan.targets.len(), 1, "{kind}");
        test_db.close().await;
    }
}

#[tokio::test]
async fn a_running_plans_template_and_inputs_are_stored_and_build_its_weeks() {
    for test_db in common::databases_with_users(&["user-a", "user-b"]).await {
        let (pool, kind) = (&test_db.pool, test_db.kind);
        let (a, b) = (UserScope::system("user-a"), UserScope::system("user-b"));
        let (state, seen) = state(pool).await;
        let monday = ms("2027-02-01T12:00:00Z");

        // A running plan without a template has no weeks to build.
        plans::create(pool, &b, run_habit("Invented runs"), false, date("2027-02-01")).await.unwrap();
        assert!(job::run_at(&state, &b, monday).await.unwrap().built.is_empty(), "{kind}");
        assert!(paths(&seen).is_empty(), "{kind}: nothing built, and no week to solve");

        // With its template, the goal and its inputs are stored, and sent as the planner's `run` goal.
        let (half, _) = plans::create(pool, &a, half_marathon(), false, date("2027-02-01")).await.unwrap();
        let stored = plans::get(pool, &a, &half.id).await.unwrap().unwrap();
        assert_eq!(stored.goal, half_marathon().goal, "{kind}");
        assert!(stored.buildable(), "{kind}");
        let report = job::run_at(&state, &a, monday).await.unwrap();
        assert_eq!(report.built, std::slice::from_ref(&half.id), "{kind}");
        assert_eq!(paths(&seen), ["/build-plan", "/solve-week", "/solve-week"], "{kind}");
        {
            let seen = seen.lock().unwrap();
            let fixture_goal = &fixtures::cases("planner", "build-plan")
                .into_iter()
                .find(|c| c.name == "build-plan/half_marathon_running_plan.json")
                .unwrap()
                .input["goal"];
            assert_eq!(&seen[0].1["goal"], fixture_goal, "{kind}: the goal the planner's fixture plans");
            assert_eq!(seen[1].1["plans"][0]["goal"], *fixture_goal, "{kind}: the solve's plan week carries it");
            assert_eq!(seen[1].1["plans"][0]["week"]["start"], "2027-02-01", "{kind}");
        }
        let stored = plans::get(pool, &a, &half.id).await.unwrap().unwrap();
        assert_eq!(stored.weeks.as_ref().map(Vec::len), Some(13), "{kind}");
        assert!(stored.goal_check.is_some(), "{kind}");
        // B's plan stays unbuilt, and B sees none of A's.
        assert!(plans::list(pool, &b).await.unwrap().iter().all(|p| p.weeks.is_none()), "{kind}");
        test_db.close().await;
    }
}

#[test]
fn a_habit_template_without_a_date_sends_no_end() {
    let mut plan = plans::Plan {
        id: "p".into(),
        name: "Invented start".into(),
        sport: PlanSport::Run,
        goal_type: GoalType::Habit,
        goal: Goal { template: Some(RunTemplate::StartRunning), run_minutes: Some(1), ..Goal::default() },
        targets: Vec::new(),
        start_date: date("2027-02-01"),
        end_date: None,
        priority: Priority::Primary,
        status: Status::Active,
        ended_on: None,
        merged_into: None,
        weeks: None,
        weeks_stale: false,
        goal_check: None,
        created_at: 0,
        updated_at: 0,
    };
    let fixture_goal = fixtures::cases("planner", "build-plan")
        .into_iter()
        .find(|c| c.name == "build-plan/start_running_without_a_date.json")
        .unwrap()
        .input["goal"]
        .clone();
    assert_eq!(plan.planner_goal(), Some(fixture_goal));
    // A habit's end date is the plan's last day, not a race.
    plan.end_date = Some(date("2027-04-04"));
    assert_eq!(plan.planner_goal().unwrap()["end_date"], "2027-04-04");
    assert!(plan.planner_goal().unwrap().get("race_date").is_none());
    // A cycling plan has no weeks until its catalogue comes.
    plan.sport = PlanSport::Bike;
    assert_eq!(plan.planner_goal(), None);
}
