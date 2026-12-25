// swift-tools-version: 5.9
import PackageDescription

let package = Package(
    name: "Retrace",
    platforms: [
        .iOS(.v13),
        .macOS(.v13),
    ],
    products: [
        .library(
            name: "Retrace",
            targets: ["Retrace"]
        ),
    ],
    targets: [
        .binaryTarget(
            name: "RetraceFFI",
            path: "Frameworks/RetraceFFI.xcframework"
        ),
        .target(
            name: "Retrace",
            dependencies: ["RetraceFFI"],
            resources: [
                .copy("PrivacyInfo.xcprivacy"),
            ],
            linkerSettings: [
                .linkedLibrary("c++"),
            ]
        ),
        .testTarget(
            name: "RetraceTests",
            dependencies: ["Retrace"]
        ),
    ]
)
