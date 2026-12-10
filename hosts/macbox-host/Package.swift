// swift-tools-version: 6.0
// macbox-host: daemon giving macbox sessions macOS VMs (Virtualization.framework) and
// UI control (Accessibility / CGEvent / ScreenCaptureKit) over an authenticated HTTP API.
// Zero third-party dependencies by design: only Apple frameworks are used.
import PackageDescription

let appleFrameworks: [LinkerSetting] = [
    .linkedFramework("Virtualization"),
    .linkedFramework("ApplicationServices"),
    .linkedFramework("AppKit"),
    .linkedFramework("CoreGraphics"),
    .linkedFramework("ImageIO"),
    .linkedFramework("ScreenCaptureKit"),
    .linkedFramework("Network"),
]

let package = Package(
    name: "macbox-host",
    platforms: [.macOS(.v14)],
    products: [
        .executable(name: "macbox-host", targets: ["macbox-host"]),
        .library(name: "MacboxHostCore", targets: ["MacboxHostCore"]),
    ],
    targets: [
        .target(
            name: "MacboxHostCore",
            linkerSettings: appleFrameworks
        ),
        .executableTarget(
            name: "macbox-host",
            dependencies: ["MacboxHostCore"]
        ),
        .testTarget(
            name: "MacboxHostCoreTests",
            dependencies: ["MacboxHostCore"]
        ),
    ]
)
