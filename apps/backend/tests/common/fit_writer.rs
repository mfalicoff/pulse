//! A minimal FIT encoder for tests: `fitparser` only reads, and the tests use synthetic files only, never a recording
//! of a real activity. It writes a definition before every data message (valid FIT, if not compact), little-endian,
//! with the header and file CRCs.
//!
//! [`Activity`] builds an invented activity from a few parameters, with the messages a Garmin watch writes: `file_id`,
//! timer events, records, laps, sessions and `activity`.

#![allow(dead_code)]

/// Seconds between the Unix epoch and the FIT epoch (1989-12-31T00:00:00Z).
pub const FIT_EPOCH_S: i64 = 631_065_600;

/// A field value with its FIT base type.
#[derive(Debug, Clone)]
pub enum F {
    Enum(u8),
    S8(i8),
    U8(u8),
    U16(u16),
    S32(i32),
    U32(u32),
    /// An invalid value of the type, as a watch writes for a sensor that dropped out.
    InvalidU8,
    InvalidU16,
}

impl F {
    fn base_type(&self) -> u8 {
        match self {
            F::Enum(_) => 0x00,
            F::S8(_) => 0x01,
            F::U8(_) | F::InvalidU8 => 0x02,
            F::U16(_) | F::InvalidU16 => 0x84,
            F::S32(_) => 0x85,
            F::U32(_) => 0x86,
        }
    }

    fn bytes(&self) -> Vec<u8> {
        match self {
            F::Enum(v) | F::U8(v) => vec![*v],
            F::S8(v) => v.to_le_bytes().to_vec(),
            F::U16(v) => v.to_le_bytes().to_vec(),
            F::S32(v) => v.to_le_bytes().to_vec(),
            F::U32(v) => v.to_le_bytes().to_vec(),
            F::InvalidU8 => vec![0xFF],
            F::InvalidU16 => vec![0xFF, 0xFF],
        }
    }
}

/// Global message numbers.
pub mod mesg {
    pub const FILE_ID: u16 = 0;
    pub const SESSION: u16 = 18;
    pub const LAP: u16 = 19;
    pub const RECORD: u16 = 20;
    pub const EVENT: u16 = 21;
    pub const ACTIVITY: u16 = 34;
}

/// FIT `sport` values.
pub mod sport {
    pub const RUNNING: u8 = 1;
    pub const CYCLING: u8 = 2;
    pub const TRANSITION: u8 = 3;
}

#[derive(Default)]
pub struct FitWriter {
    data: Vec<u8>,
}

impl FitWriter {
    pub fn new() -> Self {
        Self::default()
    }

    /// Appends one message: its definition on local type 0, then its data.
    pub fn message(&mut self, global: u16, fields: &[(u8, F)]) -> &mut Self {
        self.data.push(0x40);
        self.data.push(0); // reserved
        self.data.push(0); // little-endian
        self.data.extend_from_slice(&global.to_le_bytes());
        self.data.push(u8::try_from(fields.len()).unwrap());
        for (number, value) in fields {
            self.data.extend_from_slice(&[*number, u8::try_from(value.bytes().len()).unwrap(), value.base_type()]);
        }
        self.data.push(0x00);
        for (_, value) in fields {
            self.data.extend_from_slice(&value.bytes());
        }
        self
    }

    /// The complete file: the 14-byte header, the messages and the file CRC.
    pub fn finish(&self) -> Vec<u8> {
        let mut out = vec![14, 0x20];
        out.extend_from_slice(&2132u16.to_le_bytes());
        out.extend_from_slice(&u32::try_from(self.data.len()).unwrap().to_le_bytes());
        out.extend_from_slice(b".FIT");
        let header_crc = crc(&out);
        out.extend_from_slice(&header_crc.to_le_bytes());
        out.extend_from_slice(&self.data);
        let file_crc = crc(&out);
        out.extend_from_slice(&file_crc.to_le_bytes());
        out
    }
}

/// The FIT CRC-16.
pub fn crc(bytes: &[u8]) -> u16 {
    const TABLE: [u16; 16] = [
        0x0000, 0xCC01, 0xD801, 0x1400, 0xF001, 0x3C00, 0x2800, 0xE401, 0xA001, 0x6C00, 0x7800, 0xB401, 0x5000, 0x9C01,
        0x8801, 0x4400,
    ];
    let mut crc = 0u16;
    for &byte in bytes {
        let tmp = TABLE[usize::from(crc & 0xF)];
        crc = (crc >> 4) & 0x0FFF;
        crc = crc ^ tmp ^ TABLE[usize::from(byte & 0xF)];
        let tmp = TABLE[usize::from(crc & 0xF)];
        crc = (crc >> 4) & 0x0FFF;
        crc = crc ^ tmp ^ TABLE[usize::from((byte >> 4) & 0xF)];
    }
    crc
}

/// A Unix time in seconds as a FIT `date_time`.
pub fn fit_time(unix_s: i64) -> F {
    F::U32(u32::try_from(unix_s - FIT_EPOCH_S).unwrap())
}

