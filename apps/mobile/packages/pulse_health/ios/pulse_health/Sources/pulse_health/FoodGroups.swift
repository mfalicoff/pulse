import CryptoKit
import Foundation

// Food logged as nutrient samples with no food correlation around them.
//
// HealthKit's model for a food is a correlation holding its nutrient samples, and a correlation is read as one food
// entry (`toSample`). An app may also write the nutrient samples on their own. Those are grouped here into food
// entries: the uncorrelated nutrient samples one app wrote at one instant are one food. A group's record id comes from
// its app and instant, not from its members, so it stays the same whatever page or read its members arrive in, and
// whichever of them are added or deleted later. Each time a member changes, the whole group is read again from
// HealthKit and sent again: the server replaces the entry, or deletes it once no member is left.
//
// A deletion only names the deleted sample's UUID, so `FoodIndex` remembers which group each member belongs to.
// Nothing here holds or logs values: the index keeps ids, app ids and instants.

/// One food made of uncorrelated nutrient samples: the app that wrote them and the instant, to the millisecond.
struct FoodKey: Hashable {
  let origin: String
  let startMs: Int64

  init(origin: String, startMs: Int64) {
    self.origin = origin
    self.startMs = startMs
  }

  init(origin: String, start: Date) {
    self.init(origin: origin, startMs: Int64((start.timeIntervalSince1970 * 1000).rounded()))
  }

  var start: Date { Date(timeIntervalSince1970: Double(startMs) / 1000) }

  /// The food's record id: derived from its app and instant, so it never depends on which members exist. Prefixed,
  /// so it can't be mistaken for a HealthKit UUID.
  var recordId: String {
    let digest = SHA256.hash(data: Data("\(origin)\n\(startMs)".utf8))
    return "food-" + digest.prefix(16).map { String(format: "%02x", $0) }.joined()
  }
}

/// An uncorrelated nutrient sample, reduced to what grouping needs.
struct NutrientPart {
  let id: String
  let key: FoodKey
  let utcOffsetMin: Int
  /// The contract's `NutritionValues` field.
  let field: String
  let value: Double
}

/// The food entry, as the contract's `HealthSample` JSON, made of `parts`: every uncorrelated nutrient sample of
/// `key` that HealthKit holds now. Nil when there is none left, so the entry is deleted. Like a correlation, a food
/// is an instant (its end is left out) and its nutrients of one kind are summed.
func foodSample(_ key: FoodKey, _ parts: [NutrientPart]) -> [String: Any]? {
  let parts = parts.filter { $0.key == key }.sorted { $0.id < $1.id }
  guard let first = parts.first else { return nil }
  var values: [String: Double] = [:]
  for part in parts { values[part.field, default: 0] += part.value }
  var out: [String: Any] = [
    "record_id": key.recordId,
    "kind": "nutrition",
    "start": iso(key.start),
    "utc_offset_min": first.utcOffsetMin,
    "nutrition": values,
  ]
  if !key.origin.isEmpty { out["origin"] = String(key.origin.prefix(256)) }
  return out
}

/// Which food each uncorrelated nutrient sample belongs to, kept in a file so that a deletion read in a later run
/// still finds its food. An entry stays after its sample is deleted: if that page's upload fails, the page is read
/// again from the same anchor and the deletion still has to find its food.
final class FoodIndex {
  private let url: URL?
  private let lock = NSLock()
  private var entries: [String: FoodKey]?

  /// `url` nil keeps the index in memory only.
  init(url: URL?) { self.url = url }

  static let shared = FoodIndex(
    url: FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first?
      .appendingPathComponent("pulse_health", isDirectory: true)
      .appendingPathComponent("food_index.json"))

  /// Remembers each sample's food. Written to the file before the page is returned, so a deletion read later finds it.
  func remember(_ parts: [(id: String, key: FoodKey)]) {
    lock.lock()
    defer { lock.unlock() }
    var all = loaded()
    var changed = false
    for part in parts where all[part.id] != part.key {
      all[part.id] = part.key
      changed = true
    }
    entries = all
    if changed { save(all) }
  }

  /// The foods of the samples with these ids that the index knows.
  func keys(for ids: [String]) -> Set<FoodKey> {
    lock.lock()
    defer { lock.unlock() }
    let all = loaded()
    return Set(ids.compactMap { all[$0] })
  }

  private func loaded() -> [String: FoodKey] {
    if let entries { return entries }
    var out: [String: FoodKey] = [:]
    if let url, let data = try? Data(contentsOf: url),
      let json = try? JSONSerialization.jsonObject(with: data) as? [String: [Any]]
    {
      for (id, value) in json {
        guard value.count == 2, let origin = value[0] as? String, let ms = value[1] as? NSNumber else { continue }
        out[id] = FoodKey(origin: origin, startMs: ms.int64Value)
      }
    }
    entries = out
    return out
  }

  private func save(_ all: [String: FoodKey]) {
    guard let url else { return }
    let json = all.mapValues { [$0.origin, NSNumber(value: $0.startMs)] as [Any] }
    guard let data = try? JSONSerialization.data(withJSONObject: json) else { return }
    try? FileManager.default.createDirectory(
      at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
    try? data.write(to: url, options: .atomic)
  }
}
