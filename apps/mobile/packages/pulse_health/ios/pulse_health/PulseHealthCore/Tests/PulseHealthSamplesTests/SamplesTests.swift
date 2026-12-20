import Foundation
import HealthKit
import PulseHealthCore
import Testing

@testable import PulseHealthSamples

// Invented samples only: made in memory, never saved to a health store.

/// 2026-01-01T08:00:00.250Z.
private let start = Date(timeIntervalSince1970: 1_767_254_400.25)
private let end = start.addingTimeInterval(30 * 60)

private func quantity(
  _ id: HKQuantityTypeIdentifier, _ unit: HKUnit, _ value: Double, from: Date = start, to: Date = start,
  metadata: [String: Any]? = nil
) -> HKQuantitySample {
  HKQuantitySample(
    type: HKQuantityType(id), quantity: HKQuantity(unit: unit, doubleValue: value), start: from, end: to,
    metadata: metadata)
}

private func category(
  _ id: HKCategoryTypeIdentifier, _ value: Int, metadata: [String: Any]? = nil
) -> HKCategorySample {
  HKCategorySample(type: HKCategoryType(id), value: value, start: start, end: end, metadata: metadata)
}

private func flow(_ value: Int) -> HKCategorySample {
  // HealthKit requires every menstrual flow sample to say whether it starts a cycle.
  category(.menstrualFlow, value, metadata: [HKMetadataKeyMenstrualCycleStart: false])
}

private func workout(_ type: HKWorkoutActivityType, metadata: [String: Any]? = nil) -> HKWorkout {
  HKWorkout(
    activityType: type, start: start, end: end, duration: end.timeIntervalSince(start), totalEnergyBurned: nil,
    totalDistance: nil, metadata: metadata)
}

private func food(_ parts: [HKSample]) -> HKCorrelation {
  HKCorrelation(type: HKCorrelationType(.food), start: start, end: start, objects: Set(parts))
}

private func number(_ value: Any?) -> Double? { (value as? NSNumber)?.doubleValue }

private func phoneOffset(at date: Date = start) -> Int { TimeZone.current.secondsFromGMT(for: date) / 60 }

@Suite struct SampleEnvelopeTests {
  @Test func carriesHealthKitsIdInstantAndApp() throws {
    let sample = quantity(.bodyMass, .gramUnit(with: .kilo), 70)
    let out = try #require(toSample(sample))
    #expect(out["record_id"] as? String == sample.uuid.uuidString)
    #expect(out["start"] as? String == "2026-01-01T08:00:00.250Z")
    let origin = sample.sourceRevision.source.bundleIdentifier
    #expect(out["origin"] as? String == (origin.isEmpty ? nil : String(origin.prefix(256))))
  }

  @Test func offsetComesFromTheSamplesTimeZone() throws {
    // UTC+05:30 all year, and UTC-03:00 all year: neither depends on the simulator's zone.
    let east = quantity(.bodyMass, .gramUnit(with: .kilo), 70, metadata: [HKMetadataKeyTimeZone: "Asia/Kolkata"])
    #expect(try #require(toSample(east))["utc_offset_min"] as? Int == 330)
    let west = quantity(.bodyMass, .gramUnit(with: .kilo), 70, metadata: [HKMetadataKeyTimeZone: "America/Sao_Paulo"])
    #expect(try #require(toSample(west))["utc_offset_min"] as? Int == -180)
  }

  @Test func offsetFallsBackToThePhonesZone() throws {
    let plain = quantity(.bodyMass, .gramUnit(with: .kilo), 70)
    #expect(try #require(toSample(plain))["utc_offset_min"] as? Int == phoneOffset())
  }

  @Test func typesPulseDoesntRecordAreNil() {
    #expect(toSample(quantity(.heartRate, .count().unitDivided(by: .minute()), 60)) == nil)
    #expect(toSample(quantity(.dietaryProtein, .gram(), 20)) == nil)
    #expect(toSample(category(.mindfulSession, 0)) == nil)
  }
}

@Suite struct QuantitySampleTests {
  @Test func weightIsInKilograms() throws {
    let out = try #require(toSample(quantity(.bodyMass, .pound(), 154)))
    #expect(out["kind"] as? String == "weight")
    let kg = try #require(number((out["weight"] as? [String: Any])?["kg"]))
    #expect(abs(kg - 154 * 0.453_592_37) < 0.000_000_1)
    // An instant: no end.
    #expect(out["end"] == nil)
  }

  @Test func bodyFatIsAPercentage() throws {
    // HealthKit's percent unit is a fraction.
    let out = try #require(toSample(quantity(.bodyFatPercentage, .percent(), 0.183)))
    #expect(out["kind"] as? String == "body_fat")
    let percent = try #require(number((out["body_fat"] as? [String: Any])?["percent"]))
    #expect(abs(percent - 18.3) < 0.000_001)
    #expect(out["end"] == nil)
  }

