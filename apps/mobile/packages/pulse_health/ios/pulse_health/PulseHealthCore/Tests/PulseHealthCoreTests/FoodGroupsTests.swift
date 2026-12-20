import Foundation
import Testing

@testable import PulseHealthCore

// Invented apps, instants and amounts only.

private let app = "com.example.foodlog"
private let otherApp = "com.example.other"
/// 2026-01-01T00:00:00.123Z.
private let instantMs: Int64 = 1_767_225_600_123

private func part(
  _ id: String, _ field: String, _ value: Double, origin: String = app, ms: Int64 = instantMs, offset: Int = 60
) -> NutrientPart {
  NutrientPart(id: id, key: FoodKey(origin: origin, startMs: ms), utcOffsetMin: offset, field: field, value: value)
}

/// Compares two JSON-like dictionaries the way the channel sends them.
private func same(_ a: [String: Any]?, _ b: [String: Any]?) -> Bool {
  switch (a, b) {
  case (nil, nil): return true
  case let (a?, b?): return NSDictionary(dictionary: a).isEqual(to: b)
  default: return false
  }
}

@Suite struct FoodKeyTests {
  @Test func recordIdIsPinned() {
    // The server replaces a food by its record id: changing how it is derived would duplicate every food already sent.
    #expect(FoodKey(origin: app, startMs: instantMs).recordId == "food-e106abb7e520268a2a17c0ad3ceca5aa")
  }

  @Test func recordIdDependsOnlyOnAppAndInstant() {
    let key = FoodKey(origin: app, startMs: instantMs)
    #expect(key.recordId == FoodKey(origin: app, startMs: instantMs).recordId)
    #expect(key.recordId != FoodKey(origin: otherApp, startMs: instantMs).recordId)
    #expect(key.recordId != FoodKey(origin: app, startMs: instantMs + 1).recordId)
    #expect(key.recordId != FoodKey(origin: "", startMs: instantMs).recordId)
  }

  @Test func recordIdIsNotAHealthKitUuid() {
    let id = FoodKey(origin: app, startMs: instantMs).recordId
    #expect(id.hasPrefix("food-"))
    #expect(id.count == 5 + 32)
    #expect(id.dropFirst(5).allSatisfy { "0123456789abcdef".contains($0) })
    #expect(UUID(uuidString: id) == nil)
  }

  @Test func dateIsRoundedToTheMillisecond() {
    let start = Date(timeIntervalSince1970: Double(instantMs) / 1000 + 0.000_4)
    let key = FoodKey(origin: app, start: start)
    #expect(key.startMs == instantMs)
    #expect(key == FoodKey(origin: app, startMs: instantMs))
    #expect(FoodKey(origin: app, start: start.addingTimeInterval(0.000_2)).startMs == instantMs + 1)
  }

  @Test func startRoundTrips() {
    let key = FoodKey(origin: app, startMs: instantMs)
    #expect(FoodKey(origin: app, start: key.start) == key)
    #expect(iso(key.start) == "2026-01-01T00:00:00.123Z")
  }
}

@Suite struct FoodSampleTests {
  let key = FoodKey(origin: app, startMs: instantMs)

  @Test func groupsAFoodIntoOneEntry() {
    let food = foodSample(
      key,
      [
        part("b", "energy_kcal", 250),
        part("a", "protein_g", 12.5),
        part("c", "carbohydrate_g", 30),
      ])
    let expected: [String: Any] = [
      "record_id": key.recordId,
      "kind": "nutrition",
      "start": "2026-01-01T00:00:00.123Z",
      "utc_offset_min": 60,
      "origin": app,
      "nutrition": ["energy_kcal": 250.0, "protein_g": 12.5, "carbohydrate_g": 30.0],
    ]
    #expect(same(food, expected))
  }

  @Test func aFoodIsAnInstant() {
    let food = foodSample(key, [part("a", "fat_g", 3)])
    #expect(food?["end"] == nil)
  }

  @Test func sumsNutrientsOfOneKind() {
    let food = foodSample(key, [part("a", "fibre_g", 1.5), part("b", "fibre_g", 2), part("c", "fat_g", 4)])
    #expect(same(food?["nutrition"] as? [String: Any], ["fibre_g": 3.5, "fat_g": 4.0]))
  }

  @Test func leavesOutOtherFoods() {
    let food = foodSample(
      key,
      [
        part("a", "energy_kcal", 100),
        part("b", "energy_kcal", 900, origin: otherApp),
        part("c", "energy_kcal", 900, ms: instantMs + 1),
      ])
    #expect(same(food?["nutrition"] as? [String: Any], ["energy_kcal": 100.0]))
  }