/// Degrees as FIT semicircles.
pub fn semicircles(degrees: f64) -> F {
    F::S32((degrees * 2_147_483_648.0 / 180.0).round() as i32)
}

/// One sample of an invented activity. `None` leaves the field out of the record.
#[derive(Debug, Clone, Default)]
pub struct Sample {
    pub heart_rate: Option<u8>,
    pub power: Option<u16>,
    /// m/s
    pub speed: Option<f64>,
    /// m
    pub distance: Option<f64>,
    /// Per leg on foot, as a watch writes it.
    pub cadence: Option<u8>,
    pub fractional_cadence: Option<f64>,
    /// m
    pub altitude: Option<f64>,
    pub position: Option<(f64, f64)>,
    pub temperature: Option<i8>,
    /// mm
    pub vertical_oscillation: Option<f64>,
    /// ms
    pub stance_time: Option<f64>,
    /// percent, left foot
    pub stance_time_balance: Option<f64>,
    /// mm
    pub step_length: Option<f64>,
    /// percent
    pub vertical_ratio: Option<f64>,
    /// Garmin's performance condition, written as the record's undocumented field 90 as a watch does.
    pub performance_condition: Option<i8>,
    /// Write an invalid heart rate (a sensor dropout) instead of leaving it out.
    pub heart_rate_dropout: bool,
}

/// One session of an invented activity: a sport and one sample per second.
#[derive(Debug, Clone)]
pub struct SessionSpec {
    pub sport: u8,
    pub samples: Vec<Sample>,
    /// Lap lengths in samples; the last lap takes what remains.
    pub laps: Vec<usize>,
}

/// An invented activity starting at `start_unix_s`, its sessions back to back.
#[derive(Debug, Clone)]
pub struct Activity {
    pub start_unix_s: i64,
    /// The watch's UTC offset, written as the `activity` message's local time. `None` leaves the local time out.
    pub utc_offset_s: Option<i64>,
    pub sessions: Vec<SessionSpec>,
    /// Timer pauses as (start, end) seconds from the start, recorded as timer events.
    pub pauses: Vec<(i64, i64)>,
    /// The `file_id` type: 4 for an activity.
    pub file_type: u8,
    /// Records the watch keeps after the timer stops (recovery heart rate), one per second from the end.
    pub after: Vec<Sample>,
}

impl Activity {
    pub fn new(start_unix_s: i64, sessions: Vec<SessionSpec>) -> Self {
        Activity { start_unix_s, utc_offset_s: None, sessions, pauses: Vec::new(), file_type: 4, after: Vec::new() }
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut w = FitWriter::new();
        let start = self.start_unix_s;
        w.message(mesg::FILE_ID, &[(0, F::Enum(self.file_type)), (1, F::U16(1)), (2, F::U16(1)), (4, fit_time(start))]);
        w.message(mesg::EVENT, &[(253, fit_time(start)), (0, F::Enum(0)), (1, F::Enum(0))]);

        let mut at = start;
        let mut lap_index = 0u16;
        let mut session_index = 0u16;
        for spec in &self.sessions {
            let session_start = at;
            let first_lap = lap_index;
            let mut lap_start_sample = 0;
            let mut lap_lengths = spec.laps.clone();
            let used: usize = lap_lengths.iter().sum();
            if used < spec.samples.len() {
                lap_lengths.push(spec.samples.len() - used);
            }
            for (i, sample) in spec.samples.iter().enumerate() {
                let t = session_start + i64::try_from(i).unwrap();
                for (pause_start, pause_end) in &self.pauses {
                    if t == start + pause_start {
                        w.message(mesg::EVENT, &[(253, fit_time(t)), (0, F::Enum(0)), (1, F::Enum(4))]);
                    }
                    if t == start + pause_end {
                        w.message(mesg::EVENT, &[(253, fit_time(t)), (0, F::Enum(0)), (1, F::Enum(0))]);
                    }
                }
                w.message(mesg::RECORD, &record_fields(t, sample));
            }
            at = session_start + i64::try_from(spec.samples.len()).unwrap();

            for length in &lap_lengths {
                let lap_start = session_start + i64::try_from(lap_start_sample).unwrap();
                let samples = &spec.samples[lap_start_sample..lap_start_sample + length];
                let mut fields = summary_fields(lap_start, samples);
                fields.extend(averages(samples, [15, 16, 19, 17, 77]));
                fields.push((254, F::U16(lap_index)));
                fields.push((253, fit_time(lap_start + i64::try_from(*length).unwrap())));
                fields.push((25, F::Enum(spec.sport)));
                fields.push((24, F::Enum(0))); // lap_trigger: manual
                fields.push((23, F::Enum(0))); // intensity: active
                w.message(mesg::LAP, &fields);
                lap_start_sample += length;
                lap_index += 1;
            }

            let mut fields = summary_fields(session_start, &spec.samples);
            fields.extend(averages(&spec.samples, [16, 17, 20, 18, 89]));
            fields.push((254, F::U16(session_index)));
            fields.push((253, fit_time(at)));
            fields.push((5, F::Enum(spec.sport)));
            fields.push((6, F::Enum(0)));
            fields.push((25, F::U16(first_lap)));
            fields.push((26, F::U16(u16::try_from(lap_lengths.len()).unwrap())));
            fields.push((24, F::U8(31))); // total_training_effect 3.1
            fields.push((137, F::U8(12))); // total_anaerobic_training_effect 1.2
            w.message(mesg::SESSION, &fields);
            session_index += 1;
        }

        w.message(mesg::EVENT, &[(253, fit_time(at)), (0, F::Enum(0)), (1, F::Enum(4))]);
        for (i, sample) in self.after.iter().enumerate() {
            w.message(mesg::RECORD, &record_fields(at + i64::try_from(i).unwrap(), sample));
        }
        let mut fields = vec![(253, fit_time(at)), (1, F::U16(session_index))];
        if let Some(offset) = self.utc_offset_s {
            fields.push((5, F::U32(u32::try_from(at - FIT_EPOCH_S + offset).unwrap())));
        }
        w.message(mesg::ACTIVITY, &fields);
        w.finish()
    }
}

