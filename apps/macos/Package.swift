// swift-tools-version: 6.2
// Keel macOS 原生混合桌面壳 Swift Package 定义

import PackageDescription

let package = Package(
    name: "Keel",
    platforms: [
        .macOS(.v14)
    ],
    products: [
        // 可独立单元测试的核心协议、IPC、守护进程拉起与 Web Scheme 处理库
        .library(
            name: "KeelCore",
            targets: ["KeelCore"]
        ),
        // 模型中立的 macOS 原生桌面执行臂模块（Set-of-Mark + 变化门控 + 安全护栏）
        .library(
            name: "KeelDive",
            targets: ["KeelDive"]
        ),
        // 原生 AppKit 混合桌面壳可执行程序
        .executable(
            name: "KeelApp",
            targets: ["KeelApp"]
        ),
    ],
    dependencies: [
        .package(url: "https://github.com/Lakr233/libghostty-spm.git", from: "2.2.2026122402"),
        .package(url: "https://github.com/migueldeicaza/SwiftTerm.git", from: "1.99.8"),
    ],
    targets: [
        .target(
            name: "KeelCore",
            dependencies: [],
            path: "Sources/KeelCore",
            swiftSettings: [
                .swiftLanguageMode(.v6)
            ]
        ),
        .target(
            name: "KeelDive",
            dependencies: ["KeelCore"],
            path: "Sources/KeelDive",
            swiftSettings: [
                .swiftLanguageMode(.v6)
            ],
            linkerSettings: [
                .linkedFramework("AppKit"),
                .linkedFramework("ApplicationServices"),
                .linkedFramework("CoreGraphics"),
                .linkedFramework("ScreenCaptureKit"),
                .linkedFramework("Carbon"),
            ]
        ),
        .executableTarget(
            name: "KeelApp",
            dependencies: [
                "KeelCore",
                "KeelDive",
                .product(name: "GhosttyTerminal", package: "libghostty-spm"),
                .product(name: "SwiftTerm", package: "SwiftTerm"),
            ],
            path: "Sources/KeelApp",
            swiftSettings: [
                .swiftLanguageMode(.v6)
            ],
            linkerSettings: [
                .linkedFramework("Speech"),
                .linkedFramework("AVFoundation"),
                .linkedFramework("Carbon"),
            ]
        ),
        .testTarget(
            name: "KeelAppTests",
            dependencies: ["KeelCore", "KeelDive"],
            path: "Tests/KeelAppTests",
            swiftSettings: [
                .swiftLanguageMode(.v6)
            ]
        ),
    ]
)
