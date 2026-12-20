//! Invented Garmin workouts with a FIT file, stored through the repositories, for the workout endpoint tests.

#![allow(dead_code)]

use pulse_api::activity_files;
use pulse_api::garmin::store::{self as garmin_store, GarminActivity};
use pulse_api::scope::UserScope;
use sqlx::AnyPool;

use super::fit_writer::{Activity, Sample, SessionSpec, sport};

/// An invented run.
#[derive(Debug, Clone, Copy)]
pub struct Run {
    pub garmin_id: i64,
    /// Unix seconds, UTC.
    pub start_s: i64,
    /// Seconds of training, one record each.
    pub seconds: usize,
    pub heart_rate: u8,
    /// Heart rate 60 and 120 s after the timer stops: the records the watch keeps after the workout. `None` records
    /// nothing after it.
    pub after: Option<(u8, u8)>,
    /// Record a position each second, on an invented loop of about 1.2 km, and the altitude.
    pub gps: bool,
    /// Garmin's performance condition, recorded from 6 minutes in: this value, then one less over the last minute.
    pub performance_condition: Option<i8>,
}

impl Run {
    pub fn new(garmin_id: i64, start_s: i64) -> Self {
        Run { garmin_id, start_s, seconds: 600, heart_rate: 160, after: None, gps: false, performance_condition: None }
    }

    /// The FIT file: a steady run at 3 m/s with running dynamics (and a route when `gps` is set), then 121 s of heart rate after the timer
    /// stops when `after` is set.
    pub fn encode(&self) -> Vec<u8> {
        let samples: Vec<Sample> = (0..self.seconds)
            .map(|i| Sample {
                heart_rate: Some(self.heart_rate),
                speed: Some(3.0),
                distance: Some(i as f64 * 3.0),
                cadence: Some(88),
                vertical_oscillation: Some(85.0),
                stance_time: Some(240.0),
                altitude: self.gps.then_some(40.0 + (i % 60) as f64 / 10.0),
                position: self.gps.then(|| {
                    let angle = i as f64 / 400.0 * std::f64::consts::TAU;
                    (10.0 + 0.0015 * angle.sin(), 20.0 + 0.003 * angle.cos())
                }),
                performance_condition: self
                    .performance_condition
                    .filter(|_| i >= 360)
                    .map(|v| if i + 60 >= self.seconds { v - 1 } else { v }),
                ..Sample::default()
            })
            .collect();
        let after = match self.after {
            None => Vec::new(),
            Some((at_60, at_120)) => (0..=120)
                .map(|i| {
                    let hr = match i {
                        0..60 => self.heart_rate,
                        60..120 => at_60,
                        _ => at_120,
                    };
                    Sample { heart_rate: Some(hr), ..Sample::default() }
                })
                .collect(),
        };
        let mut activity =
            Activity::new(self.start_s, vec![SessionSpec { sport: sport::RUNNING, samples, laps: vec![] }]);
        activity.utc_offset_s = Some(0);
        activity.after = after;
        activity.encode()
    }

    /// The Garmin activity as the sync stores it, with its FIT file stored.
    pub fn activity(&self) -> GarminActivity {
        GarminActivity {
            garmin_id: self.garmin_id,
            type_key: "running".to_owned(),
            sport: "run".to_owned(),
            name: Some("Invented run".to_owned()),
            start_at: self.start_s * 1000,
            utc_offset_min: Some(0),
            local_date: chrono::DateTime::from_timestamp(self.start_s, 0)
                .unwrap()
                .date_naive()
                .format("%Y-%m-%d")
                .to_string(),
            duration_s: self.seconds as f64,
            distance_m: Some((self.seconds as f64 - 1.0) * 3.0),
            avg_hr: Some(f64::from(self.heart_rate)),
            max_hr: Some(f64::from(self.heart_rate)),
            avg_power: None,
            max_power: None,
            calories: Some(420.0),
            fit_file: "stored".to_owned(),
        }
    }

    /// Stores the run for `user`: the Garmin activity and its FIT file.
    pub async fn save(&self, pool: &AnyPool, user: &UserScope) {
        let files = tempfile::tempdir().unwrap();
        garmin_store::save_activity(pool, user, &self.activity(), 1).await.unwrap();
        let id = format!("garmin:{}", self.garmin_id);
        activity_files::save(pool, files.path(), user, &id, &self.encode()).await.unwrap();
    }
}
