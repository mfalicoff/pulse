// swift-tools-version: 5.9

import PackageDescription

// The pulse_health plugin's logic that needs no Flutter, so its tests run without the app; the plugin
// (`../Package.swift`) depends on both libraries.
//
// - PulseHealthCore: grouping uncorrelated nutrient samples into foods, their record ids and the food index. It needs
//   no HealthKit either.
// - PulseHealthSamples: HealthKit's samples mapped to the contract's `HealthSample`, the types read for each kind, and
//   the channel's anchor. Its tests build invented HealthKit samples, which needs no health store or permission.
//
// `swift test` runs both on the Mac; CI also runs them on an iPhone simulator with `xcodebuild test`.
let package = Package(
    name: "PulseHealthCore",
    platforms: [
        .iOS("15.0"),
        // HealthKit's sample classes and food correlations on macOS.
        .macOS("13.0"),
    ],
    products: [
        .library(name: "PulseHealthCore", targets: ["PulseHealthCore"]),
        .library(name: "PulseHealthSamples", targets: ["PulseHealthSamples"]),
    ],
    targets: [
        .target(name: "PulseHealthCore"),
        .target(name: "PulseHealthSamples", dependencies: ["PulseHealthCore"]),
        .testTarget(name: "PulseHealthCoreTests", dependencies: ["PulseHealthCore"]),
        .testTarget(name: "PulseHealthSamplesTests", dependencies: ["PulseHealthSamples", "PulseHealthCore"]),
    ]
)
