//! A small invented week built in Rust, with the constraint kinds the Python scheduler uses.
//!
//! The crate's `CpModelBuilder` has no intervals, no-overlap or cumulative, and keeps its proto private, so this
//! writes `CpModelProto` directly through a thin builder (`Model`), the way a port would (or a fork of the crate's
//! builder). The week: four sessions, each with options (a day and the starts it may take), at most one option per
//! session, no two things at once in a day (a fixed meeting included), the trips to the pool sharing their building
//! (cumulative), one session per sport a day, and dropping a session costs.

use cp_sat::ffi;
use cp_sat::proto::constraint_proto::Constraint;
use cp_sat::proto::{
    BoolArgumentProto, ConstraintProto, CpModelProto, CpObjectiveProto, CpSolverStatus,
    CumulativeConstraintProto, IntegerVariableProto, IntervalConstraintProto,
    LinearConstraintProto, LinearExpressionProto, NoOverlapConstraintProto, SatParameters,
};

#[derive(Default)]
struct Model {
    proto: CpModelProto,
}

fn expr(terms: &[(i32, i64)], offset: i64) -> LinearExpressionProto {
    LinearExpressionProto {
        vars: terms.iter().map(|t| t.0).collect(),
        coeffs: terms.iter().map(|t| t.1).collect(),
        offset,
    }
}

impl Model {
    fn var(&mut self, domain: Vec<i64>) -> i32 {
        self.proto.variables.push(IntegerVariableProto {
            name: String::new(),
            domain,
        });
        self.proto.variables.len() as i32 - 1
    }

    fn bool_var(&mut self) -> i32 {
        self.var(vec![0, 1])
    }

    /// A variable taking one of ``values`` (`Domain.from_values` in Python).
    fn var_from_values(&mut self, values: &[i64]) -> i32 {
        self.var(values.iter().flat_map(|&v| [v, v]).collect())
    }

    fn add(&mut self, constraint: Constraint, enforcement: Vec<i32>) -> i32 {
        self.proto.constraints.push(ConstraintProto {
            name: String::new(),
            enforcement_literal: enforcement,
            constraint: Some(constraint),
        });
        self.proto.constraints.len() as i32 - 1
    }

    /// `lo <= sum(coeff * var) <= hi`.
    fn linear(&mut self, terms: &[(i32, i64)], lo: i64, hi: i64) {
        let linear = LinearConstraintProto {
            vars: terms.iter().map(|t| t.0).collect(),
            coeffs: terms.iter().map(|t| t.1).collect(),
            domain: vec![lo, hi],
        };
        self.add(Constraint::Linear(linear), vec![]);
    }

    /// An interval of fixed ``size`` starting at ``start + offset``, present only when ``present`` is true (or
    /// always, with None): `new_optional_fixed_size_interval_var` in Python.
    fn interval(
        &mut self,
        start: Option<i32>,
        offset: i64,
        size: i64,
        present: Option<i32>,
    ) -> i32 {
        let begin = match start {
            Some(v) => expr(&[(v, 1)], offset),
            None => expr(&[], offset),
        };
        let mut end = begin.clone();
        end.offset += size;
        let interval = IntervalConstraintProto {
            start: Some(begin),
            end: Some(end),
            size: Some(expr(&[], size)),
        };
        self.add(
            Constraint::Interval(interval),
            present.into_iter().collect(),
        )
    }

    fn no_overlap(&mut self, intervals: Vec<i32>) {
        self.add(
            Constraint::NoOverlap(NoOverlapConstraintProto { intervals }),
            vec![],
        );
    }

    fn cumulative(&mut self, intervals: Vec<i32>, demands: &[i64], capacity: i64) {
        let cumulative = CumulativeConstraintProto {
            capacity: Some(expr(&[], capacity)),
            intervals,
            demands: demands.iter().map(|&d| expr(&[], d)).collect(),
        };
        self.add(Constraint::Cumulative(cumulative), vec![]);
    }

    fn minimize(&mut self, terms: &[(i32, i64)], offset: i64) {
        self.proto.objective = Some(CpObjectiveProto {
            vars: terms.iter().map(|t| t.0).collect(),
            coeffs: terms.iter().map(|t| t.1).collect(),
            offset: offset as f64,
            ..Default::default()
        });
    }
}

struct Session {
    sport: &'static str,
    minutes: i64,
    pool: bool,
    drop_cost: i64,
    /// (day, starts in minutes from midnight, cost)
    options: Vec<(usize, Vec<i64>, i64)>,
}

pub struct Week {
    pub ok: bool,
    pub summary: String,
}

