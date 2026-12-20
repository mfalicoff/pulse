//! `src/send_workouts.rs` against the golden cases tri-planner's `send_workouts.py` gave
//! (`contracts/fixtures/send_workouts`): the events each placement becomes, their fingerprints, and what a send and a
//! withdrawal do to the store and to an intervals.icu calendar held in memory (the fixtures' `_Calendar`), through the
//! real [`IntervalsIcu`] client. Every case of every function must match exactly; a function folder without a runner
//! here fails the test.

mod common;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Mutex;

use chrono::{DateTime, NaiveDate, Utc};
use common::fixtures::{self, Case};
use pulse_api::nutrition;
use pulse_api::send_workouts::{
    self, Http, IntervalsIcu, Placement, Planned, Rows, Sent, StoreFailed, Verb, Withdrawn,
};
use pulse_api::watch_workouts::Settings;
use serde_json::{Value, json};

const MODULE: &str = "send_workouts";
const BASE_URL: &str = "https://intervals.icu";

fn date(v: &Value) -> NaiveDate {
    NaiveDate::parse_from_str(v.as_str().expect("a date"), "%Y-%m-%d").expect("an ISO date")
}

fn time(v: &Value) -> Option<DateTime<Utc>> {
    v.as_str().map(|s| DateTime::parse_from_rfc3339(s).expect("an ISO time").with_timezone(&Utc))
}

fn time_json(t: Option<DateTime<Utc>>) -> Value {
    t.map_or(Value::Null, |t| json!(t.format("%Y-%m-%dT%H:%M:%S+00:00").to_string()))
}

fn opt_str(v: &Value) -> Option<String> {
    v.as_str().map(str::to_owned)
}

// The store

fn sent_row(r: &Value) -> Sent {
    Sent {
        key: r["key"].as_str().unwrap().to_owned(),
        week_start: date(&r["week_start"]),
        session_id: r["session_id"].as_str().unwrap().to_owned(),
        part: r["part"].as_str().unwrap().to_owned(),
        day: date(&r["day"]),
        event_id: opt_str(&r["event_id"]),
        fingerprint: opt_str(&r["fingerprint"]),
        sent_at: time(&r["sent_at"]),
        updated_at: time(&r["updated_at"]),
        error: opt_str(&r["error"]),
        failed_at: time(&r["failed_at"]),
    }
}

fn row_json(s: &Sent) -> Value {
    json!({
        "key": s.key,
        "week_start": s.week_start.to_string(),
        "session_id": s.session_id,
        "part": s.part,
        "day": s.day.to_string(),
        "event_id": s.event_id,
        "fingerprint": s.fingerprint,
        "sent_at": time_json(s.sent_at),
        "updated_at": time_json(s.updated_at),
        "error": s.error,
        "failed_at": time_json(s.failed_at),
    })
}

/// The rows in memory, by key, as the store keeps them.
#[derive(Default)]
struct Memory(BTreeMap<String, Sent>);

impl Rows for Memory {
    async fn save(&mut self, row: &Sent) -> Result<(), StoreFailed> {
        self.0.insert(row.key.clone(), row.clone());
        Ok(())
    }

    async fn forget(&mut self, key: &str) -> Result<(), StoreFailed> {
        self.0.remove(key);
        Ok(())
    }
}

impl Memory {
    fn from_input(input: &Value) -> (Memory, Vec<Sent>) {
        let before: Vec<Sent> = input["sent"].as_array().unwrap().iter().map(sent_row).collect();
        let memory = Memory(before.iter().map(|s| (s.key.clone(), s.clone())).collect());
        // What the send reads, in the store's order (by key).
        let ordered = memory.0.values().cloned().collect();
        (memory, ordered)
    }

    fn json(&self) -> Value {
        Value::Array(self.0.values().map(row_json).collect())
    }
}

// The calendar

struct Calendar {
    events: BTreeSet<String>,
    next_id: i64,
    answers: Vec<Value>,
    unreachable: bool,
    calls: Vec<Value>,
}

/// intervals.icu's events endpoints in memory, behind the real client.
struct Fake(Mutex<Calendar>);

