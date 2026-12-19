package com.mfalicoff.pulse.health

import androidx.health.connect.client.records.BodyFatRecord
import androidx.health.connect.client.records.ExerciseSessionRecord
import androidx.health.connect.client.records.MealType
import androidx.health.connect.client.records.MenstruationFlowRecord
import androidx.health.connect.client.records.MenstruationPeriodRecord
import androidx.health.connect.client.records.NutritionRecord
import androidx.health.connect.client.records.Record
import androidx.health.connect.client.records.SleepSessionRecord
import androidx.health.connect.client.records.StepsRecord
import androidx.health.connect.client.records.WeightRecord
import java.time.Instant
import java.time.ZoneId
import java.time.ZoneOffset
import java.time.format.DateTimeFormatter
import kotlin.reflect.KClass

/** The Health Connect record type behind each `HealthSampleKind` of the API contract. */
internal val RECORD_TYPES: Map<String, KClass<out Record>> = linkedMapOf(
    "nutrition" to NutritionRecord::class,
    "weight" to WeightRecord::class,
    "body_fat" to BodyFatRecord::class,
    "workout" to ExerciseSessionRecord::class,
    "menstruation_period" to MenstruationPeriodRecord::class,
    "menstruation_flow" to MenstruationFlowRecord::class,
    "steps" to StepsRecord::class,
    "sleep" to SleepSessionRecord::class,
)

/** The contract allows at most this many sleep stages per session. */
private const val MAX_SLEEP_STAGES = 500

/**
 * A Health Connect record as the contract's `HealthSample` JSON (see `contracts/openapi.yaml`), or null for a record
 * of another type. Values keep Health Connect's precision; the app checks the contract's ranges before uploading.
 */
internal fun Record.toSample(): Map<String, Any?>? {
    val base = mutableMapOf<String, Any?>(
        "record_id" to metadata.id,
        "origin" to metadata.dataOrigin.packageName.takeIf { it.isNotEmpty() },
    )
    when (this) {
        is NutritionRecord -> {
            // A food entry is an instant: its end is left out.
            base.instant("nutrition", startTime, startZoneOffset)
            base["nutrition"] = mapOf(
                "meal_type" to MEAL_TYPES[mealType],
                "energy_kcal" to energy?.inKilocalories,
                "protein_g" to protein?.inGrams,
                "carbohydrate_g" to totalCarbohydrate?.inGrams,
                "fat_g" to totalFat?.inGrams,
                "fibre_g" to dietaryFiber?.inGrams,
            ).filterValues { it != null }
        }
        is WeightRecord -> {
            base.instant("weight", time, zoneOffset)
            base["weight"] = mapOf("kg" to weight.inKilograms)
        }
        is BodyFatRecord -> {
            base.instant("body_fat", time, zoneOffset)
            base["body_fat"] = mapOf("percent" to percentage.value)
        }
        is ExerciseSessionRecord -> {
            base.interval("workout", startTime, endTime, startZoneOffset)
            base["workout"] = mapOf(
                "activity_type" to (EXERCISE_TYPES[exerciseType] ?: "other_workout"),
                "title" to title?.take(200),
            ).filterValues { it != null }
        }
        is MenstruationPeriodRecord -> {
            base.interval("menstruation_period", startTime, endTime, startZoneOffset)
        }
        is MenstruationFlowRecord -> {
            base.instant("menstruation_flow", time, zoneOffset)
            base["menstruation_flow"] = mapOf("flow" to (FLOWS[flow] ?: "unknown"))
        }
        is StepsRecord -> {
            base.interval("steps", startTime, endTime, startZoneOffset)
            base["steps"] = mapOf("count" to count)
        }
        is SleepSessionRecord -> {
            base.interval("sleep", startTime, endTime, startZoneOffset)
            base["sleep"] = mapOf(
                "stages" to stages.sortedBy { it.startTime }.take(MAX_SLEEP_STAGES).map {
                    mapOf(
                        "stage" to (SLEEP_STAGES[it.stage] ?: "unknown"),
                        "start" to iso(it.startTime),
                        "end" to iso(it.endTime),
                    )
                },
            )
        }
        else -> return null
    }
    return base.filterValues { it != null }
}

private fun MutableMap<String, Any?>.instant(kind: String, time: Instant, offset: ZoneOffset?) {
    this["kind"] = kind
    this["start"] = iso(time)
    this["utc_offset_min"] = offsetMinutes(time, offset)
}