pub fn week() -> Week {
    const GAP: i64 = 10;
    const TRIP: i64 = 20;
    let sessions = vec![
        Session {
            sport: "swim",
            minutes: 45,
            pool: true,
            drop_cost: 8,
            options: vec![(0, vec![390, 420], 0), (2, vec![390], 1)],
        },
        Session {
            sport: "run",
            minutes: 60,
            pool: false,
            drop_cost: 10,
            options: vec![(0, vec![1080], 0), (1, vec![1080, 1110], 0)],
        },
        Session {
            sport: "bike",
            minutes: 90,
            pool: false,
            drop_cost: 12,
            options: vec![(1, vec![1050], 2), (2, vec![1050], 0)],
        },
        Session {
            sport: "swim",
            minutes: 30,
            pool: true,
            drop_cost: 4,
            options: vec![(0, vec![420], 0), (2, vec![420], 0)],
        },
    ];
    // A meeting on day 2 from 17:00 to 18:00: the bike there can't start at 17:30 without overlapping it.
    let fixed = [(2usize, 1020i64, 1080i64)];

    let mut m = Model::default();
    let mut objective = Vec::new();
    let mut offset = 0;
    let mut by_day: Vec<Vec<i32>> = vec![Vec::new(); 3];
    let mut pool_trips: Vec<Vec<i32>> = vec![Vec::new(); 3];
    // The day's intervals that aren't at the pool (its sessions share the building with its trips).
    let mut not_pool: Vec<Vec<i32>> = vec![Vec::new(); 3];
    let mut sport_day: Vec<(usize, &str, i32)> = Vec::new();
    let mut chosen = Vec::new();
    for s in &sessions {
        let mut xs = Vec::new();
        for (day, starts, cost) in &s.options {
            let x = m.bool_var();
            let start = m.var_from_values(starts);
            let session = m.interval(Some(start), 0, s.minutes + GAP, Some(x));
            by_day[*day].push(session);
            if !s.pool {
                not_pool[*day].push(session);
            }
            if s.pool {
                pool_trips[*day].push(m.interval(Some(start), -TRIP, TRIP, Some(x)));
                pool_trips[*day].push(m.interval(Some(start), s.minutes, GAP + TRIP, Some(x)));
            }
            sport_day.push((*day, s.sport, x));
            objective.push((x, *cost));
            xs.push(x);
            chosen.push((s.sport, *day, x, start));
        }
        // At most one option; dropping costs drop_cost * (1 - sum(x)).
        m.linear(&xs.iter().map(|&x| (x, 1)).collect::<Vec<_>>(), 0, 1);
        offset += s.drop_cost;
        objective.extend(xs.iter().map(|&x| (x, -s.drop_cost)));
    }
    for (day, a, b) in fixed {
        let meeting = m.interval(None, a, b - a, None);
        by_day[day].push(meeting);
        not_pool[day].push(meeting);
    }
    for day in 0..3 {
        // The pool's trips may overlap each other and its sessions, but not anything else.
        let own = pool_trips[day].clone();
        if !own.is_empty() {
            let elsewhere = &not_pool[day];
            let demands: Vec<i64> = own
                .iter()
                .map(|_| 1)
                .chain(elsewhere.iter().map(|_| own.len() as i64))
                .collect();
            m.cumulative(
                own.iter().chain(elsewhere.iter()).copied().collect(),
                &demands,
                own.len() as i64,
            );
        }
        m.no_overlap(by_day[day].clone());
        for sport in ["swim", "run", "bike"] {
            let same: Vec<(i32, i64)> = sport_day
                .iter()
                .filter(|t| t.0 == day && t.1 == sport)
                .map(|t| (t.2, 1))
                .collect();
            if same.len() > 1 {
                m.linear(&same, 0, 1);
            }
        }
    }
    // A bool_or as the scheduler's `h >= v` rules compile to: at least one session on day 1.
    let day1: Vec<i32> = sport_day.iter().filter(|t| t.0 == 1).map(|t| t.2).collect();
    m.add(
        Constraint::BoolOr(BoolArgumentProto { literals: day1 }),
        vec![],
    );
    m.minimize(&objective, offset);

    let invalid = ffi::validate_cp_model(&m.proto);
    let params = SatParameters {
        num_workers: Some(1),
        random_seed: Some(0),
        max_deterministic_time: Some(30.0),
        ..Default::default()
    };
    let r = ffi::solve_with_parameters(&m.proto, &params);
    let placed: Vec<String> = chosen
        .iter()
        .filter(|c| r.solution.get(c.2 as usize) == Some(&1))
        .map(|c| format!("{} day {} at {}", c.0, c.1, r.solution[c.3 as usize]))
        .collect();
    // By hand: the meeting rules the bike out of day 2, so it goes on day 1 (cost 2), the run moves to day 0 (the
    // bike on day 1 overlaps both its starts there), and the swims split between days 0 and 2: the optimum is 2.
    let ok =
        invalid.is_empty() && r.status() == CpSolverStatus::Optimal && r.objective_value == 2.0;
    Week {
        ok,
        summary: format!(
            "{:?}, objective {}, {} {}",
            r.status(),
            r.objective_value,
            placed.join("; "),
            invalid
        ),
    }
}