impl Fake {
    fn new(spec: &Value) -> Fake {
        Fake(Mutex::new(Calendar {
            events: spec["events"]
                .as_array()
                .map(|a| a.iter().map(|e| e.as_str().unwrap().to_owned()).collect())
                .unwrap_or_default(),
            next_id: spec["next_id"].as_i64().unwrap_or(9001),
            answers: spec["answers"].as_array().cloned().unwrap_or_default(),
            unreachable: spec["unreachable"].as_bool().unwrap_or(false),
            calls: Vec::new(),
        }))
    }

    fn calls(&self) -> Value {
        Value::Array(self.0.lock().unwrap().calls.clone())
    }

    fn answer(&self, verb: Verb, url: &str, body: Option<&str>) -> Result<(u16, Value), ()> {
        let mut c = self.0.lock().unwrap();
        let path = url.split('?').next().unwrap();
        assert!(path.starts_with(&format!("{BASE_URL}/api/v1/athlete/0/events")), "{path}");
        let rest = path.rsplit_once("/events").unwrap().1.trim_start_matches('/');
        let event_id = (!rest.is_empty()).then(|| rest.to_owned());
        let event: Option<Value> = body.map(|b| serde_json::from_str(b).expect("a JSON body"));
        let external_id = event.as_ref().map(|e| e["external_id"].as_str().unwrap().to_owned());
        let mut call = json!({"verb": verb.as_str()});
        if let Some(id) = &event_id {
            call["event_id"] = json!(id);
        }
        if let Some(x) = &external_id {
            call["external_id"] = json!(x);
        }
        c.calls.push(call);
        if c.unreachable {
            return Err(());
        }
        for a in &c.answers {
            let which = a["event_id"].as_str();
            let matches = which.is_none_or(|w| Some(w) == event_id.as_deref() || Some(w) == external_id.as_deref());
            if a["verb"] == verb.as_str() && matches {
                if a["no_id"].as_bool().unwrap_or(false) {
                    return Ok((200, json!({"name": "no id here"})));
                }
                return Ok((u16::try_from(a["status"].as_u64().unwrap()).unwrap(), json!({"error": "no"})));
            }
        }
        if verb == Verb::Post {
            let new = c.next_id;
            c.next_id += 1;
            c.events.insert(new.to_string());
            return Ok((200, json!({"id": new})));
        }
        let id = event_id.unwrap_or_default();
        if !c.events.contains(&id) {
            return Ok((404, json!({"error": "Not found"})));
        }
        if verb == Verb::Delete {
            c.events.remove(&id);
        }
        Ok((200, json!({"id": id.parse::<i64>().unwrap()})))
    }
}

impl Http for &Fake {
    async fn request(&self, verb: Verb, url: String, body: Option<String>) -> Result<(u16, Vec<u8>), ()> {
        self.answer(verb, &url, body.as_deref()).map(|(status, body)| (status, body.to_string().into_bytes()))
    }
}

// The runners

fn planned_json(p: &Planned) -> Value {
    json!({
        "key": p.key,
        "week_start": p.week_start.to_string(),
        "session_id": p.session_id,
        "part": p.part,
        "day": p.day.to_string(),
        "event": p.event,
    })
}

fn planned(input: &Value) -> Value {
    let settings: Settings = serde_json::from_value(input["settings"].clone()).unwrap();
    let fuel: nutrition::Settings = serde_json::from_value(input["settings"].clone()).unwrap();
    let mut placement = input["placement"].clone();
    placement["race_effort"] = input["effort"].clone();
    let p: Placement = serde_json::from_value(placement).expect("a placement");
    let out = send_workouts::planned(
        &settings,
        Some(&fuel),
        date(&input["week_start"]),
        &p,
        input["weight_kg"].as_f64(),
        input["hot"].as_bool().unwrap(),
    );
    Value::Array(out.iter().map(planned_json).collect())
}

