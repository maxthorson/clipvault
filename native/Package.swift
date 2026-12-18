// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "ClipvaultNative",
    platforms: [.macOS(.v15)],
    products: [.executable(name: "Clipvault", targets: ["ClipVaultApp"])],
    targets: [
        .executableTarget(name: "ClipVaultApp", swiftSettings: [.swiftLanguageMode(.v5)]),
        .testTarget(name: "ClipVaultAppTests", dependencies: ["ClipVaultApp"], swiftSettings: [.swiftLanguageMode(.v5)]),
    ]
)
