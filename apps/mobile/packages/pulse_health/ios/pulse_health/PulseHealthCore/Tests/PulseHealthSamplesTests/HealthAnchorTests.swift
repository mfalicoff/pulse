import Foundation
import HealthKit
import Testing

@testable import PulseHealthSamples

// Invented anchors and instants only.

/// 2026-01-01T00:00:00Z.
private let sinceMs = 1_767_225_600_000.0

private func json(_ raw: String?) -> [String: Any]? {
  raw.flatMap { try? JSONSerialization.jsonObject(with: Data($0.utf8)) as? [String: Any] }
}

/// An anchor as an older app wrote it: the archived anchor, and the other keys given.
private func raw(_ anchor: HKQueryAnchor, _ extra: [String: Any] = [:]) -> String {
  let data = try! NSKeyedArchiver.archivedData(withRootObject: anchor, requiringSecureCoding: true)
  var out = extra
  out["anchor"] = data.base64EncodedString()
  return String(data: try! JSONSerialization.data(withJSONObject: out), encoding: .utf8)!
}

@Suite struct HealthAnchorEncodingTests {
  @Test func roundTripsTheAnchorAndItsVersion() throws {
    let anchor = HKQueryAnchor(fromValue: 42)
    let encoded = try #require(HealthAnchor(anchor: anchor, since: nil).encode())
    let decoded = try #require(HealthAnchor.decode(encoded))
    #expect(decoded.anchor == anchor)
    #expect(decoded.since == nil)
    #expect(decoded.version == HealthAnchor.version)
  }

  @Test func roundTripsTheWindow() throws {
    let encoded = try #require(HealthAnchor(anchor: HKQueryAnchor(fromValue: 7), since: sinceMs).encode())
    #expect(try #require(HealthAnchor.decode(encoded)).since == sinceMs)
  }

  @Test func writesTheEnvelopeTheAppStores() throws {
    let windowed = try #require(json(HealthAnchor(anchor: HKQueryAnchor(fromValue: 1), since: sinceMs).encode()))
    #expect(Set(windowed.keys) == ["anchor", "v", "since"])
    #expect((windowed["v"] as? NSNumber)?.intValue == 2)
    #expect((windowed["since"] as? NSNumber)?.doubleValue == sinceMs)
    #expect(windowed["anchor"] is String)

    // Past the window, the anchor has no "since".
    let after = try #require(json(HealthAnchor(anchor: HKQueryAnchor(fromValue: 1), since: nil).encode()))
    #expect(Set(after.keys) == ["anchor", "v"])
  }

  @Test func versionIsPinned() {
    // Raising it makes every saved food anchor read its window again; lowering it would skip food.
    #expect(HealthAnchor.version == 2)
  }

  @Test func anchorWithoutVersionIsVersionOne() throws {
    let anchor = HKQueryAnchor(fromValue: 9)
    let decoded = try #require(HealthAnchor.decode(raw(anchor)))
    #expect(decoded.version == 1)
    #expect(decoded.anchor == anchor)
    #expect(decoded.since == nil)
  }

  @Test(arguments: [
    "",
    "not json",
    "[]",
    "{}",
    #"{"anchor": 12}"#,
    #"{"anchor": "not base64!"}"#,
    // Base64 of bytes that aren't an archived anchor.
    #"{"anchor": "aGVsbG8="}"#,
    // Another platform's anchor: Health Connect's changes token.
    #"{"token": "changes-token", "since": 1767225600000}"#,
  ])
  func unreadableAnchorIsNil(_ raw: String) {
    #expect(HealthAnchor.decode(raw) == nil)
  }

  @Test func otherArchivedClassIsNil() throws {
    let data = try NSKeyedArchiver.archivedData(withRootObject: NSString("an anchor"), requiringSecureCoding: true)
    let json = try JSONSerialization.data(withJSONObject: ["anchor": data.base64EncodedString()])
    #expect(HealthAnchor.decode(String(decoding: json, as: UTF8.self)) == nil)
  }
}

@Suite struct HealthAnchorStartTests {
  private let nutrition = healthKinds["nutrition"]!
  private let weight = healthKinds["weight"]!

