// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "TaskdeckKit",
    platforms: [.macOS(.v15), .iOS(.v18)],
    products: [
        .library(name: "TaskdeckKit", targets: ["TaskdeckKit"]),
    ],
    dependencies: [
        .package(url: "https://github.com/apple/swift-openapi-generator", from: "1.7.0"),
        .package(url: "https://github.com/apple/swift-openapi-runtime", from: "1.8.0"),
        .package(url: "https://github.com/apple/swift-openapi-urlsession", from: "1.1.0"),
        .package(url: "https://github.com/apple/swift-http-types", from: "1.0.0"),
    ],
    targets: [
        // The HTTP client, generated at build time from `api/openapi.yaml`
        // (symlinked into the target), so it can't drift from the server.
        .target(
            name: "TaskdeckAPI",
            dependencies: [
                .product(name: "OpenAPIRuntime", package: "swift-openapi-runtime"),
                .product(name: "OpenAPIURLSession", package: "swift-openapi-urlsession"),
                .product(name: "HTTPTypes", package: "swift-http-types"),
            ],
            plugins: [.plugin(name: "OpenAPIGenerator", package: "swift-openapi-generator")]
        ),
        // Domain model, sync engine, local store and app state. The apps depend
        // only on this target; generated types stay behind `TaskdeckRemote`.
        .target(name: "TaskdeckKit", dependencies: ["TaskdeckAPI"]),
        .testTarget(name: "TaskdeckKitTests", dependencies: ["TaskdeckKit"]),
    ]
)
