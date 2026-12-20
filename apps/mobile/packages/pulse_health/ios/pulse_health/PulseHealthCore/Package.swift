// swift-tools-version: 5.9

import PackageDescription

// The pulse_health plugin's pure logic: grouping uncorrelated nutrient samples into foods, their record ids and the
// food index. It needs neither HealthKit nor Flutter, so its tests run on the Mac itself with `swift test`; the plugin
// (`../Package.swift`) depends on it.
let package = Package(
    name: "PulseHealthCore",
    platforms: [
        .iOS("15.0"),
        .macOS("12.0"),
    ],
    products: [
        .library(name: "PulseHealthCore", targets: ["PulseHealthCore"])
    ],
    targets: [
        .target(name: "PulseHealthCore"),
        .testTarget(name: "PulseHealthCoreTests", dependencies: ["PulseHealthCore"]),
    ]
)
