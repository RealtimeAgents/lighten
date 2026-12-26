// swift-tools-version: 5.9
import PackageDescription

// One target per part of the shell. The libraries are products so that the tests, which live in a
// package of their own beside this repository, can depend on them.
// The app's program is none of the products: SwiftPM makes it by itself here, and in a package that depends on
// this one and has a program of the same name (scripts/bundle.sh, RA_PACKAGE) it would be taken for that.
let package = Package(
    name: "RealtimeAgent",
    platforms: [.macOS(.v13)],
    products: [
        .library(name: "ShellProtocol", targets: ["ShellProtocol"]),
        .library(name: "Capture", targets: ["Capture"]),
        .library(name: "Input", targets: ["Input"]),
        .library(name: "Overlay", targets: ["Overlay"]),
        .library(name: "Voice", targets: ["Voice"]),
        .library(name: "Live", targets: ["Live"]),
        .library(name: "Shell", targets: ["Shell"]),
        .library(name: "RustParts", targets: ["RustParts"]),
        .library(name: "App", targets: ["App"]),
    ],
    dependencies: [
        // WhisperKit, which runs the `whisper` voice engine's model. An exact version: the one
        // that was built and run with the app.
        .package(url: "https://github.com/argmaxinc/argmax-oss-swift.git", exact: "1.1.1"),
        // What the iPhone app and this one share: their messages and the connection.
        .package(path: "../common/realtime-agent-link"),
    ],
    targets: [
        .target(name: "ShellProtocol", path: "Sources/ShellProtocol"),
        .target(name: "Capture", path: "Sources/Capture"),
        .target(name: "Input", dependencies: ["ShellProtocol"], path: "Sources/Input"),
        .target(name: "Overlay", dependencies: ["ShellProtocol"], path: "Sources/Overlay"),
        .target(
            name: "Voice", dependencies: ["ShellProtocol", .product(name: "WhisperKit", package: "argmax-oss-swift")],
            path: "Sources/Voice",
            // What speech models write over silence, and what leads them to a script: data that is never
            // missing.
            resources: [.embedInCode("invented-text.json"), .embedInCode("prompt-heads.json")]),
        // Live mode's audio and its controller; `Voice` gives it the microphone's sample converter.
        .target(name: "Live", dependencies: ["ShellProtocol", "Voice"], path: "Sources/Live"),
        // Everything that joins the parts and needs no Rust library, so the tests can build it.
        .target(
            name: "Shell",
            dependencies: [
                "ShellProtocol", "Capture", "Input", "Overlay", "Voice", "Live",
                .product(name: "AgentLink", package: "realtime-agent-link"),
                .product(name: "AgentLinkSystem", package: "realtime-agent-link"),
            ],
            path: "Sources/Shell",
            // The apps the shell goes by: data that is never missing.
            resources: [.embedInCode("password-managers.json")]),
        // The header of the Rust library (realtime-agent-core/crates/embed), as a module.
        .systemLibrary(name: "CRaEmbed", path: "Sources/CRaEmbed"),
        // What the shell asks of the library by a protocol of its own. Whatever is built of it has to link
        // the library.
        .target(
            name: "RustParts", dependencies: ["ShellProtocol", "Live", "Overlay", "Shell", "Voice", "CRaEmbed"], path: "Sources/RustParts"),
        // The app itself. Whatever program starts it is linked with all it needs from here.
        .target(
            name: "App",
            dependencies: [
                "ShellProtocol", "Capture", "Input", "Overlay", "Voice", "Live", "Shell", "CRaEmbed", "RustParts",
            ],
            path: "Sources/App",
            linkerSettings: [
                // `scripts/bundle.sh` builds the library there before it builds this package, and
                // says where when it is for another kind of Mac.
                .unsafeFlags([
                    "-L\(Context.packageDirectory)/../realtime-agent-core/\(Context.environment["RA_EMBED_LIB"] ?? "target/release")"
                ]),
                .linkedLibrary("ra_library"),
                // What the Rust library's network and TLS code needs from the system.
                .linkedFramework("SystemConfiguration"),
                .linkedFramework("Security"),
                .linkedFramework("CoreFoundation"),
                // What transcribe.cpp in it needs: its manifest's `system_libs` and `frameworks`
                // (lib/transcribe-link.json of the transcribe-cpp-sys build).
                .linkedLibrary("c++"),
                .linkedFramework("Accelerate"),
                .linkedFramework("Foundation"),
                .linkedFramework("Metal"),
                .linkedFramework("MetalKit"),
            ]
        ),
        .executableTarget(name: "RealtimeAgent", dependencies: ["App"], path: "Sources/RealtimeAgent"),
    ]
)
