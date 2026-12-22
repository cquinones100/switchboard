// swift-tools-version:5.10
import PackageDescription

// The macOS app, assembled into Switchboard.app by build.sh: what it does
// (SwitchboardKit, which the tests reach) apart from what it draws
// (Switchboard, the program).
let package = Package(
    name: "Switchboard",
    platforms: [.macOS(.v14)],
    targets: [
        .target(name: "SwitchboardKit"),
        .executableTarget(name: "Switchboard", dependencies: ["SwitchboardKit"]),
        .testTarget(name: "SwitchboardKitTests", dependencies: ["SwitchboardKit"]),
        .testTarget(name: "SwitchboardTests", dependencies: ["Switchboard"]),
    ]
)
