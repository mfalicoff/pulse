import Flutter
import HealthKit
import PulseHealthCore
import UIKit

/// The iOS side of the `pulse/health` channel (see `lib/pulse_health.dart`): reads HealthKit.
///
/// Each type is read with an `HKAnchoredObjectQuery`, which returns what was added and deleted after an anchor.
/// Anchors are JSON: `{"anchor": the archived HKQueryAnchor, "v": its version}`, plus `"since"` while the first read is still paging
/// through the records that start from `since_ms`. After that, reads take everything added after the anchor, whatever
/// its date, so a back-dated record isn't missed. HealthKit has no edit: a changed record is a deletion and a new one.
/// Food is read from food correlations and from nutrient samples written with no correlation (`FoodGroups.swift`, in
/// `PulseHealthCore`).
/// Nothing here logs values.
public class PulseHealthPlugin: NSObject, FlutterPlugin {
  private let store = HKHealthStore()

  public static func register(with registrar: FlutterPluginRegistrar) {
    let channel = FlutterMethodChannel(name: "pulse/health", binaryMessenger: registrar.messenger())
    registrar.addMethodCallDelegate(PulseHealthPlugin(), channel: channel)
  }

  public func handle(_ call: FlutterMethodCall, result: @escaping FlutterResult) {
    let args = call.arguments as? [String: Any] ?? [:]
    let reply: (Result<Any?, HealthError>) -> Void = { outcome in
      DispatchQueue.main.async {
        switch outcome {
        case .success(let value): result(value)
        case .failure(let error): result(FlutterError(code: error.code, message: nil, details: nil))
        }
      }
    }
    switch call.method {
    case "status":
      result(HKHealthStore.isHealthDataAvailable() ? "available" : "unavailable")
    case "grantedTypes":
      guard HKHealthStore.isHealthDataAvailable() else { return reply(.failure(.unavailable)) }
      grantedTypes { reply($0.map { $0 as Any? }) }
    case "requestPermissions":
      guard HKHealthStore.isHealthDataAvailable() else { return reply(.failure(.unavailable)) }
      let names = args["types"] as? [String] ?? []
      requestPermissions(names) { reply($0.map { $0 as Any? }) }
    case "read":
      guard HKHealthStore.isHealthDataAvailable() else { return reply(.failure(.unavailable)) }
      guard let name = args["type"] as? String, let kind = healthKinds[name] else {
        return reply(.failure(.failed))
      }
      let sinceMs = (args["since_ms"] as? NSNumber)?.doubleValue ?? 0
      read(kind, anchor: args["anchor"] as? String, sinceMs: sinceMs) { reply($0.map { $0 as Any? }) }
    case "anchorSaved":
      // The deletions read up to this anchor's page are never read again: the food index forgets their samples.
      // Off the main thread: pruning rewrites the index's file.
      let anchor = args["anchor"] as? String
      DispatchQueue.global(qos: .utility).async {
        if let anchor { FoodIndex.shared.anchorSaved(anchor) }
        reply(.success(nil))
      }
    default:
      result(FlutterMethodNotImplemented)
    }
  }

  /// The types the user has been asked about. HealthKit never tells an app whether reading was allowed (a type the
  /// user turned down just reads as empty), so a type counts as granted once its permission sheet has been answered.
  private func grantedTypes(_ done: @escaping (Result<[String], HealthError>) -> Void) {
    let group = DispatchGroup()
    let lock = NSLock()
    var granted: [String] = []
    var failure: HealthError?
    for (name, kind) in healthKinds {
      group.enter()
      store.getRequestStatusForAuthorization(toShare: [], read: kind.readTypes) { status, error in
        lock.lock()
        if let error {
          failure = HealthError(error)
        } else if status == .unnecessary {
          granted.append(name)
        }
        lock.unlock()
        group.leave()
      }
    }
    group.notify(queue: .global()) {
      if let failure { return done(.failure(failure)) }
      done(.success(granted.sorted()))
    }
  }

  private func requestPermissions(_ names: [String], _ done: @escaping (Result<[String], HealthError>) -> Void) {
    let types = names.compactMap { healthKinds[$0] }.reduce(into: Set<HKObjectType>()) { $0.formUnion($1.readTypes) }
    if types.isEmpty { return grantedTypes(done) }
    // The answer only says the sheet was shown, not what was allowed; the granted set is read again.
    store.requestAuthorization(toShare: [], read: types) { _, error in
      if let error { return done(.failure(HealthError(error))) }
      self.grantedTypes(done)
    }
  }

