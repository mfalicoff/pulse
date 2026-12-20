import Foundation
import HealthKit

/// What HealthKit reads for one `HealthSampleKind` of the API contract.
struct HealthKind {
  /// The types the anchored query runs on, each with its own condition, if any, besides the read window.
  let queryTypes: [(type: HKSampleType, predicate: NSPredicate?)]
  /// The types the user is asked to allow reading. A food correlation can't be asked for itself: its nutrients are.
  let readTypes: Set<HKObjectType>
  /// Whether the query also reads nutrient samples outside any food correlation, to group them into foods
  /// (`FoodGroups.swift`).
  let groupsNutrients: Bool

  init(queryType: HKSampleType, readTypes: Set<HKObjectType>) {
    self.init(queryTypes: [(queryType, nil)], readTypes: readTypes, groupsNutrients: false)
  }

  init(
    queryTypes: [(type: HKSampleType, predicate: NSPredicate?)], readTypes: Set<HKObjectType>, groupsNutrients: Bool
  ) {
    self.queryTypes = queryTypes
    self.readTypes = readTypes
    self.groupsNutrients = groupsNutrients
  }

  /// The anchored query's descriptors, within `window` when there is one.
  func descriptors(within window: NSPredicate?) -> [HKQueryDescriptor] {
    queryTypes.map { type, predicate in
      let parts = [predicate, window].compactMap { $0 }
      return HKQueryDescriptor(
        sampleType: type,
        predicate: parts.count > 1 ? NSCompoundPredicate(andPredicateWithSubpredicates: parts) : parts.first)
    }
  }
}

/// The HealthKit type behind each `HealthSampleKind`. `menstruation_period` has no HealthKit counterpart (HealthKit
/// records the flow per day, which is `menstruation_flow`), so it is never offered here.
let healthKinds: [String: HealthKind] = {
  var kinds: [String: HealthKind] = [:]
  // A food is a food correlation, or nutrient samples some app wrote with no correlation around them
  // (`FoodGroups.swift`). A nutrient sample inside a correlation is read with its correlation.
  kinds["nutrition"] = HealthKind(
    queryTypes: [(HKCorrelationType(.food), nil)]
      + nutrients.map { (HKQuantityType($0.type), HKQuery.predicateForObjectsWithNoCorrelation()) },
    readTypes: Set(nutrients.map { HKQuantityType($0.type) }),
    groupsNutrients: true
  )
  for (name, id) in [
    ("weight", HKQuantityTypeIdentifier.bodyMass),
    ("body_fat", .bodyFatPercentage),
    ("steps", .stepCount),
  ] {
    let type = HKQuantityType(id)
    kinds[name] = HealthKind(queryType: type, readTypes: [type])
  }
  for (name, id) in [
    ("menstruation_flow", HKCategoryTypeIdentifier.menstrualFlow),
    ("sleep", .sleepAnalysis),
  ] {
    let type = HKCategoryType(id)
    kinds[name] = HealthKind(queryType: type, readTypes: [type])
  }
  let workout = HKObjectType.workoutType()
  kinds["workout"] = HealthKind(queryType: workout, readTypes: [workout])
  return kinds
}()

/// A food's nutrients, as the contract's `NutritionValues` fields.
let nutrients: [(type: HKQuantityTypeIdentifier, field: String, unit: HKUnit)] = [
  (.dietaryEnergyConsumed, "energy_kcal", .kilocalorie()),
  (.dietaryProtein, "protein_g", .gram()),
  (.dietaryCarbohydrates, "carbohydrate_g", .gram()),
  (.dietaryFatTotal, "fat_g", .gram()),
  (.dietaryFiber, "fibre_g", .gram()),
]

