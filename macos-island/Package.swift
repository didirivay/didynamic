// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "DidynamicMacIsland",
    platforms: [
        .macOS(.v14)
    ],
    products: [
        .executable(name: "DidynamicMacIsland", targets: ["DidynamicMacIsland"])
    ],
    targets: [
        .executableTarget(
            name: "DidynamicMacIsland",
            path: "Sources/DidynamicMacIsland"
        ),
        .testTarget(
            name: "DidynamicMacIslandTests",
            dependencies: ["DidynamicMacIsland"],
            path: "Tests/DidynamicMacIslandTests"
        )
    ]
)
