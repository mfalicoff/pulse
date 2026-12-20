//! Watch workouts as FIT workout files, ported from tri-planner's `fit_workout.py`: for users without intervals.icu,
//! a planned session's workout downloads as a file they copy to a Garmin watch over USB (into `/GARMIN/NewFiles`).
//!
//! A FIT workout file holds a `file_id` message (type: workout), one `workout` message (name, sport, number of steps)
//! and a `workout_step` message per step, as the FIT SDK's profile defines them. A repeat is a step of its own after
//! the steps it repeats ("repeat until steps complete", back to the first of them). Targets are custom ranges: power in
//! watts + 1000, heart rate in bpm + 100, speed in mm/s. Swim steps keep their pace in the step's notes, since watches
//! don't hold swimmers to a pace; they are in metres when there is a CSS.
//!
//! Pure: the same workout and time give the same bytes. Parity: `contracts/fixtures/fit_workout`
//! (`tests/fit_workout.rs`).

use chrono::{DateTime, NaiveDate, Utc};

use crate::watch_workouts::{Item, Kind, Settings, StepKind, WatchStep, WatchWorkout, target_words};
use crate::workout_library::{Sport, round_even};

const PROTOCOL_VERSION: u8 = 0x20; // 2.0
const PROFILE_VERSION: u16 = 2132; // 21.32

// Global message numbers and enum values, from the FIT SDK's profile.
const FILE_ID: u16 = 0;
const WORKOUT: u16 = 26;
const WORKOUT_STEP: u16 = 27;
const FILE_TYPE_WORKOUT: u32 = 5;
const MANUFACTURER_DEVELOPMENT: u32 = 255;
const SUB_SPORT_GENERIC: u32 = 0;
const SUB_SPORT_LAP_SWIMMING: u32 = 17;
const DURATION_TIME: u32 = 0;
const DURATION_DISTANCE: u32 = 1;
const DURATION_REPEAT: u32 = 6;
const TARGET_SPEED: u32 = 0;
const TARGET_HEART_RATE: u32 = 1;
const TARGET_OPEN: u32 = 2;
const TARGET_POWER: u32 = 4;
const MAX_STRING: usize = 254;

/// The seconds between the Unix epoch and the FIT epoch, 1989-12-31T00:00:00Z.
const FIT_EPOCH_UNIX_S: i64 = 631_065_600;

const CRC_TABLE: [u16; 16] = [
    0x0000, 0xCC01, 0xD801, 0x1400, 0xF001, 0x3C00, 0x2800, 0xE401, 0xA001, 0x6C00, 0x7800, 0xB401, 0x5000, 0x9C01,
    0x8801, 0x4400,
];

/// The FIT CRC-16 of `data`, continuing from `value`.
pub fn crc(data: &[u8], mut value: u16) -> u16 {
    for &byte in data {
        for nibble in [byte & 0xF, byte >> 4] {
            let tmp = CRC_TABLE[usize::from(value & 0xF)];
            value = (value >> 4) & 0x0FFF;
            value = value ^ tmp ^ CRC_TABLE[usize::from(nibble)];
        }
    }
    value
}

/// A field's base type and value.
enum Value {
    Enum(u32),
    Uint16(u32),
    Uint32(u32),
    String(String),
}

/// A field: its number and value.
type Field = (u8, Value);

fn string(value: &str) -> Vec<u8> {
    // Cut at a character boundary, so no character is split.
    let mut end = value.len().min(MAX_STRING);
    while !value.is_char_boundary(end) {
        end -= 1;
    }
    let mut raw = value.as_bytes()[..end].to_vec();
    raw.push(0);
    raw
}

