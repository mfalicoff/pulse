import Foundation
import HealthKit

/// The channel's anchor (see `lib/pulse_health.dart`): JSON holding `"anchor"`, the archived `HKQueryAnchor` in
/// base64, and `"v"`, its version, plus `"since"` (milliseconds since the epoch) while the first read is still paging
/// through the records that start from `since_ms`. After that, reads take everything added after the anchor, whatever
/// its date, so a back-dated record isn't missed.
public struct HealthAnchor {
  /// 2 since food is also read from uncorrelated nutrient samples (`HealthKind.groupsNutrients`). An anchor without a
  /// version is 1.
  public static let version = 2

  public let anchor: HKQueryAnchor
  public let since: Double?
  public let version: Int

  public init(anchor: HKQueryAnchor, since: Double?, version: Int = HealthAnchor.version) {
    self.anchor = anchor
    self.since = since
    self.version = version
  }

  public func encode() -> String? {
    guard let data = try? NSKeyedArchiver.archivedData(withRootObject: anchor, requiringSecureCoding: true) else {
      return nil
    }
    var json: [String: Any] = ["anchor": data.base64EncodedString(), "v": version]
    if let since { json["since"] = since }
    guard let out = try? JSONSerialization.data(withJSONObject: json) else { return nil }
    return String(data: out, encoding: .utf8)
  }

  /// Nil when the anchor can't be read back (written by another platform or version).
  public static func decode(_ raw: String) -> HealthAnchor? {
    guard let json = try? JSONSerialization.jsonObject(with: Data(raw.utf8)) as? [String: Any],
      let base64 = json["anchor"] as? String,
      let data = Data(base64Encoded: base64),
      let anchor = try? NSKeyedUnarchiver.unarchivedObject(ofClass: HKQueryAnchor.self, from: data)
    else { return nil }
    return HealthAnchor(
      anchor: anchor, since: (json["since"] as? NSNumber)?.doubleValue,
      version: (json["v"] as? NSNumber)?.intValue ?? 1)
  }

  /// Where a read of `kind` starts: after the saved anchor `raw`, within its window if it still has one, or on a first
  /// read (no anchor) from `sinceMs`. Nil when the saved anchor can't be used, so the channel answers `anchor_expired`
  /// and the app reads the window again: an anchor that can't be read back, or a food anchor from before uncorrelated
  /// nutrient samples were read, which would skip the ones already there.
  public static func start(from raw: String?, sinceMs: Double, for kind: HealthKind) -> (
    anchor: HKQueryAnchor?, since: Double?
  )? {
    guard let raw else { return (nil, sinceMs) }
    guard let saved = decode(raw), !kind.groupsNutrients || saved.version >= 2 else { return nil }
    return (saved.anchor, saved.since)
  }

  /// The anchor a page returns: after `next`, the query's anchor at the end of the page. A first read keeps its
  /// window until it has paged through it; once the last page is read the window is dropped.
  public static func page(after next: HKQueryAnchor, since: Double?, hasMore: Bool) -> String? {
    HealthAnchor(anchor: next, since: hasMore ? since : nil).encode()
  }
}