  @Test func isNilOnceNoMemberIsLeft() {
    #expect(foodSample(key, []) == nil)
    #expect(foodSample(key, [part("a", "energy_kcal", 100, origin: otherApp)]) == nil)
  }

  @Test func doesNotDependOnTheMembersOrder() {
    let parts = [
      part("c", "energy_kcal", 80, offset: -300),
      part("a", "protein_g", 4, offset: 60),
      part("b", "energy_kcal", 20, offset: 120),
    ]
    let food = foodSample(key, parts)
    #expect(same(food, foodSample(key, parts.reversed())))
    #expect(same(food, foodSample(key, [parts[1], parts[2], parts[0]])))
    // The offset is the first member's by id.
    #expect(food?["utc_offset_min"] as? Int == 60)
  }

  @Test func originIsLeftOutWhenTheAppIsUnknown() {
    let unknown = FoodKey(origin: "", startMs: instantMs)
    let food = foodSample(unknown, [part("a", "energy_kcal", 100, origin: "")])
    #expect(food != nil)
    #expect(food?["origin"] == nil)
    #expect(food?["record_id"] as? String == unknown.recordId)
  }

  @Test func originIsCutTo256Characters() {
    let long = "com.example." + String(repeating: "a", count: 300)
    let food = foodSample(FoodKey(origin: long, startMs: instantMs), [part("a", "fat_g", 1, origin: long)])
    #expect((food?["origin"] as? String)?.count == 256)
    // The record id still comes from the whole app id.
    #expect(food?["record_id"] as? String == FoodKey(origin: long, startMs: instantMs).recordId)
  }
}

@Suite struct FoodIndexTests {
  let key = FoodKey(origin: app, startMs: instantMs)
  let other = FoodKey(origin: otherApp, startMs: instantMs + 5)

  private func temporaryFile() -> URL {
    FileManager.default.temporaryDirectory
      .appendingPathComponent("pulse_health_tests-\(UUID().uuidString)", isDirectory: true)
      .appendingPathComponent("food_index.json")
  }

  @Test func findsTheFoodsOfKnownSamples() {
    let index = FoodIndex(url: nil)
    index.remember([("a", key), ("b", key), ("c", other)])
    #expect(index.keys(for: ["a", "b"]) == [key])
    #expect(index.keys(for: ["a", "c", "unknown"]) == [key, other])
    #expect(index.keys(for: ["unknown"]).isEmpty)
    #expect(index.keys(for: []).isEmpty)
  }

  @Test func aSampleMovedToAnotherFoodIsUpdated() {
    let index = FoodIndex(url: nil)
    index.remember([("a", key)])
    index.remember([("a", other)])
    #expect(index.keys(for: ["a"]) == [other])
  }

  @Test func keepsItsEntriesInTheFile() throws {
    let url = temporaryFile()
    defer { try? FileManager.default.removeItem(at: url.deletingLastPathComponent()) }

    FoodIndex(url: url).remember([("a", key), ("b", other)])
    #expect(FileManager.default.fileExists(atPath: url.path))

    // A later run, such as the background task's, still finds the food of a deleted sample.
    let later = FoodIndex(url: url)
    #expect(later.keys(for: ["a"]) == [key])
    #expect(later.keys(for: ["b"]) == [other])

    later.remember([("c", key)])
    #expect(FoodIndex(url: url).keys(for: ["a", "b", "c"]) == [key, other])
  }

  @Test func theFileHoldsNoValues() throws {
    let url = temporaryFile()
    defer { try? FileManager.default.removeItem(at: url.deletingLastPathComponent()) }
    FoodIndex(url: url).remember([("a", key)])
    let json = try JSONSerialization.jsonObject(with: Data(contentsOf: url)) as? [String: [Any]]
    #expect(json?.count == 1)
    #expect(json?["a"]?.count == 2)
    #expect(json?["a"]?[0] as? String == app)
    #expect((json?["a"]?[1] as? NSNumber)?.int64Value == instantMs)
  }