  @Test func stepsAreAWholeCountOverAnInterval() throws {
    let out = try #require(toSample(quantity(.stepCount, .count(), 1234.6, to: end)))
    #expect(out["kind"] as? String == "steps")
    #expect((out["steps"] as? [String: Any])?["count"] as? Int == 1235)
    #expect(out["end"] as? String == "2026-01-01T08:30:00.250Z")
  }
}

@Suite struct CategorySampleTests {
  @Test(arguments: [(1, "unknown"), (2, "light"), (3, "medium"), (4, "heavy")])
  func flowValues(_ value: Int, _ name: String) throws {
    let out = try #require(toSample(flow(value)))
    #expect(out["kind"] as? String == "menstruation_flow")
    #expect((out["menstruation_flow"] as? [String: Any])?["flow"] as? String == name)
  }

  @Test func dayMarkedWithNoFlowIsNil() {
    #expect(toSample(flow(5)) == nil)
  }

  @Test(arguments: [(0, "in_bed"), (1, "asleep"), (2, "awake"), (3, "light"), (4, "deep"), (5, "rem")])
  func sleepStages(_ value: Int, _ name: String) throws {
    let out = try #require(toSample(category(.sleepAnalysis, value)))
    #expect(out["kind"] as? String == "sleep")
    #expect(out["end"] as? String == "2026-01-01T08:30:00.250Z")
    // One stage per sample, over the sample's own interval.
    let stages = try #require((out["sleep"] as? [String: Any])?["stages"] as? [[String: Any]])
    #expect(stages.count == 1)
    #expect(stages.first?["stage"] as? String == name)
    #expect(stages.first?["start"] as? String == out["start"] as? String)
    #expect(stages.first?["end"] as? String == out["end"] as? String)
  }
}

@Suite struct WorkoutTests {
  private func name(_ sample: HKWorkout) throws -> String? {
    let out = try #require(toSample(sample))
    #expect(out["kind"] as? String == "workout")
    #expect(out["end"] as? String == "2026-01-01T08:30:00.250Z")
    return (out["workout"] as? [String: Any])?["activity_type"] as? String
  }

  @Test func indoorAndOutdoor() throws {
    let indoor = [HKMetadataKeyIndoorWorkout: true]
    #expect(try name(workout(.running)) == "running")
    #expect(try name(workout(.running, metadata: indoor)) == "running_treadmill")
    #expect(try name(workout(.cycling, metadata: [HKMetadataKeyIndoorWorkout: false])) == "biking")
    #expect(try name(workout(.cycling, metadata: indoor)) == "biking_stationary")
  }

  @Test func swimmingLocation() throws {
    func swim(_ location: HKWorkoutSwimmingLocationType) -> HKWorkout {
      // HealthKit requires a pool swim to give its lap length.
      var metadata: [String: Any] = [HKMetadataKeySwimmingLocationType: NSNumber(value: location.rawValue)]
      if location == .pool { metadata[HKMetadataKeyLapLength] = HKQuantity(unit: .meter(), doubleValue: 25) }
      return workout(.swimming, metadata: metadata)
    }
    #expect(try name(swim(.openWater)) == "swimming_open_water")
    #expect(try name(swim(.pool)) == "swimming_pool")
    #expect(try name(workout(.swimming)) == "swimming_pool")
  }

  @Test(arguments: [
    (HKWorkoutActivityType.traditionalStrengthTraining, "strength_training"),
    (.functionalStrengthTraining, "functional_strength_training"),
    (.highIntensityIntervalTraining, "high_intensity_interval_training"),
    (.walking, "walking"),
    (.hiking, "hiking"),
    (.rowing, "rowing"),
    (.yoga, "yoga"),
    (.flexibility, "stretching"),
    (.downhillSkiing, "skiing"),
    (.hockey, "ice_hockey"),
    (.stairClimbing, "stair_climbing_machine"),
    (.cardioDance, "dancing"),
    (.socialDance, "dancing"),
    (.wheelchairRunPace, "wheelchair"),
    (.other, "other_workout"),
  ])
  func namedTypes(_ type: HKWorkoutActivityType, _ expected: String) throws {
    #expect(try name(workout(type)) == expected)
  }

  // The multisport types are iOS 16's, like their names in `activityTypes`.
  @available(iOS 16.0, *)
  @Test func multisportTypes() throws {
    #expect(try name(workout(.swimBikeRun)) == "swim_bike_run")
    #expect(try name(workout(.transition)) == "transition")
  }

  @Test func typeWithoutANameIsOther() throws {
    #expect(try name(workout(.discSports)) == "other_workout")
  }
}

