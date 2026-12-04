// swift-tools-version:5.9
import PackageDescription

let package = Package(
    name: "Bandwise",
    platforms: [.macOS("15.0")],
    targets: [
        .target(name: "BandwiseCore"),
        .executableTarget(name: "Bandwise", dependencies: ["BandwiseCore"]),
        .executableTarget(name: "SelfTest", dependencies: ["BandwiseCore"]),
    ]
)