  @Test func firstReadStartsFromTheWindow() throws {
    let start = try #require(HealthAnchor.start(from: nil, sinceMs: sinceMs, for: weight))
    #expect(start.anchor == nil)
    #expect(start.since == sinceMs)
  }

  @Test func savedAnchorResumesWithItsWindow() throws {
    let anchor = HKQueryAnchor(fromValue: 3)
    let saved = HealthAnchor(anchor: anchor, since: sinceMs).encode()
    let start = try #require(HealthAnchor.start(from: saved, sinceMs: 0, for: nutrition))
    #expect(start.anchor == anchor)
    #expect(start.since == sinceMs)
  }

  @Test func savedAnchorPastItsWindowReadsEverythingAfterIt() throws {
    // A back-dated record added later still comes: no window, whatever since_ms the app passes.
    let saved = HealthAnchor(anchor: HKQueryAnchor(fromValue: 3), since: nil).encode()
    let start = try #require(HealthAnchor.start(from: saved, sinceMs: sinceMs, for: weight))
    #expect(start.since == nil)
  }

  @Test func oldFoodAnchorIsReadAgain() {
    // From before uncorrelated nutrient samples were read: resuming would skip the ones already in HealthKit.
    #expect(HealthAnchor.start(from: raw(HKQueryAnchor(fromValue: 3)), sinceMs: sinceMs, for: nutrition) == nil)
    let versionOne = raw(HKQueryAnchor(fromValue: 3), ["v": 1])
    #expect(HealthAnchor.start(from: versionOne, sinceMs: sinceMs, for: nutrition) == nil)
  }

  @Test(arguments: ["weight", "body_fat", "steps", "sleep", "menstruation_flow", "workout"])
  func oldAnchorOfAnotherKindResumes(_ name: String) throws {
    let anchor = HKQueryAnchor(fromValue: 3)
    let start = try #require(HealthAnchor.start(from: raw(anchor), sinceMs: sinceMs, for: healthKinds[name]!))
    #expect(start.anchor == anchor)
  }

  @Test func unreadableAnchorIsReadAgain() {
    #expect(HealthAnchor.start(from: "not json", sinceMs: sinceMs, for: weight) == nil)
    #expect(HealthAnchor.start(from: #"{"token": "changes-token"}"#, sinceMs: sinceMs, for: nutrition) == nil)
  }
}

@Suite struct HealthAnchorPageTests {
  /// The anchor returned after a page that ended at anchor 5, read back.
  private func page(since: Double?, hasMore: Bool) throws -> HealthAnchor {
    let raw = try #require(HealthAnchor.page(after: HKQueryAnchor(fromValue: 5), since: since, hasMore: hasMore))
    return try #require(HealthAnchor.decode(raw))
  }

  @Test func firstReadKeepsItsWindowWhileThereIsMore() throws {
    let page = try page(since: sinceMs, hasMore: true)
    #expect(page.anchor == HKQueryAnchor(fromValue: 5))
    #expect(page.since == sinceMs)
    #expect(page.version == HealthAnchor.version)
  }

  @Test func lastPageDropsTheWindow() throws {
    let page = try page(since: sinceMs, hasMore: false)
    #expect(page.since == nil)
  }

  @Test(arguments: [true, false])
  func readPastTheWindowStaysWithoutOne(_ hasMore: Bool) throws {
    let page = try page(since: nil, hasMore: hasMore)
    #expect(page.since == nil)
  }

  @Test func everyPageIsSavedAtTheCurrentVersion() throws {
    // A version 1 anchor of another kind resumes, and the page it reads is saved at the current version, which a food
    // read accepts.
    let saved = raw(HKQueryAnchor(fromValue: 3))
    let start = try #require(HealthAnchor.start(from: saved, sinceMs: 0, for: healthKinds["steps"]!))
    let page = try #require(HealthAnchor.page(after: HKQueryAnchor(fromValue: 4), since: start.since, hasMore: false))
    let next = try #require(HealthAnchor.start(from: page, sinceMs: 0, for: healthKinds["nutrition"]!))
    #expect(next.anchor == HKQueryAnchor(fromValue: 4))
  }
}
