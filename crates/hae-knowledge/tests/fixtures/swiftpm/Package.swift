// swift-tools-version:5.9
import PackageDescription

let wickVersion = "2.1.0"

let package = Package(
    name: "Lantern",
    platforms: [.macOS(.v13)],
    products: [
        .library(name: "LanternCore", targets: ["LanternCore"]),
        .executable(name: "lantern", targets: ["lantern"]),
    ],
    dependencies: [
        .package(url: "https://example.invalid/wick/swift-wick.git", from: "2.1.0"),
        .package(url: "https://example.invalid/\(wickVersion)/computed.git", from: "1.0.0"),
    ],
    targets: [
        .target(
            name: "LanternCore",
            dependencies: [.product(name: "Wick", package: "swift-wick")]
        ),
        .executableTarget(
            name: "lantern",
            dependencies: ["LanternCore"],
            path: "Tools/lantern"
        ),
        .testTarget(name: "LanternCoreTests", dependencies: ["LanternCore"]),
    ]
)
