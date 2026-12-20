//! The client of `pulse-planner` (`apps/planner`), over the internal planner contract (`contracts/planner.yaml`):
//! `/healthz`, `/solve-week`, `/build-plan` and `/adapt`, JSON over HTTP on the compose network.
//!
//! The planner is stateless: it stores nothing and reads no clock, so every request carries what it needs, and
//! `pulse-api` keeps the answers ([`crate::solved_weeks`]). [`solve`] builds a week's request from the user's data and
//! stores the solved week.
//!
//! The contract's open objects (tri-planner's `Settings` and `WeekEdits`, a plan's week, a placement, a decision) stay
//! JSON here: `pulse-api` stores and sends them back as the planner gave them, and reads only the fields it needs. The
//! types below are the contract's request and response bodies; `tests/planner.rs` reads every case in
//! `contracts/fixtures/planner/` through them, so a field the contract adds and these types drop fails there.
//!
//! Errors carry a status at most, never a body: the planner's messages name fields, but a request holds health data, and
//! nothing of it is logged.

pub mod solve;

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use reqwest::StatusCode;
use reqwest::header::CONTENT_TYPE;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// How long one call may take. A week's solve has a deterministic limit (`scheduler.DETERMINISTIC`) that ends well
/// inside it; this only stops a planner that hangs.
pub const TIMEOUT: Duration = Duration::from_secs(120);

/// Why a call to the planner failed. No variant carries a value, so each can be logged as it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum PlannerError {
    /// The planner couldn't be reached, or didn't answer within [`TIMEOUT`].
    #[error("the planner could not be reached")]
    Unreachable,
    /// The planner refused the request as not matching its contract (422 `invalid_request`): `pulse-api`'s own bug.
    #[error("the planner refused the request as invalid")]
    InvalidRequest,
    /// The plan's goal leaves no plan (422 `invalid_goal`), such as a race under 6 weeks away.
    #[error("the plan's goal leaves no plan")]
    InvalidGoal,
    /// The planner failed (5xx), or answered with a status the contract doesn't name.
    #[error("the planner failed ({status})")]
    Failed { status: u16 },
    /// The planner answered with a body that doesn't match the contract.
    #[error("the planner sent something unexpected")]
    Unexpected,
}

impl PlannerError {
    /// The stable snake_case code a job or an endpoint reports.
    pub const fn code(self) -> &'static str {
        match self {
            PlannerError::Unreachable => "planner_unreachable",
            PlannerError::InvalidRequest => "planner_invalid_request",
            PlannerError::InvalidGoal => "invalid_goal",
            PlannerError::Failed { .. } => "planner_failed",
            PlannerError::Unexpected => "planner_unexpected",
        }
    }
}

/// The planner's client. Cheap to clone: clones share the connection pool.
#[derive(Clone)]
pub struct Planner {
    http: reqwest::Client,
    base_url: Arc<str>,
}

impl Planner {
    /// A client of the planner at `base_url` (`PULSE_PLANNER_URL`), each call cut off after [`TIMEOUT`].
    pub fn new(base_url: &str) -> Result<Self, reqwest::Error> {
        let http = reqwest::Client::builder().timeout(TIMEOUT).build()?;
        Ok(Planner { http, base_url: Arc::from(base_url.trim_end_matches('/')) })
    }

    /// The base URL requests go to.
    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    /// Whether the planner's `/healthz` answers 200 within `timeout`, for `/readyz`.
    pub async fn healthz(&self, timeout: Duration) -> bool {
        let url = format!("{}/healthz", self.base_url);
        match self.http.get(url).timeout(timeout).send().await {
            Ok(res) => res.status().is_success(),
            Err(_) => false,
        }
    }

    /// `POST /solve-week`: places one week's sessions.
    pub async fn solve_week(&self, request: &SolveWeekRequest) -> Result<SolveWeekResponse, PlannerError> {
        self.post("/solve-week", request).await
    }

    /// `POST /build-plan`: a plan's goal in, its weeks out.
    pub async fn build_plan(&self, request: &BuildPlanRequest) -> Result<BuildPlanResponse, PlannerError> {
        self.post("/build-plan", request).await
    }

    /// `POST /adapt`: the adaptation rules' changes to the current and next week.
    pub async fn adapt(&self, request: &AdaptRequest) -> Result<AdaptResponse, PlannerError> {
        self.post("/adapt", request).await
    }

    async fn post<B: Serialize, R: DeserializeOwned>(&self, path: &str, body: &B) -> Result<R, PlannerError> {
        let body = serde_json::to_vec(body).map_err(|_| PlannerError::InvalidRequest)?;
        let res = self
            .http
            .post(format!("{}{path}", self.base_url))
            .header(CONTENT_TYPE, "application/json")
            .body(body)
            .send()
            .await
            .map_err(|_| PlannerError::Unreachable)?;
        let status = res.status();
        let bytes = res.bytes().await.map_err(|_| PlannerError::Unreachable)?;
        if status == StatusCode::OK {
            return serde_json::from_slice(&bytes).map_err(|_| PlannerError::Unexpected);
        }
        if status == StatusCode::UNPROCESSABLE_ENTITY {
            let code = serde_json::from_slice::<ErrorBody>(&bytes).map(|e| e.code).unwrap_or_default();
            return Err(if code == "invalid_goal" { PlannerError::InvalidGoal } else { PlannerError::InvalidRequest });
        }
        Err(PlannerError::Failed { status: status.as_u16() })
    }
}

/// The contract's `Error`. Its message names fields only, but it is never logged or stored all the same.
#[derive(Deserialize)]
struct ErrorBody {
    code: String,
}

/// A day's training stress (`DayLoad`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DayLoad {
    /// `YYYY-MM-DD`.
    pub date: String,
    pub tss: f64,
}