  private func read(
    _ kind: HealthKind,
    anchor raw: String?,
    sinceMs: Double,
    _ done: @escaping (Result<[String: Any], HealthError>) -> Void
  ) {
    var anchor: HKQueryAnchor?
    var since: Double? = sinceMs
    if let raw {
      // A food anchor from before uncorrelated nutrient samples were read would skip the ones already there: the
      // window is read again instead.
      guard let state = Anchor.decode(raw), !kind.groupsNutrients || state.version >= 2 else {
        return done(.failure(.anchorExpired))
      }
      anchor = state.anchor
      since = state.since
    }
    let window = since.map {
      HKQuery.predicateForSamples(
        withStart: Date(timeIntervalSince1970: $0 / 1000), end: nil, options: .strictStartDate)
    }
    let query = HKAnchoredObjectQuery(
      queryDescriptors: kind.descriptors(within: window), anchor: anchor, limit: Self.pageSize
    ) { _, samples, deleted, next, error in
      if let error { return done(.failure(HealthError(error))) }
      guard let next, let encoded = Anchor(anchor: next, since: nil).encode() else {
        return done(.failure(.failed))
      }
      let samples = samples ?? []
      let deleted = deleted ?? []
      let hasMore = samples.count + deleted.count >= Self.pageSize
      // The first read keeps its window until it has paged through it.
      let nextAnchor = hasMore && since != nil ? Anchor(anchor: next, since: since).encode() ?? encoded : encoded
      let deletedIds = deleted.map { $0.uuid.uuidString }
      if !kind.groupsNutrients {
        return done(
          .success([
            "samples": samples.compactMap(toSample),
            "deleted_record_ids": deletedIds,
            "anchor": nextAnchor,
            "has_more": hasMore,
          ]))
      }
      self.foods(changed: samples.compactMap(nutrientPart), deleted: deletedIds) { foods in
        switch foods {
        case .failure(let error): done(.failure(error))
        case .success(let foods):
          FoodIndex.shared.read(deleted: deletedIds, anchor: nextAnchor)
          done(
            .success([
              "samples": samples.compactMap(toSample) + foods.samples,
              "deleted_record_ids": deletedIds + foods.deleted,
              "anchor": nextAnchor,
              "has_more": hasMore,
            ]))
        }
      }
    }
    store.execute(query)
  }

  /// The foods made of uncorrelated nutrient samples (`FoodGroups.swift`, in `PulseHealthCore`) that a page touched,
  /// each read again whole from HealthKit: its entry, or its record id to delete once no member is left.
  private func foods(
    changed: [NutrientPart],
    deleted ids: [String],
    _ done: @escaping (Result<(samples: [[String: Any]], deleted: [String]), HealthError>) -> Void
  ) {
    let index = FoodIndex.shared
    index.remember(changed.map { ($0.id, $0.key) })
    let keys = Set(changed.map(\.key)).union(index.keys(for: ids))
    if keys.isEmpty { return done(.success(([], []))) }
    // Each food's instant, give or take a millisecond; the parts are then matched to their food exactly.
    let instants = NSCompoundPredicate(
      orPredicateWithSubpredicates: keys.map {
        HKQuery.predicateForSamples(
          withStart: $0.start.addingTimeInterval(-0.001), end: $0.start.addingTimeInterval(0.001),
          options: .strictStartDate)
      })
    let descriptors = nutrients.map {
      HKQueryDescriptor(
        sampleType: HKQuantityType($0.type),
        predicate: NSCompoundPredicate(andPredicateWithSubpredicates: [
          HKQuery.predicateForObjectsWithNoCorrelation(), instants,
        ]))
    }
    let query = HKSampleQuery(queryDescriptors: descriptors, limit: HKObjectQueryNoLimit) { _, samples, error in
      if let error { return done(.failure(HealthError(error))) }
      let parts = (samples ?? []).compactMap(nutrientPart).filter { keys.contains($0.key) }
      index.remember(parts.map { ($0.id, $0.key) })
      var out: [[String: Any]] = []
      var gone: [String] = []
      for key in keys.sorted(by: { ($0.startMs, $0.origin) < ($1.startMs, $1.origin) }) {
        if let food = foodSample(key, parts) { out.append(food) } else { gone.append(key.recordId) }
      }
      done(.success((out, gone)))
    }
    store.execute(query)
  }

  private static let pageSize = 500
}

/// The channel's anchor: an archived `HKQueryAnchor`, and the first read's window while it is still paging.
private struct Anchor {
  /// 2 since food is also read from uncorrelated nutrient samples (`HealthKind.groupsNutrients`). An anchor without a
  /// version is 1.
  static let version = 2

  let anchor: HKQueryAnchor
  let since: Double?
  var version: Int = Anchor.version

  func encode() -> String? {
    guard let data = try? NSKeyedArchiver.archivedData(withRootObject: anchor, requiringSecureCoding: true) else {
      return nil
    }
    var json: [String: Any] = ["anchor": data.base64EncodedString(), "v": version]
    if let since { json["since"] = since }
    guard let out = try? JSONSerialization.data(withJSONObject: json) else { return nil }
    return String(data: out, encoding: .utf8)
  }

  /// Nil when the anchor can't be read back (written by another platform or version): read again without one.
  static func decode(_ raw: String) -> Anchor? {
    guard let json = try? JSONSerialization.jsonObject(with: Data(raw.utf8)) as? [String: Any],
      let base64 = json["anchor"] as? String,
      let data = Data(base64Encoded: base64),
      let anchor = try? NSKeyedUnarchiver.unarchivedObject(ofClass: HKQueryAnchor.self, from: data)
    else { return nil }
    return Anchor(
      anchor: anchor, since: (json["since"] as? NSNumber)?.doubleValue,
      version: (json["v"] as? NSNumber)?.intValue ?? 1)
  }
}

/// The channel's error codes (see `HealthStoreException`). HealthKit's own messages are never passed on.
private struct HealthError: Error {
  let code: String

  static let unavailable = HealthError(code: "unavailable")
  static let anchorExpired = HealthError(code: "anchor_expired")
  static let failed = HealthError(code: "failed")

  private init(code: String) { self.code = code }

  init(_ error: Error) {
    switch (error as? HKError)?.code {
    // The store is locked with the phone (protected data) or turned off on this device.
    case .errorDatabaseInaccessible, .errorHealthDataUnavailable, .errorHealthDataRestricted:
      code = "unavailable"
    case .errorAuthorizationDenied, .errorAuthorizationNotDetermined:
      code = "permission_denied"
    default:
      code = "failed"
    }
  }
}