fn record_fields(t: i64, s: &Sample) -> Vec<(u8, F)> {
    let mut f = vec![(253, fit_time(t))];
    if s.heart_rate_dropout {
        f.push((3, F::InvalidU8));
    } else if let Some(v) = s.heart_rate {
        f.push((3, F::U8(v)));
    }
    if let Some(v) = s.power {
        f.push((7, F::U16(v)));
    }
    if let Some(v) = s.speed {
        f.push((73, F::U32((v * 1000.0).round() as u32)));
    }
    if let Some(v) = s.distance {
        f.push((5, F::U32((v * 100.0).round() as u32)));
    }
    if let Some(v) = s.cadence {
        f.push((4, F::U8(v)));
    }
    if let Some(v) = s.fractional_cadence {
        f.push((53, F::U8((v * 128.0).round() as u8)));
    }
    if let Some(v) = s.altitude {
        f.push((78, F::U32(((v + 500.0) * 5.0).round() as u32)));
    }
    if let Some((lat, lon)) = s.position {
        f.push((0, semicircles(lat)));
        f.push((1, semicircles(lon)));
    }
    if let Some(v) = s.temperature {
        f.push((13, F::S8(v)));
    }
    if let Some(v) = s.vertical_oscillation {
        f.push((39, F::U16((v * 10.0).round() as u16)));
    }
    if let Some(v) = s.stance_time {
        f.push((41, F::U16((v * 10.0).round() as u16)));
    }
    if let Some(v) = s.stance_time_balance {
        f.push((84, F::U16((v * 100.0).round() as u16)));
    }
    if let Some(v) = s.step_length {
        f.push((85, F::U16((v * 10.0).round() as u16)));
    }
    if let Some(v) = s.vertical_ratio {
        f.push((83, F::U16((v * 100.0).round() as u16)));
    }
    if let Some(v) = s.performance_condition {
        f.push((90, F::S8(v)));
    }
    f
}

/// The fields a lap and a session share, from their samples. Field numbers are the same in both messages up to
/// `total_calories`; the rest differ, so only shared ones are written here.
fn summary_fields(start: i64, samples: &[Sample]) -> Vec<(u8, F)> {
    let seconds = u32::try_from(samples.len()).unwrap();
    let mut f = vec![(2, fit_time(start)), (7, F::U32(seconds * 1000)), (8, F::U32(seconds * 1000))];
    let first = samples.iter().find_map(|s| s.distance).unwrap_or(0.0);
    if let Some(last) = samples.iter().rev().find_map(|s| s.distance) {
        f.push((9, F::U32(((last - first) * 100.0).round() as u32)));
    }
    f.push((11, F::U16(u16::try_from(samples.len()).unwrap() / 6)));
    f
}

/// Average heart rate, max heart rate, average power, average cadence and average vertical oscillation, at the field
/// numbers given (they differ between laps and sessions), for those the samples carry.
fn averages(samples: &[Sample], numbers: [u8; 5]) -> Vec<(u8, F)> {
    fn mean(values: impl Iterator<Item = f64>) -> Option<f64> {
        let values: Vec<f64> = values.collect();
        (!values.is_empty()).then(|| values.iter().sum::<f64>() / values.len() as f64)
    }
    let [avg_hr, max_hr, avg_power, avg_cadence, avg_vo] = numbers;
    let mut f = Vec::new();
    if let Some(v) = mean(samples.iter().filter_map(|s| s.heart_rate.map(f64::from))) {
        f.push((avg_hr, F::U8(v.round() as u8)));
        f.push((max_hr, F::U8(samples.iter().filter_map(|s| s.heart_rate).max().unwrap())));
    }
    if let Some(v) = mean(samples.iter().filter_map(|s| s.power.map(f64::from))) {
        f.push((avg_power, F::U16(v.round() as u16)));
    }
    if let Some(v) = mean(samples.iter().filter_map(|s| s.cadence.map(f64::from))) {
        f.push((avg_cadence, F::U8(v.round() as u8)));
    }
    if let Some(v) = mean(samples.iter().filter_map(|s| s.vertical_oscillation)) {
        f.push((avg_vo, F::U16((v * 10.0).round() as u16)));
    }
    f
}