/// A HealthKit sample as the contract's `HealthSample` JSON (see `contracts/openapi.yaml`), or nil when it carries
/// nothing the contract records (a food with no nutrient Pulse reads, a day marked with no flow). Values keep
/// HealthKit's precision; the app checks the contract's ranges before uploading.
func toSample(_ sample: HKSample) -> [String: Any]? {
  var out: [String: Any] = [
    "record_id": sample.uuid.uuidString,
    "start": iso(sample.startDate),
    "utc_offset_min": offsetMinutes(sample),
  ]
  let origin = sample.sourceRevision.source.bundleIdentifier
  if !origin.isEmpty { out["origin"] = String(origin.prefix(256)) }

  func interval() { out["end"] = iso(max(sample.endDate, sample.startDate)) }

  switch sample {
  case let food as HKCorrelation where food.correlationType == HKCorrelationType(.food):
    // A food entry is an instant: its end is left out. One sample per food, whatever nutrients it holds.
    var values: [String: Any] = [:]
    for nutrient in nutrients {
      let type = HKQuantityType(nutrient.type)
      let parts = food.objects(for: type).compactMap { $0 as? HKQuantitySample }
      if parts.isEmpty { continue }
      values[nutrient.field] = parts.reduce(0.0) { $0 + $1.quantity.doubleValue(for: nutrient.unit) }
    }
    if values.isEmpty { return nil }
    out["kind"] = "nutrition"
    out["nutrition"] = values
  case let quantity as HKQuantitySample:
    switch quantity.quantityType {
    case HKQuantityType(.bodyMass):
      out["kind"] = "weight"
      out["weight"] = ["kg": quantity.quantity.doubleValue(for: .gramUnit(with: .kilo))]
    case HKQuantityType(.bodyFatPercentage):
      out["kind"] = "body_fat"
      // HealthKit's percent unit is a fraction: 0.18 is 18 %.
      out["body_fat"] = ["percent": quantity.quantity.doubleValue(for: .percent()) * 100]
    case HKQuantityType(.stepCount):
      out["kind"] = "steps"
      interval()
      out["steps"] = ["count": Int(quantity.quantity.doubleValue(for: .count()).rounded())]
    default:
      return nil
    }
  case let category as HKCategorySample:
    switch category.categoryType {
    case HKCategoryType(.menstrualFlow):
      guard let flow = menstrualFlows[category.value] else { return nil }
      out["kind"] = "menstruation_flow"
      out["menstruation_flow"] = ["flow": flow]
    case HKCategoryType(.sleepAnalysis):
      // HealthKit stores a night as one sample per stage interval, not as a session. Each is sent as a sleep sample
      // with its one stage, so its id stays HealthKit's and a deletion removes exactly it.
      out["kind"] = "sleep"
      interval()
      out["sleep"] = [
        "stages": [
          [
            "stage": sleepStages[category.value] ?? "unknown",
            "start": out["start"]!,
            "end": out["end"]!,
          ]
        ]
      ]
    default:
      return nil
    }
  case let workout as HKWorkout:
    out["kind"] = "workout"
    interval()
    out["workout"] = ["activity_type": activityType(workout)]
  default:
    return nil
  }
  return out
}

/// A nutrient sample as a part of a food, or nil when Pulse doesn't read its nutrient. Only for a sample outside any
/// food correlation (`FoodGroups.swift`).
func nutrientPart(_ sample: HKSample) -> NutrientPart? {
  guard let quantity = sample as? HKQuantitySample,
    let nutrient = nutrients.first(where: { HKQuantityType($0.type) == quantity.quantityType })
  else { return nil }
  return NutrientPart(
    id: sample.uuid.uuidString,
    key: FoodKey(origin: sample.sourceRevision.source.bundleIdentifier, start: sample.startDate),
    utcOffsetMin: offsetMinutes(sample),
    field: nutrient.field,
    value: quantity.quantity.doubleValue(for: nutrient.unit)
  )
}

/// The sample's UTC offset in minutes: from its time zone metadata when the writing app set one, else the phone's
/// at that instant.
private func offsetMinutes(_ sample: HKSample) -> Int {
  let zone = (sample.metadata?[HKMetadataKeyTimeZone] as? String).flatMap(TimeZone.init(identifier:))
  return (zone ?? .current).secondsFromGMT(for: sample.startDate) / 60
}

private let isoFormatter: ISO8601DateFormatter = {
  let f = ISO8601DateFormatter()
  f.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
  return f
}()

func iso(_ date: Date) -> String { isoFormatter.string(from: date) }

/// HealthKit's menstrual flow (`HKCategoryValueVaginalBleeding`, formerly `HKCategoryValueMenstrualFlow`) by raw
/// value. 5 is "none": a day marked with no flow is not a flow sample.
private let menstrualFlows: [Int: String] = [1: "unknown", 2: "light", 3: "medium", 4: "heavy"]