/// A definition (local message type 0, little-endian) and its data message.
fn message(global_number: u16, fields: &[Field]) -> Vec<u8> {
    let mut definition = vec![0x40, 0, 0];
    definition.extend_from_slice(&global_number.to_le_bytes());
    definition.push(u8::try_from(fields.len()).unwrap_or(u8::MAX));
    let mut data = vec![0u8];
    for (number, value) in fields {
        match value {
            Value::String(s) => {
                let raw = string(s);
                definition.extend_from_slice(&[*number, u8::try_from(raw.len()).unwrap_or(u8::MAX), 0x07]);
                data.extend_from_slice(&raw);
            }
            // The value is cut to the field's size, as the types allow.
            Value::Enum(v) => {
                definition.extend_from_slice(&[*number, 1, 0x00]);
                data.push(*v as u8);
            }
            Value::Uint16(v) => {
                definition.extend_from_slice(&[*number, 2, 0x84]);
                data.extend_from_slice(&(*v as u16).to_le_bytes());
            }
            Value::Uint32(v) => {
                definition.extend_from_slice(&[*number, 4, 0x86]);
                data.extend_from_slice(&v.to_le_bytes());
            }
        }
    }
    definition.extend_from_slice(&data);
    definition
}

fn u32_of(v: i64) -> u32 {
    u32::try_from(v.max(0)).unwrap_or(u32::MAX)
}

fn sport_code(sport: Sport) -> u32 {
    match sport {
        Sport::Run => 1,
        Sport::Bike => 2,
        Sport::Swim => 5,
        // Only swims, rides and runs become watch workouts; anything else is generic.
        Sport::Brick | Sport::Strength => 0,
    }
}

fn intensity(kind: StepKind) -> u32 {
    match kind {
        StepKind::Active => 0,
        StepKind::Rest => 1,
        StepKind::WarmUp => 2,
        StepKind::CoolDown => 3,
    }
}

fn target(sport: Sport, s: &WatchStep) -> Vec<Field> {
    let g = &s.goal;
    match g.kind {
        Kind::Power => vec![
            (3, Value::Enum(TARGET_POWER)),
            (4, Value::Uint32(0)),
            (5, Value::Uint32(u32_of(g.easier + 1000))),
            (6, Value::Uint32(u32_of(g.harder + 1000))),
        ],
        Kind::HeartRate => vec![
            (3, Value::Enum(TARGET_HEART_RATE)),
            (4, Value::Uint32(0)),
            (5, Value::Uint32(u32_of(g.easier + 100))),
            (6, Value::Uint32(u32_of(g.harder + 100))),
        ],
        Kind::Pace if sport == Sport::Run && g.easier > 0 && g.harder > 0 => {
            // Speed in mm/s from seconds per km: the slower pace is the lower speed.
            let low = round_even(1_000_000.0 / g.easier as f64);
            let high = round_even(1_000_000.0 / g.harder as f64);
            vec![
                (3, Value::Enum(TARGET_SPEED)),
                (4, Value::Uint32(0)),
                (5, Value::Uint32(u32_of(low))),
                (6, Value::Uint32(u32_of(high))),
            ]
        }
        _ => vec![(3, Value::Enum(TARGET_OPEN)), (4, Value::Uint32(0))],
    }
}

fn notes(sport: Sport, s: &WatchStep, settings: &Settings) -> String {
    let mut parts: Vec<String> = Vec::new();
    if sport == Sport::Swim && s.goal.kind == Kind::Pace {
        let words = target_words(sport, &s.goal, settings);
        parts.push(words.strip_suffix(" Pace").map(str::to_owned).unwrap_or(words));
    } else if s.goal.kind == Kind::Open && !s.goal.rpe.is_empty() {
        parts.push(s.goal.rpe.clone());
    }
    if !s.note.is_empty() {
        parts.push(s.note.clone());
    }
    parts.join(". ")
}

