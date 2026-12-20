//! Each user's settings, in `user_settings`: the server's copy, so every phone of the user and everything the server
//! writes for them (a workout's splits) reads the same ones. Served by [`handlers`]: `GET /api/v1/settings` gives every
//! section, and each section is saved on its own (`PUT /api/v1/settings/units`), so an app that doesn't know a later
//! section never overwrites it.
//!
//! Units come first: they change how values are shown, never how they are stored (always metric). A new section adds
//! its columns to `user_settings` (each with a default, so rows saved before it keep working), a field to [`Settings`]
//! and its own `PUT`.
//!
//! Every public function takes the [`UserScope`] whose settings it reads or writes, and every query is scoped to it.

pub mod handlers;

use serde::{Deserialize, Serialize};
use sqlx::AnyPool;

use crate::scope::UserScope;
use crate::zones::DistanceUnit;

/// kg or lb.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WeightUnit {
    #[default]
    Kg,
    Lb,
}

/// °C or °F.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TemperatureUnit {
    #[default]
    C,
    F,
}

/// A pool's length in metres or yards.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PoolUnit {
    #[default]
    M,
    Yd,
}

/// The first day of the week.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WeekStart {
    #[default]
    Monday,
    Sunday,
}

/// The 24-hour or the 12-hour clock.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Clock {
    #[default]
    #[serde(rename = "24h")]
    H24,
    #[serde(rename = "12h")]
    H12,
}

/// The units values are shown in. The default is metric, weeks from Monday and the 24-hour clock.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Units {
    pub distance: DistanceUnit,
    pub weight: WeightUnit,
    pub temperature: TemperatureUnit,
    pub pool: PoolUnit,
    pub week_start: WeekStart,
    pub clock: Clock,
}

/// Every section of a user's settings.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Settings {
    pub units: Units,
}

/// Why reading or writing settings failed. No variant carries a value, so each can be logged as it is.
#[derive(Debug, thiserror::Error)]
pub enum SettingsError {
    #[error("the database refused the query or could not be reached")]
    Database(#[from] sqlx::Error),
    #[error("a stored setting could not be read")]
    Corrupt,
}

/// A value stored as its name on the wire, which is also how it is stored.
fn name<T: Serialize>(value: T) -> String {
    match serde_json::to_value(value) {
        Ok(serde_json::Value::String(s)) => s,
        _ => unreachable!("every setting's value is a string on the wire"),
    }
}

fn parse<T: for<'de> Deserialize<'de>>(stored: String) -> Result<T, SettingsError> {
    serde_json::from_value(serde_json::Value::String(stored)).map_err(|_| SettingsError::Corrupt)
}

#[derive(sqlx::FromRow)]
struct Row {
    distance_unit: String,
    weight_unit: String,
    temperature_unit: String,
    pool_unit: String,
    week_start: String,
    clock: String,
}

impl Row {
    fn into_settings(self) -> Result<Settings, SettingsError> {
        Ok(Settings {
            units: Units {
                distance: parse(self.distance_unit)?,
                weight: parse(self.weight_unit)?,
                temperature: parse(self.temperature_unit)?,
                pool: parse(self.pool_unit)?,
                week_start: parse(self.week_start)?,
                clock: parse(self.clock)?,
            },
        })
    }
}

/// `user`'s settings, the defaults until they save their own.
pub async fn settings(pool: &AnyPool, user: &UserScope) -> Result<Settings, SettingsError> {
    let row = crate::query_as!(
        Row,
        "SELECT distance_unit, weight_unit, temperature_unit, pool_unit, week_start, clock
         FROM user_settings WHERE user_id = $1",
        user.user_id()
    )
    .fetch_optional(pool)
    .await?;
    row.map_or(Ok(Settings::default()), Row::into_settings)
}

/// Saves `user`'s units, replacing them and leaving every other section as it is.
pub async fn set_units(pool: &AnyPool, user: &UserScope, units: &Units, at: i64) -> Result<(), SettingsError> {
    crate::query!(
        "INSERT INTO user_settings
            (user_id, distance_unit, weight_unit, temperature_unit, pool_unit, week_start, clock, updated_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
         ON CONFLICT (user_id) DO UPDATE SET
            distance_unit = excluded.distance_unit, weight_unit = excluded.weight_unit,
            temperature_unit = excluded.temperature_unit, pool_unit = excluded.pool_unit,
            week_start = excluded.week_start, clock = excluded.clock, updated_at = excluded.updated_at",
        user.user_id(),
        name(units.distance),
        name(units.weight),
        name(units.temperature),
        name(units.pool),
        name(units.week_start),
        name(units.clock),
        at
    )
    .execute(pool)
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_are_stored_as_their_wire_names() {
        let imperial = Units {
            distance: DistanceUnit::Miles,
            weight: WeightUnit::Lb,
            temperature: TemperatureUnit::F,
            pool: PoolUnit::Yd,
            week_start: WeekStart::Sunday,
            clock: Clock::H12,
        };
        assert_eq!(
            [
                name(imperial.distance),
                name(imperial.weight),
                name(imperial.temperature),
                name(imperial.pool),
                name(imperial.week_start),
                name(imperial.clock)
            ],
            ["mi", "lb", "f", "yd", "sunday", "12h"]
        );
        assert_eq!(name(Units::default().clock), "24h");
        assert_eq!(parse::<Clock>("12h".into()).unwrap(), Clock::H12);
        assert!(matches!(parse::<WeightUnit>("stone".into()), Err(SettingsError::Corrupt)));
    }
}
