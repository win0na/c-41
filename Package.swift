// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "c41",
    platforms: [
        .iOS("26.0"),
        .macOS("14.0"),
    ],
    products: [
        .library(name: "C41App", targets: ["C41App"]),
    ],
    targets: [
        .target(name: "C41Engine", exclude: ["Generated"]),
        .target(name: "C41UI", dependencies: ["C41Engine"]),
        .target(name: "C41App", dependencies: ["C41UI", "C41Engine"]),
        .testTarget(name: "C41EngineTests", dependencies: ["C41Engine"]),
    ],
    swiftLanguageModes: [.v6]
)
