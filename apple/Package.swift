// swift-tools-version: 6.0
import Foundation
import PackageDescription

let repoRoot = URL(fileURLWithPath: #filePath)
    .deletingLastPathComponent()
    .deletingLastPathComponent()
let ffiArchivePath = repoRoot
    .appendingPathComponent("target/release/libqb_ffi.a")
    .path

let package = Package(
    name: "QryBaseApple",
    platforms: [
        .macOS(.v14),
        .iOS(.v18),
    ],
    products: [
        .library(name: "QryBaseKit", targets: ["QryBaseKit"]),
        .executable(name: "QryBaseMac", targets: ["QryBaseMac"]),
        .library(name: "QryBaseMobile", targets: ["QryBaseMobile"]),
    ],
    targets: [
        .target(
            name: "CQryBaseFFI",
            publicHeadersPath: "include",
            linkerSettings: [
                .unsafeFlags([ffiArchivePath]),
                .linkedLibrary("z"),
                .linkedFramework("Security"),
                .linkedFramework("SystemConfiguration"),
            ]
        ),
        .target(
            name: "QryBaseKit",
            dependencies: ["CQryBaseFFI"]
        ),
        .executableTarget(
            name: "QryBaseMac",
            dependencies: ["QryBaseKit"]
        ),
        .target(
            name: "QryBaseMobile",
            dependencies: ["QryBaseKit"]
        ),
        .testTarget(
            name: "QryBaseKitTests",
            dependencies: ["QryBaseKit"]
        ),
    ]
)
