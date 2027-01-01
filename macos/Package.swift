// swift-tools-version: 5.9
import Foundation
import PackageDescription

let packageDir = URL(fileURLWithPath: #filePath).deletingLastPathComponent().path
let libsDir = "\(packageDir)/Libs"

let package = Package(
    name: "WeatherScene",
    platforms: [
        .macOS(.v13),
    ],
    products: [
        .executable(name: "WeatherScene", targets: ["FrostveilApp"]),
    ],
    targets: [
        .target(
            name: "CFrostveil",
            path: "Sources/CFrostveil",
            publicHeadersPath: "include"
        ),
        .executableTarget(
            name: "FrostveilApp",
            dependencies: ["CFrostveil"],
            path: "Sources/FrostveilApp",
            resources: [
                .copy("Shaders.metal"),
            ],
            linkerSettings: [
                .unsafeFlags(["-L", libsDir]),
                .linkedLibrary("frostveil_ffi"),
                .linkedFramework("AppKit"),
                .linkedFramework("CoreGraphics"),
                .linkedFramework("Metal"),
                .linkedFramework("MetalKit"),
                .linkedFramework("QuartzCore"),
            ]
        ),
    ]
)
