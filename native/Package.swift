// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "ClipVaultNative",
    platforms: [.macOS(.v15)],
    products: [.executable(name: "ClipVault", targets: ["ClipVaultApp"])],
    targets: [
        .executableTarget(name: "ClipVaultApp", swiftSettings: [.swiftLanguageMode(.v5)]),
        .testTarget(name: "ClipVaultAppTests", dependencies: ["ClipVaultApp"], swiftSettings: [.swiftLanguageMode(.v5)]),
    ]
)
