// swift-tools-version: 6.0

import PackageDescription

// A SwiftPM *executable* package: macbox detects it as the SwiftPmMacos project kind
// (no xtool.yml, an executable product) and builds it with
// `swift build --swift-sdk arm64-apple-macosx` against xtool's darwin SDK, then wraps the
// binary into HelloMac.app.
let package = Package(
    name: "HelloMac",
    platforms: [
        .macOS(.v13),
    ],
    products: [
        .executable(name: "HelloMac", targets: ["HelloMac"]),
    ],
    targets: [
        .executableTarget(name: "HelloMac"),
    ]
)
