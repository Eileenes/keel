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
        .executableTarget(
            name: "KeelApp",
            dependencies: [
                "KeelCore",
                .product(name: "GhosttyTerminal", package: "libghostty-spm"),
                .product(name: "SwiftTerm", package: "SwiftTerm"),
            ],
            path: "Sources/KeelApp",
            swiftSettings: [
                .swiftLanguageMode(.v6)
            ]
        ),
        .testTarget(
            name: "KeelAppTests",
            dependencies: ["KeelCore"],
            path: "Tests/KeelAppTests",
            swiftSettings: [
                .swiftLanguageMode(.v6)
            ]
        ),
    ]
)