/// The label with its first character in upper case.
fn capitalised(label: &str) -> String {
    let mut chars = label.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

fn step(index: usize, sport: Sport, s: &WatchStep, settings: &Settings) -> Vec<u8> {
    let duration = match s.metres {
        Some(m) if m != 0 => [(1, Value::Enum(DURATION_DISTANCE)), (2, Value::Uint32(u32_of(m * 100)))],
        _ => [(1, Value::Enum(DURATION_TIME)), (2, Value::Uint32(u32_of(s.seconds * 1000)))],
    };
    let mut fields: Vec<Field> =
        vec![(254, Value::Uint16(u32::try_from(index).unwrap_or(0))), (0, Value::String(capitalised(&s.label)))];
    fields.extend(duration);
    fields.extend(target(sport, s));
    fields.push((7, Value::Enum(intensity(s.kind))));
    let notes = notes(sport, s, settings);
    if !notes.is_empty() {
        fields.push((8, Value::String(notes)));
    }
    message(WORKOUT_STEP, &fields)
}

fn repeat(index: usize, back_to: usize, count: i64) -> Vec<u8> {
    message(
        WORKOUT_STEP,
        &[
            (254, Value::Uint16(u32::try_from(index).unwrap_or(0))),
            (1, Value::Enum(DURATION_REPEAT)),
            (2, Value::Uint32(u32::try_from(back_to).unwrap_or(0))),
            (4, Value::Uint32(u32_of(count))),
        ],
    )
}

/// The FIT workout file for one watch workout, created at `created`.
pub fn fit_file(w: &WatchWorkout, settings: &Settings, created: DateTime<Utc>) -> Vec<u8> {
    let mut steps: Vec<Vec<u8>> = Vec::new();
    for item in &w.steps {
        match item {
            Item::Repeat(r) => {
                let first = steps.len();
                for x in &r.steps {
                    steps.push(step(steps.len(), w.sport, x, settings));
                }
                steps.push(repeat(steps.len(), first, r.count));
            }
            Item::Step(s) => steps.push(step(steps.len(), w.sport, s, settings)),
        }
    }
    let swim = w.sport == Sport::Swim;
    let time_created = created.timestamp() - FIT_EPOCH_UNIX_S;
    let mut body = message(
        FILE_ID,
        &[
            (0, Value::Enum(FILE_TYPE_WORKOUT)),
            (1, Value::Uint16(MANUFACTURER_DEVELOPMENT)),
            (2, Value::Uint16(0)),
            (4, Value::Uint32(u32_of(time_created))),
        ],
    );
    body.extend(message(
        WORKOUT,
        &[
            (8, Value::String(w.name.clone())),
            (4, Value::Enum(sport_code(w.sport))),
            (11, Value::Enum(if swim { SUB_SPORT_LAP_SWIMMING } else { SUB_SPORT_GENERIC })),
            (6, Value::Uint16(u32::try_from(steps.len()).unwrap_or(0))),
        ],
    ));
    for s in steps {
        body.extend(s);
    }
    let mut out = vec![14, PROTOCOL_VERSION];
    out.extend_from_slice(&PROFILE_VERSION.to_le_bytes());
    out.extend_from_slice(&u32::try_from(body.len()).unwrap_or(u32::MAX).to_le_bytes());
    out.extend_from_slice(b".FIT");
    let header_crc = crc(&out, 0);
    out.extend_from_slice(&header_crc.to_le_bytes());
    out.extend(body);
    let file_crc = crc(&out, 0);
    out.extend_from_slice(&file_crc.to_le_bytes());
    out
}

/// A name in lower case, letters and digits only between single dashes, cut at 48 characters.
fn slug(name: &str) -> String {
    let lower = name.to_lowercase();
    let dashed: String = lower.chars().map(|c| if c.is_alphanumeric() { c } else { '-' }).collect();
    let joined = dashed.split('-').filter(|p| !p.is_empty()).collect::<Vec<_>>().join("-");
    joined.chars().take(48).collect()
}

/// The file's name, `2027-02-17-sweet-spot-intervals.fit`: safe on a FAT watch drive.
pub fn file_name(w: &WatchWorkout, day: NaiveDate) -> String {
    format!("{}-{}.fit", day.format("%Y-%m-%d"), slug(&w.name))
}

/// The name of a zip of a session's several files (a brick's ride and run), `2027-02-17-brick-long-ride-then-run.zip`.
pub fn archive_name(session_name: &str, day: NaiveDate) -> String {
    format!("{}-{}.zip", day.format("%Y-%m-%d"), slug(session_name))
}

/// `Content-Disposition` for a download named `name`: the name in ASCII (anything else as `_`), and in UTF-8 as RFC
/// 6266 allows when it has more than ASCII.
pub fn content_disposition(name: &str) -> String {
    let ascii: String =
        name.chars().map(|c| if c.is_ascii_graphic() && c != '"' && c != '\\' { c } else { '_' }).collect();
    if ascii == name {
        return format!("attachment; filename=\"{name}\"");
    }
    let encoded: String = name
        .bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
                (b as char).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect();
    format!("attachment; filename=\"{ascii}\"; filename*=UTF-8''{encoded}")
}
