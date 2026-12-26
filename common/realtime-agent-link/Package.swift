// swift-tools-version: 5.9
import PackageDescription

// What the Mac app and the iPhone app share: how they talk. `AgentLink` needs Foundation alone, so
// it is built and tested on any system; `AgentLinkSystem` is the part that uses Apple's own TLS,
// Bonjour and video.
let package = Package(
    name: "AgentLink",
    platforms: [.macOS(.v13), .iOS(.v17)],
    products: [.library(name: "AgentLink", targets: ["AgentLink"])],
    targets: [.target(name: "AgentLink", path: "Sources/AgentLink")]
)

#if os(macOS)
    package.products.append(.library(name: "AgentLinkSystem", targets: ["AgentLinkSystem"]))
    package.targets += [
        .target(name: "CSecIdentity", path: "Sources/CSecIdentity"),
        .target(name: "AgentLinkSystem", dependencies: ["AgentLink", "CSecIdentity"], path: "Sources/AgentLinkSystem"),
    ]
#endif