/// A day's readiness verdict (`DayReadiness`): `green`, `yellow` or `red`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DayReadiness {
    /// `YYYY-MM-DD`.
    pub date: String,
    pub level: String,
}

/// Training already done in the week (`DoneActivity`), on the user's clock where it happened.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DoneActivity {
    pub id: String,
    pub sport: String,
    /// `YYYY-MM-DD`.
    pub date: String,
    /// `HH:MM`.
    pub start: String,
    pub minutes: u32,
    /// The planned session it was matched or linked to. Pulse doesn't link activities to planned sessions yet.
    #[serde(default)]
    pub session_id: Option<String>,
}

/// `POST /solve-week`'s body (`SolveWeekRequest`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SolveWeekRequest {
    /// The week's Monday, `YYYY-MM-DD`.
    pub week_start: String,
    /// The user's date now.
    pub today: String,
    /// The user's time now, `HH:MM`.
    pub now: String,
    /// tri-planner's `Settings`, as JSON.
    pub settings: Map<String, Value>,
    /// Every active plan's week (`WeekPlan`), one at most until v2.
    pub plans: Vec<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub day_before: Option<Value>,
    #[serde(default)]
    pub recent_load: Vec<DayLoad>,
    #[serde(default)]
    pub readiness: Vec<DayReadiness>,
    #[serde(default)]
    pub done: Vec<DoneActivity>,
    /// tri-planner's `WeekEdits`, as JSON.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edits: Option<Value>,
    #[serde(default)]
    pub pins: Vec<Value>,
    /// The last solve's placements of this week, as it returned them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub previous: Option<Vec<Value>>,
    #[serde(default)]
    pub forecast: Vec<Value>,
}

/// A session no day fit (`DroppedSession`), and why in plain words.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DroppedSession {
    pub session: Value,
    /// The plan that gave it up, in a week solved over several plans.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan_id: Option<String>,
    pub reason: String,
}

/// `POST /solve-week`'s answer (`SolveWeekResponse`): the placements and the explanation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SolveWeekResponse {
    pub week_start: String,
    /// Each placed session (`Placement`), with its workout; sent back as the next solve's `previous`.
    pub placements: Vec<Value>,
    pub dropped: Vec<DroppedSession>,
    /// What was already in the days (`FixedEvent`).
    pub fixed: Vec<Value>,
    /// The trade-offs, in plain words.
    pub trade_offs: Vec<String>,
    /// The trade-offs the user decides (`decisions.Decision`).
    pub decisions: Vec<Value>,
    /// The pins the solve couldn't keep, and why, by session id.
    pub not_kept: BTreeMap<String, String>,
    pub cost: u64,
    pub optimal: bool,
    /// This week's Sunday, for the next week's `day_before`.
    #[serde(default)]
    pub day_after: Option<Value>,
    /// The week's load budget (`LoadBudget`); `None` when the load before the week set none, or from an older
    /// planner.
    #[serde(default)]
    pub budget: Option<LoadBudget>,
    /// Fields a later planner adds, kept so a stored week loses nothing.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// The week's load budget (`LoadBudget`): the most its training may add up to with acute:chronic at most 1.3 and
/// fitness rising at most 7 a week, and the fitness going into the week.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct LoadBudget {
    pub fitness: f64,
    pub tss: f64,
}

/// `POST /build-plan`'s body (`BuildPlanRequest`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BuildPlanRequest {
    pub today: String,
    pub settings: Map<String, Value>,
    /// The plan's `Goal`: a triathlon's race or a running plan (`RaceGoal`, `RunGoal`).
    pub goal: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finished_weeks: Option<Vec<Value>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub starting_volume: Option<Value>,
}

/// `POST /build-plan`'s answer (`BuildPlanResponse`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BuildPlanResponse {
    /// The plan's weeks (`PlanWeek`) with their sessions.
    pub weeks: Vec<Value>,
    pub phase_notes: Vec<String>,
    /// The goal time's realism check; none without a goal time.
    #[serde(default)]
    pub goal_check: Option<GoalCheck>,
}

/// The goal time's realism check (`GoalCheck`): the goal against today's estimate and the best the weeks left can
/// reasonably reach.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GoalCheck {
    pub verdict: Verdict,
    pub goal_seconds: i64,
    pub estimate_seconds: i64,
    pub reachable_seconds: i64,
    pub realistic_seconds: i64,
    pub weeks_left: i64,
    /// The sports estimated at the typical pace, for want of a threshold.
    pub missing: Vec<String>,
    pub legs: Vec<GoalLeg>,
}

/// The realism check in one word.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    /// Today's estimate already makes the goal.
    Ahead,
    /// The weeks left can reasonably bring it.
    Realistic,
    /// A leg's goal needs more than the weeks left can bring.
    OutOfReach,
    /// No threshold to judge any leg by.
    Unknown,
}

/// One leg's (or transition's) share of the goal against its estimates.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GoalLeg {
    pub name: String,
    /// None for a transition.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sport: Option<String>,
    pub goal_seconds: i64,
    pub estimate_seconds: i64,
    pub reachable_seconds: i64,
    pub from_threshold: bool,
    pub out_of_reach: bool,
}

/// `POST /adapt`'s body (`AdaptRequest`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AdaptRequest {
    pub today: String,
    pub settings: Map<String, Value>,
    /// What the rules read (`adaptation.Signals`).
    pub signals: Value,
    /// The current week, and the next one when there is one (`AdaptWeek`).
    pub weeks: Vec<Value>,
}

/// `POST /adapt`'s answer (`AdaptResponse`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AdaptResponse {
    /// Each change (`WeekChange`), with its rule and reason.
    pub changes: Vec<Value>,
}