@Suite struct FoodCorrelationTests {
  @Test func sumsEachNutrientInItsUnit() throws {
    let entry = food([
      quantity(.dietaryEnergyConsumed, .kilocalorie(), 300),
      // 418.4 kJ is 100 kcal.
      quantity(.dietaryEnergyConsumed, .jouleUnit(with: .kilo), 418.4),
      quantity(.dietaryProtein, .gram(), 20),
      quantity(.dietaryCarbohydrates, .gramUnit(with: .milli), 45_000),
      quantity(.dietaryFatTotal, .gram(), 12.5),
      quantity(.dietaryFiber, .gram(), 6),
      // Not a nutrient Pulse reads.
      quantity(.dietarySugar, .gram(), 30),
    ])
    let out = try #require(toSample(entry))
    #expect(out["kind"] as? String == "nutrition")
    #expect(out["record_id"] as? String == entry.uuid.uuidString)
    // A food entry is an instant.
    #expect(out["end"] == nil)
    let values = try #require(out["nutrition"] as? [String: Any])
    #expect(Set(values.keys) == ["energy_kcal", "protein_g", "carbohydrate_g", "fat_g", "fibre_g"])
    #expect(abs(try #require(number(values["energy_kcal"])) - 400) < 0.000_001)
    #expect(number(values["protein_g"]) == 20)
    #expect(abs(try #require(number(values["carbohydrate_g"])) - 45) < 0.000_001)
    #expect(number(values["fat_g"]) == 12.5)
    #expect(number(values["fibre_g"]) == 6)
  }

  @Test func leavesOutNutrientsItDoesntHold() throws {
    let out = try #require(toSample(food([quantity(.dietaryProtein, .gram(), 25)])))
    #expect(Set(try #require(out["nutrition"] as? [String: Any]).keys) == ["protein_g"])
  }

  @Test func foodWithNoNutrientPulseReadsIsNil() {
    #expect(toSample(food([quantity(.dietarySugar, .gram(), 30)])) == nil)
  }
}

@Suite struct NutrientPartTests {
  @Test func carriesItsFoodKeyAndValue() throws {
    let sample = quantity(
      .dietaryEnergyConsumed, .jouleUnit(with: .kilo), 418.4, metadata: [HKMetadataKeyTimeZone: "Asia/Kolkata"])
    let part = try #require(nutrientPart(sample))
    #expect(part.id == sample.uuid.uuidString)
    #expect(part.field == "energy_kcal")
    #expect(abs(part.value - 100) < 0.000_001)
    #expect(part.utcOffsetMin == 330)
    #expect(part.key == FoodKey(origin: sample.sourceRevision.source.bundleIdentifier, start: start))
    #expect(part.key.startMs == 1_767_254_400_250)
  }

  @Test(arguments: [
    (HKQuantityTypeIdentifier.dietaryProtein, "protein_g"),
    (.dietaryCarbohydrates, "carbohydrate_g"),
    (.dietaryFatTotal, "fat_g"),
    (.dietaryFiber, "fibre_g"),
  ])
  func gramFields(_ id: HKQuantityTypeIdentifier, _ field: String) throws {
    let part = try #require(nutrientPart(quantity(id, .gramUnit(with: .milli), 2500)))
    #expect(part.field == field)
    #expect(abs(part.value - 2.5) < 0.000_001)
  }

  @Test func otherSamplesAreNotParts() {
    #expect(nutrientPart(quantity(.dietarySugar, .gram(), 30)) == nil)
    #expect(nutrientPart(quantity(.bodyMass, .gramUnit(with: .kilo), 70)) == nil)
    #expect(nutrientPart(category(.sleepAnalysis, 4)) == nil)
    #expect(nutrientPart(food([quantity(.dietaryProtein, .gram(), 20)])) == nil)
  }
}

@Suite struct HealthKindTests {
  @Test func everyContractKindButThePeriod() {
    // The contract's HealthSampleKind, less menstruation_period, which HealthKit doesn't record.
    #expect(
      Set(healthKinds.keys) == ["nutrition", "weight", "body_fat", "workout", "menstruation_flow", "steps", "sleep"])
  }

  @Test func onlyFoodGroupsNutrients() {
    for (name, kind) in healthKinds {
      #expect(kind.groupsNutrients == (name == "nutrition"), "\(name)")
    }
  }

  @Test func foodReadsCorrelationsAndUncorrelatedNutrients() throws {
    let kind = try #require(healthKinds["nutrition"])
    #expect(kind.queryTypes.count == 1 + nutrients.count)
    #expect(kind.queryTypes.first?.type == HKCorrelationType(.food))
    #expect(kind.queryTypes.first?.predicate == nil)
    #expect(kind.queryTypes.dropFirst().allSatisfy { $0.predicate != nil })
    // A correlation can't be asked for: its nutrients are.
    #expect(kind.readTypes == Set(nutrients.map { HKQuantityType($0.type) }))
  }

  @Test func descriptorsAddTheWindow() throws {
    let window = HKQuery.predicateForSamples(withStart: start, end: nil, options: .strictStartDate)
    let food = try #require(healthKinds["nutrition"]).descriptors(within: window)
    #expect(food.first?.predicate == window)
    #expect(food.dropFirst().allSatisfy { ($0.predicate as? NSCompoundPredicate)?.subpredicates.count == 2 })

    let weight = try #require(healthKinds["weight"])
    #expect(weight.descriptors(within: window).map(\.predicate) == [window])
    #expect(weight.descriptors(within: nil).map(\.predicate) == [nil])
    #expect(weight.descriptors(within: nil).map(\.sampleType) == [HKQuantityType(.bodyMass)])
  }
}
