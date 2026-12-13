// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "C41",
    platforms: [
        .iOS("26.0"),
        .macOS("14.0"),
    ],
    products: [
        .library(name: "C41App", targets: ["C41App"]),
    ],
    dependencies: [
        .package(url: "https://github.com/groue/GRDB.swift.git", from: "7.0.0"),
    ],
    targets: [
        .target(name: "C41Engine", exclude: ["Generated"]),
        .target(
            name: "C41Library",
            dependencies: [.product(name: "GRDB", package: "GRDB.swift")]
        ),
        .target(name: "C41UI", dependencies: ["C41Engine", "C41Library"]),
        .target(name: "C41App", dependencies: ["C41UI", "C41Engine"]),
        .testTarget(name: "C41EngineTests", dependencies: ["C41Engine"]),
        .testTarget(name: "C41LibraryTests", dependencies: ["C41Library"]),
    ],
    swiftLanguageModes: [.v6]
)