private fun MutableMap<String, Any?>.interval(
    kind: String,
    start: Instant,
    end: Instant,
    offset: ZoneOffset?,
) {
    instant(kind, start, offset)
    this["end"] = iso(end)
}

/** The record's offset, or the phone's at that instant when the record has none. */
private fun offsetMinutes(time: Instant, offset: ZoneOffset?): Int =
    (offset ?: ZoneId.systemDefault().rules.getOffset(time)).totalSeconds / 60

private fun iso(time: Instant): String = DateTimeFormatter.ISO_INSTANT.format(time)

private val MEAL_TYPES = mapOf(
    MealType.MEAL_TYPE_UNKNOWN to "unknown",
    MealType.MEAL_TYPE_BREAKFAST to "breakfast",
    MealType.MEAL_TYPE_LUNCH to "lunch",
    MealType.MEAL_TYPE_DINNER to "dinner",
    MealType.MEAL_TYPE_SNACK to "snack",
)

private val FLOWS = mapOf(
    MenstruationFlowRecord.FLOW_UNKNOWN to "unknown",
    MenstruationFlowRecord.FLOW_LIGHT to "light",
    MenstruationFlowRecord.FLOW_MEDIUM to "medium",
    MenstruationFlowRecord.FLOW_HEAVY to "heavy",
)

/** Health Connect's stages in the contract's words. "Awake in bed" is awake: the contract's `in_bed` is HealthKit's. */
private val SLEEP_STAGES = mapOf(
    SleepSessionRecord.STAGE_TYPE_UNKNOWN to "unknown",
    SleepSessionRecord.STAGE_TYPE_AWAKE to "awake",
    SleepSessionRecord.STAGE_TYPE_SLEEPING to "asleep",
    SleepSessionRecord.STAGE_TYPE_OUT_OF_BED to "out_of_bed",
    SleepSessionRecord.STAGE_TYPE_LIGHT to "light",
    SleepSessionRecord.STAGE_TYPE_DEEP to "deep",
    SleepSessionRecord.STAGE_TYPE_REM to "rem",
    SleepSessionRecord.STAGE_TYPE_AWAKE_IN_BED to "awake",
)