/// HealthKit's sleep analysis values by raw value, in the contract's words. "Core" is light sleep.
private let sleepStages: [Int: String] = [
  0: "in_bed", 1: "asleep", 2: "awake", 3: "light", 4: "deep", 5: "rem",
]

/// The workout's type in lower snake_case. Types Health Connect also has use its names, so a session reads the same
/// from either platform; the rest use HealthKit's own.
private func activityType(_ workout: HKWorkout) -> String {
  let indoor = workout.metadata?[HKMetadataKeyIndoorWorkout] as? Bool ?? false
  switch workout.workoutActivityType {
  case .running: return indoor ? "running_treadmill" : "running"
  case .cycling: return indoor ? "biking_stationary" : "biking"
  case .swimming:
    let location = (workout.metadata?[HKMetadataKeySwimmingLocationType] as? NSNumber)?.intValue
    return location == HKWorkoutSwimmingLocationType.openWater.rawValue ? "swimming_open_water" : "swimming_pool"
  default: return activityTypes[workout.workoutActivityType] ?? "other_workout"
  }
}

private let activityTypes: [HKWorkoutActivityType: String] = {
  var types: [HKWorkoutActivityType: String] = [
  .americanFootball: "football_american",
  .archery: "archery",
  .australianFootball: "football_australian",
  .badminton: "badminton",
  .barre: "barre",
  .baseball: "baseball",
  .basketball: "basketball",
  .bowling: "bowling",
  .boxing: "boxing",
  .cardioDance: "dancing",
  .climbing: "rock_climbing",
  .cooldown: "cooldown",
  .coreTraining: "core_training",
  .cricket: "cricket",
  .crossCountrySkiing: "cross_country_skiing",
  .crossTraining: "cross_training",
  .curling: "curling",
  .downhillSkiing: "skiing",
  .elliptical: "elliptical",
  .equestrianSports: "equestrian_sports",
  .fencing: "fencing",
  .fishing: "fishing",
  .fitnessGaming: "fitness_gaming",
  .flexibility: "stretching",
  .functionalStrengthTraining: "functional_strength_training",
  .golf: "golf",
  .gymnastics: "gymnastics",
  .handball: "handball",
  .handCycling: "hand_cycling",
  .highIntensityIntervalTraining: "high_intensity_interval_training",
  .hiking: "hiking",
  .hockey: "ice_hockey",
  .hunting: "hunting",
  .jumpRope: "jump_rope",
  .kickboxing: "kickboxing",
  .lacrosse: "lacrosse",
  .martialArts: "martial_arts",
  .mindAndBody: "mind_and_body",
  .mixedCardio: "mixed_cardio",
  .paddleSports: "paddling",
  .pickleball: "pickleball",
  .pilates: "pilates",
  .play: "play",
  .preparationAndRecovery: "preparation_and_recovery",
  .racquetball: "racquetball",
  .rowing: "rowing",
  .rugby: "rugby",
  .sailing: "sailing",
  .skatingSports: "skating",
  .snowboarding: "snowboarding",
  .snowSports: "snow_sports",
  .soccer: "soccer",
  .socialDance: "dancing",
  .softball: "softball",
  .squash: "squash",
  .stairClimbing: "stair_climbing_machine",
  .stairs: "stair_climbing",
  .stepTraining: "step_training",
  .surfingSports: "surfing",
  .tableTennis: "table_tennis",
  .taiChi: "tai_chi",
  .tennis: "tennis",
  .trackAndField: "track_and_field",
  .traditionalStrengthTraining: "strength_training",
  .volleyball: "volleyball",
  .walking: "walking",
  .waterFitness: "water_fitness",
  .waterPolo: "water_polo",
  .waterSports: "water_sports",
  .wheelchairRunPace: "wheelchair",
  .wheelchairWalkPace: "wheelchair",
  .wrestling: "wrestling",
  .yoga: "yoga",
  .other: "other_workout",
  ]
  if #available(iOS 16.0, *) {
    types[.swimBikeRun] = "swim_bike_run"
    types[.transition] = "transition"
  }
  return types
}()
