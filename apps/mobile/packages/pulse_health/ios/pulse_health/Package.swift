// swift-tools-version: 5.9
// The swift-tools-version declares the minimum version of Swift required to build this package.

import PackageDescription

let package = Package(
    name: "pulse_health",
    platforms: [
        .iOS("15.0")
    ],
    products: [
        // Flutter requires SwiftPM product names without underscores; the target keeps the plugin's name.
        .library(name: "pulse-health", targets: ["pulse_health"])
    ],
    dependencies: [
        .package(name: "FlutterFramework", path: "../FlutterFramework"),
        // The logic that needs no Flutter, with its own tests (`swift test --package-path PulseHealthCore`).
        .package(path: "PulseHealthCore"),
    ],
    targets: [
        .target(
            name: "pulse_health",
            dependencies: [
                .product(name: "FlutterFramework", package: "FlutterFramework"),
                .product(name: "PulseHealthCore", package: "PulseHealthCore"),
                .product(name: "PulseHealthSamples", package: "PulseHealthCore"),
            ]
        )
    ]
)