/** Health Connect's exercise types in lower snake_case, as the contract's `activity_type`. */
private val EXERCISE_TYPES = mapOf(
    ExerciseSessionRecord.EXERCISE_TYPE_OTHER_WORKOUT to "other_workout",
    ExerciseSessionRecord.EXERCISE_TYPE_BADMINTON to "badminton",
    ExerciseSessionRecord.EXERCISE_TYPE_BASEBALL to "baseball",
    ExerciseSessionRecord.EXERCISE_TYPE_BASKETBALL to "basketball",
    ExerciseSessionRecord.EXERCISE_TYPE_BIKING to "biking",
    ExerciseSessionRecord.EXERCISE_TYPE_BIKING_STATIONARY to "biking_stationary",
    ExerciseSessionRecord.EXERCISE_TYPE_BOOT_CAMP to "boot_camp",
    ExerciseSessionRecord.EXERCISE_TYPE_BOXING to "boxing",
    ExerciseSessionRecord.EXERCISE_TYPE_CALISTHENICS to "calisthenics",
    ExerciseSessionRecord.EXERCISE_TYPE_CRICKET to "cricket",
    ExerciseSessionRecord.EXERCISE_TYPE_DANCING to "dancing",
    ExerciseSessionRecord.EXERCISE_TYPE_ELLIPTICAL to "elliptical",
    ExerciseSessionRecord.EXERCISE_TYPE_EXERCISE_CLASS to "exercise_class",
    ExerciseSessionRecord.EXERCISE_TYPE_FENCING to "fencing",
    ExerciseSessionRecord.EXERCISE_TYPE_FOOTBALL_AMERICAN to "football_american",
    ExerciseSessionRecord.EXERCISE_TYPE_FOOTBALL_AUSTRALIAN to "football_australian",
    ExerciseSessionRecord.EXERCISE_TYPE_FRISBEE_DISC to "frisbee_disc",
    ExerciseSessionRecord.EXERCISE_TYPE_GOLF to "golf",
    ExerciseSessionRecord.EXERCISE_TYPE_GUIDED_BREATHING to "guided_breathing",
    ExerciseSessionRecord.EXERCISE_TYPE_GYMNASTICS to "gymnastics",
    ExerciseSessionRecord.EXERCISE_TYPE_HANDBALL to "handball",
    ExerciseSessionRecord.EXERCISE_TYPE_HIGH_INTENSITY_INTERVAL_TRAINING to "high_intensity_interval_training",
    ExerciseSessionRecord.EXERCISE_TYPE_HIKING to "hiking",
    ExerciseSessionRecord.EXERCISE_TYPE_ICE_HOCKEY to "ice_hockey",
    ExerciseSessionRecord.EXERCISE_TYPE_ICE_SKATING to "ice_skating",
    ExerciseSessionRecord.EXERCISE_TYPE_MARTIAL_ARTS to "martial_arts",
    ExerciseSessionRecord.EXERCISE_TYPE_PADDLING to "paddling",
    ExerciseSessionRecord.EXERCISE_TYPE_PARAGLIDING to "paragliding",
    ExerciseSessionRecord.EXERCISE_TYPE_PILATES to "pilates",
    ExerciseSessionRecord.EXERCISE_TYPE_RACQUETBALL to "racquetball",
    ExerciseSessionRecord.EXERCISE_TYPE_ROCK_CLIMBING to "rock_climbing",
    ExerciseSessionRecord.EXERCISE_TYPE_ROLLER_HOCKEY to "roller_hockey",
    ExerciseSessionRecord.EXERCISE_TYPE_ROWING to "rowing",
    ExerciseSessionRecord.EXERCISE_TYPE_ROWING_MACHINE to "rowing_machine",
    ExerciseSessionRecord.EXERCISE_TYPE_RUGBY to "rugby",
    ExerciseSessionRecord.EXERCISE_TYPE_RUNNING to "running",
    ExerciseSessionRecord.EXERCISE_TYPE_RUNNING_TREADMILL to "running_treadmill",
    ExerciseSessionRecord.EXERCISE_TYPE_SAILING to "sailing",
    ExerciseSessionRecord.EXERCISE_TYPE_SCUBA_DIVING to "scuba_diving",
    ExerciseSessionRecord.EXERCISE_TYPE_SKATING to "skating",
    ExerciseSessionRecord.EXERCISE_TYPE_SKIING to "skiing",
    ExerciseSessionRecord.EXERCISE_TYPE_SNOWBOARDING to "snowboarding",
    ExerciseSessionRecord.EXERCISE_TYPE_SNOWSHOEING to "snowshoeing",
    ExerciseSessionRecord.EXERCISE_TYPE_SOCCER to "soccer",
    ExerciseSessionRecord.EXERCISE_TYPE_SOFTBALL to "softball",
    ExerciseSessionRecord.EXERCISE_TYPE_SQUASH to "squash",
    ExerciseSessionRecord.EXERCISE_TYPE_STAIR_CLIMBING to "stair_climbing",
    ExerciseSessionRecord.EXERCISE_TYPE_STAIR_CLIMBING_MACHINE to "stair_climbing_machine",
    ExerciseSessionRecord.EXERCISE_TYPE_STRENGTH_TRAINING to "strength_training",
    ExerciseSessionRecord.EXERCISE_TYPE_STRETCHING to "stretching",
    ExerciseSessionRecord.EXERCISE_TYPE_SURFING to "surfing",
    ExerciseSessionRecord.EXERCISE_TYPE_SWIMMING_OPEN_WATER to "swimming_open_water",
    ExerciseSessionRecord.EXERCISE_TYPE_SWIMMING_POOL to "swimming_pool",
    ExerciseSessionRecord.EXERCISE_TYPE_TABLE_TENNIS to "table_tennis",
    ExerciseSessionRecord.EXERCISE_TYPE_TENNIS to "tennis",
    ExerciseSessionRecord.EXERCISE_TYPE_VOLLEYBALL to "volleyball",
    ExerciseSessionRecord.EXERCISE_TYPE_WALKING to "walking",
    ExerciseSessionRecord.EXERCISE_TYPE_WATER_POLO to "water_polo",
    ExerciseSessionRecord.EXERCISE_TYPE_WEIGHTLIFTING to "weightlifting",
    ExerciseSessionRecord.EXERCISE_TYPE_WHEELCHAIR to "wheelchair",
    ExerciseSessionRecord.EXERCISE_TYPE_YOGA to "yoga",
)