  @Test func anUnreadableFileIsAnEmptyIndex() throws {
    let url = temporaryFile()
    defer { try? FileManager.default.removeItem(at: url.deletingLastPathComponent()) }
    try FileManager.default.createDirectory(at: url.deletingLastPathComponent(), withIntermediateDirectories: true)

    try Data("not json".utf8).write(to: url)
    #expect(FoodIndex(url: url).keys(for: ["a"]).isEmpty)

    // Malformed entries are skipped, the rest is kept.
    try Data(#"{"a": ["\#(app)", \#(instantMs)], "b": ["only one"], "c": [1, 2]}"#.utf8).write(to: url)
    let index = FoodIndex(url: url)
    #expect(index.keys(for: ["a", "b", "c"]) == [key])

    // Remembering again rewrites a usable file.
    index.remember([("d", other)])
    #expect(FoodIndex(url: url).keys(for: ["a", "d"]) == [key, other])
  }

  @Test func aDeletionIsPrunedOnceAnAnchorPastItIsSaved() throws {
    let url = temporaryFile()
    defer { try? FileManager.default.removeItem(at: url.deletingLastPathComponent()) }
    let index = FoodIndex(url: url)
    index.remember([("a", key), ("b", key), ("c", other)])

    index.read(deleted: ["a", "unknown"], anchor: "page-1")
    // Until the anchor is saved, the page may be read again and the deletion must still find its food.
    #expect(index.keys(for: ["a"]) == [key])

    index.anchorSaved("page-1")
    #expect(index.keys(for: ["a"]).isEmpty)
    #expect(index.keys(for: ["b", "c"]) == [key, other])
    // And in the file.
    #expect(FoodIndex(url: url).keys(for: ["a", "b", "c"]) == [key, other])
  }

  @Test func aPageReadAgainAfterAFailedUploadStillFindsItsFood() {
    let index = FoodIndex(url: nil)
    index.remember([("a", key)])
    index.read(deleted: ["a"], anchor: "page-1")
    // The upload failed: the anchor isn't saved and the same page is read again.
    index.read(deleted: ["a"], anchor: "page-1-again")
    #expect(index.keys(for: ["a"]) == [key])
    // The first read's anchor, saved late, doesn't prune what the later read is still sending.
    index.anchorSaved("page-1")
    #expect(index.keys(for: ["a"]) == [key])
    index.anchorSaved("page-1-again")
    #expect(index.keys(for: ["a"]).isEmpty)
  }

  @Test func savingALaterAnchorPrunesTheEarlierPagesDeletions() {
    let index = FoodIndex(url: nil)
    index.remember([("a", key), ("b", other)])
    index.read(deleted: ["a"], anchor: "page-1")
    index.read(deleted: [], anchor: "page-2")
    index.read(deleted: ["b"], anchor: "page-3")
    index.anchorSaved("page-2")
    #expect(index.keys(for: ["a"]).isEmpty)
    // A deletion read after the saved page is kept.
    #expect(index.keys(for: ["b"]) == [other])
    index.anchorSaved("page-3")
    #expect(index.keys(for: ["b"]).isEmpty)
  }

  @Test func anUnknownAnchorPrunesNothing() {
    let index = FoodIndex(url: nil)
    index.remember([("a", key)])
    index.read(deleted: ["a"], anchor: "page-1")
    // Another type's anchor, or one read before a restart.
    index.anchorSaved("someone-elses")
    #expect(index.keys(for: ["a"]) == [key])
    // A restarted app knows no pages: the deletion is read again from the saved anchor.
    let url = temporaryFile()
    defer { try? FileManager.default.removeItem(at: url.deletingLastPathComponent()) }
    FoodIndex(url: url).remember([("a", key)])
    let restarted = FoodIndex(url: url)
    restarted.anchorSaved("page-1")
    #expect(restarted.keys(for: ["a"]) == [key])
  }

  @Test func aSampleStillThereIsNeverPruned() {
    let index = FoodIndex(url: nil)
    index.remember([("a", key), ("b", key)])
    index.read(deleted: ["a"], anchor: "page-1")
    index.anchorSaved("page-1")
    #expect(index.keys(for: ["b"]) == [key])
    // Saving the same anchor again changes nothing.
    index.anchorSaved("page-1")
    #expect(index.keys(for: ["b"]) == [key])
  }

  @Test func aMissingFileIsAnEmptyIndex() {
    #expect(FoodIndex(url: temporaryFile()).keys(for: ["a"]).isEmpty)
  }
}

@Suite struct IsoTests {
  @Test func isUtcWithMilliseconds() {
    #expect(iso(Date(timeIntervalSince1970: 0)) == "1970-01-01T00:00:00.000Z")
    #expect(iso(Date(timeIntervalSince1970: 1_767_225_600.5)) == "2026-01-01T00:00:00.500Z")
  }
}