async fn send(input: &Value) -> Value {
    let (mut rows, before) = Memory::from_input(input);
    let fake = Fake::new(&input["calendar"]);
    if !input["connected"].as_bool().unwrap_or(true) {
        // No key saved: the job sends nothing and keeps no summary.
        return json!({
            "result": {"connected": false, "created": 0, "updated": 0, "removed": 0, "unchanged": 0},
            "raised": null,
            "calls": fake.calls(),
            "sent": rows.json(),
            "last_send": null,
        });
    }
    let plan: Vec<Planned> = input["plan"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| Planned {
            key: p["key"].as_str().unwrap().to_owned(),
            week_start: date(&p["week_start"]),
            session_id: p["session_id"].as_str().unwrap().to_owned(),
            part: p["part"].as_str().unwrap().to_owned(),
            day: date(&p["day"]),
            event: p["event"].clone(),
        })
        .collect();
    let only: Option<BTreeSet<String>> =
        input["only"].as_array().map(|a| a.iter().map(|k| k.as_str().unwrap().to_owned()).collect());
    let mut calendar = IntervalsIcu::new(BASE_URL, &fake);
    let report = send_workouts::send(
        &mut rows,
        &mut calendar,
        before,
        &plan,
        date(&input["today"]),
        time(&input["now"]).unwrap(),
        only.as_ref(),
    )
    .await
    .expect("the store keeps the rows");
    assert_eq!(report.rows, rows.0, "the report's rows are the stored rows");
    let c = report.counts;
    let result = match report.failure {
        Some(_) => Value::Null,
        None => json!({
            "connected": true,
            "created": c.created,
            "updated": c.updated,
            "removed": c.removed,
            "unchanged": c.unchanged,
        }),
    };
    let last_send = report.last_send.map_or(Value::Null, |l| {
        json!({
            "at": time_json(Some(l.at)),
            "workouts": l.workouts,
            "sent": l.sent,
            "error": l.error,
            "first": l.first.to_string(),
            "last": l.last.to_string(),
        })
    });
    json!({
        "result": result,
        "raised": report.failure.map(|f| f.message),
        "calls": fake.calls(),
        "sent": rows.json(),
        "last_send": last_send,
    })
}

async fn withdraw(input: &Value) -> Value {
    let (mut rows, before) = Memory::from_input(input);
    let fake = Fake::new(&input["calendar"]);
    let calendar = if input["key_saved"].as_bool().unwrap() {
        Ok(IntervalsIcu::new(BASE_URL, &fake))
    } else {
        Err("No intervals.icu key is saved.".to_owned())
    };
    let done = send_workouts::withdraw(&mut rows, calendar, before, date(&input["today"])).await.unwrap();
    json!({
        "result": serde_json::to_value(&done).unwrap(),
        "calls": fake.calls(),
        "sent": rows.json(),
    })
}

fn withdrawn_text(input: &Value) -> Value {
    let done = Withdrawn {
        removed: input["removed"].as_i64().unwrap(),
        left: input["left"].as_i64().unwrap(),
        error: opt_str(&input["error"]),
    };
    json!(send_workouts::withdrawn_text(&done))
}

async fn run(function: &str, case: &Case) -> Value {
    let input = &case.input;
    match function {
        "planned" => planned(input),
        "fingerprint" => json!(send_workouts::fingerprint(&input["event"])),
        "send" => send(input).await,
        "withdraw" => withdraw(input).await,
        "withdrawn_text" => withdrawn_text(input),
        other => panic!("no runner for `{other}`: add one to tests/send_workouts.rs"),
    }
}

#[tokio::test]
async fn every_case_matches_the_python() {
    let mut failures = Vec::new();
    let mut count = 0;
    for function in fixtures::functions(MODULE) {
        for case in fixtures::cases(MODULE, &function) {
            count += 1;
            let actual = run(&function, &case).await;
            if let Some(diff) = fixtures::difference(&actual, &case.output, 0.0) {
                failures.push(format!("{}: {diff}", case.name));
            }
        }
    }
    assert!(count > 0, "no cases found");
    assert!(failures.is_empty(), "{} of {count} cases differ:\n{}", failures.len(), failures.join("\n"));
}
