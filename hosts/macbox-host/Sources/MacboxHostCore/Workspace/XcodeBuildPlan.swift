import Foundation

/// `POST /v1/workspaces/:id/build` body. Every field is typed and validated; no raw
/// xcodebuild arguments are accepted from clients.
public struct BuildRequest: Codable, Sendable, Equatable {
    public struct AuthenticationKey: Codable, Sendable, Equatable {
        /// Absolute path **on the host** to an App Store Connect API key (`AuthKey_XXXX.p8`).
        public var path: String
        public var keyId: String
        public var issuerId: String
    }

    /// `archive` (default): `xcodebuild archive` + `-exportArchive`. `build`: plain build
    /// (e.g. for the iOS Simulator) whose `.app` products become artifacts.
    public var action: String?
    /// Relative path inside the workspace to a `.xcodeproj`. Exactly one of project/workspace.
    public var project: String?
    /// Relative path inside the workspace to a `.xcworkspace`.
    public var workspace: String?
    public var scheme: String
    public var configuration: String?
    /// `ios` (default) or `macos`.
    public var platform: String?
    /// `build` action only: `true` builds for the iOS Simulator (default for ios).
    public var simulator: Bool?
    /// app-store | ad-hoc | development | enterprise | developer-id | mac-application
    /// (or the Xcode 15.3+ names app-store-connect | release-testing | debugging).
    public var exportMethod: String?
    public var teamId: String?
    /// `automatic` or `manual`.
    public var signingStyle: String?
    public var allowProvisioningUpdates: Bool?
    public var authenticationKey: AuthenticationKey?
    /// Manual signing: bundle id → provisioning profile name or UUID.
    public var provisioningProfiles: [String: String]?
    /// `KEY=VALUE` build settings appended to the archive/build command.
    public var buildSettings: [String: String]?
    public var uploadSymbols: Bool?
    /// Whole-job deadline, 60…14400 s (default 3600).
    public var timeoutSeconds: Int?

    public init(scheme: String) {
        self.scheme = scheme
    }
}

/// A fully validated build, turned into argv lists and an exportOptions.plist.
public struct XcodeBuildPlan: Sendable, Equatable {
    public enum Action: String, Sendable { case archive, build }

    public struct Command: Sendable, Equatable {
        public var phase: String
        public var executable: String
        public var arguments: [String]
    }

    public var action: Action
    public var configuration: String
    public var platform: String
    public var simulator: Bool
    public var exportMethod: String?
    public var commands: [Command]
    /// exportOptions.plist contents (archive only).
    public var exportOptions: [String: AnyHashableSendable]?
    public var archivePath: URL?
    public var exportPath: URL?
    public var exportOptionsPath: URL?
    public var productsPath: URL
    public var timeout: Duration

    public static let xcrun = "/usr/bin/xcrun"
    public static let userMethods = ["app-store", "ad-hoc", "development", "enterprise", "developer-id",
                                     "mac-application", "app-store-connect", "release-testing", "debugging", "validation",
                                     "package"]

    /// Maps a user-facing method to the exportOptions.plist value for the given Xcode.
    /// Xcode 15.3 renamed app-store → app-store-connect, ad-hoc → release-testing and
    /// development → debugging (old names deprecated). Source: third-party reports and
    /// Apple forum posts (see docs/RELEASE.md); not verified here because no Xcode is
    /// installed on the machine this was written on.
    public static func plistMethod(_ method: String, xcodeVersion: (Int, Int)?) -> String {
        let modern = xcodeVersion.map { $0.0 > 15 || ($0.0 == 15 && $0.1 >= 3) } ?? true
        let toModern = ["app-store": "app-store-connect", "ad-hoc": "release-testing", "development": "debugging"]
        let toLegacy = Dictionary(uniqueKeysWithValues: toModern.map { ($0.value, $0.key) })
        return modern ? (toModern[method] ?? method) : (toLegacy[method] ?? method)
    }

    /// `Xcode 16.2\nBuild version 16C5032a` → (16, 2).
    public static func parseXcodeVersion(_ s: String) -> (Int, Int)? {
        for line in s.split(whereSeparator: \.isNewline) where line.hasPrefix("Xcode ") {
            let nums = line.dropFirst(6).split(separator: ".").compactMap { Int($0.prefix { $0.isNumber }) }
            if let major = nums.first { return (major, nums.count > 1 ? nums[1] : 0) }
        }
        return nil
    }

    static func bad(_ m: String) -> APIError { .badRequest(m) }

    /// A safe single argv value: no leading `-`, no control characters, bounded length.
    static func checkValue(_ name: String, _ v: String, max: Int = 256) throws {
        guard !v.isEmpty, v.utf8.count <= max else { throw bad("\(name) must be 1-\(max) bytes") }
        guard !v.hasPrefix("-") else { throw bad("\(name) must not start with '-'") }
        guard !v.unicodeScalars.contains(where: { $0.properties.generalCategory == .control }) else {
            throw bad("\(name) contains control characters")
        }
    }

    static func isSettingKey(_ k: String) -> Bool {
        guard let f = k.unicodeScalars.first, (1...128).contains(k.count) else { return false }
        return (f == "_" || ("A"..."Z").contains(f))
            && k.unicodeScalars.allSatisfy { $0 == "_" || ("A"..."Z").contains($0) || ("0"..."9").contains($0) }
    }

    /// Validates `req` and builds the plan. `srcRoot` is the workspace's (symlink-resolved)
    /// source directory; `jobDir` receives archive/export output; `derivedData` is shared
    /// across a workspace's jobs so incremental builds stay fast.
    public static func make(_ req: BuildRequest, srcRoot: URL, jobDir: URL, derivedData: URL,
                            xcodeVersion: (Int, Int)?) throws -> XcodeBuildPlan {
        guard let action = Action(rawValue: req.action ?? "archive") else { throw bad("action must be archive or build") }
        let platform = req.platform ?? "ios"
        guard ["ios", "macos"].contains(platform) else { throw bad("platform must be ios or macos") }
        try checkValue("scheme", req.scheme)
        let configuration = req.configuration ?? (action == .archive ? "Release" : "Debug")
        try checkValue("configuration", configuration)

        // Project / workspace: exactly one, relative, inside the workspace, a real directory.
        let container: [String]
        switch (req.project, req.workspace) {
        case (let p?, nil):
            guard p.hasSuffix(".xcodeproj") else { throw bad("project must end with .xcodeproj") }
            container = ["-project", try checkContainer(p, srcRoot)]
        case (nil, let w?):
            guard w.hasSuffix(".xcworkspace") else { throw bad("workspace must end with .xcworkspace") }
            container = ["-workspace", try checkContainer(w, srcRoot)]
        default:
            throw bad("exactly one of project or workspace is required")
        }

        var signing: [String] = []
        if let t = req.teamId {
            guard t.count == 10, t.allSatisfy({ $0.isASCII && ($0.isUppercase || $0.isNumber) }) else {
                throw bad("team_id must be 10 upper-case letters or digits")
            }
            signing.append("DEVELOPMENT_TEAM=\(t)")
        }
        if let s = req.signingStyle {
            guard s == "automatic" || s == "manual" else { throw bad("signing_style must be automatic or manual") }
            signing.append("CODE_SIGN_STYLE=\(s == "automatic" ? "Automatic" : "Manual")")
        }
        var settings: [String] = []
        let bs = req.buildSettings ?? [:]
        guard bs.count <= 64 else { throw bad("at most 64 build_settings") }
        for k in bs.keys.sorted() {
            guard isSettingKey(k) else { throw bad("invalid build setting name \(k)") }
            let v = bs[k]!
            guard v.utf8.count <= 1024, !v.unicodeScalars.contains(where: { $0.properties.generalCategory == .control }) else {
                throw bad("invalid value for build setting \(k)")
            }
            settings.append("\(k)=\(v)")
        }

        var auth: [String] = []
        if req.allowProvisioningUpdates == true { auth.append("-allowProvisioningUpdates") }
        if let k = req.authenticationKey {
            guard k.path.hasPrefix("/"), k.path.hasSuffix(".p8"), !k.path.contains("/../"),
                  FileManager.default.fileExists(atPath: k.path) else {
                throw bad("authentication_key.path must be an absolute path to an existing .p8 file on the host")
            }
            try checkValue("authentication_key.key_id", k.keyId, max: 64)
            try checkValue("authentication_key.issuer_id", k.issuerId, max: 64)
            auth += ["-authenticationKeyPath", k.path, "-authenticationKeyID", k.keyId,
                     "-authenticationKeyIssuerID", k.issuerId]
        }

        let timeout = req.timeoutSeconds ?? 3600
        guard (60...14400).contains(timeout) else { throw bad("timeout_seconds must be 60...14400") }

        let simulator = action == .build && platform == "ios" && (req.simulator ?? true)
        let destination: String
        switch (platform, simulator) {
        case ("ios", true): destination = "generic/platform=iOS Simulator"
        case ("ios", false): destination = "generic/platform=iOS"
        default: destination = "generic/platform=macOS"
        }
        let common = container + ["-scheme", req.scheme, "-configuration", configuration,
                                  "-destination", destination, "-derivedDataPath", derivedData.path]
        let productsDir = derivedData.appendingPathComponent("Build/Products")
            .appendingPathComponent(platform == "macos" ? configuration : "\(configuration)-\(simulator ? "iphonesimulator" : "iphoneos")")

        switch action {
        case .build:
            let cmd = Command(phase: "build", executable: xcrun,
                              arguments: ["xcodebuild"] + common + auth + signing + settings + ["build"])
            return XcodeBuildPlan(action: .build, configuration: configuration, platform: platform, simulator: simulator,
                                  exportMethod: nil, commands: [cmd], exportOptions: nil, archivePath: nil,
                                  exportPath: nil, exportOptionsPath: nil, productsPath: productsDir,
                                  timeout: .seconds(timeout))
        case .archive:
            let method = req.exportMethod ?? (platform == "macos" ? "mac-application" : "app-store")
            guard userMethods.contains(method) else {
                throw bad("export_method must be one of \(userMethods.joined(separator: ", "))")
            }
            var opts: [String: AnyHashableSendable] = [
                "method": .string(plistMethod(method, xcodeVersion: xcodeVersion)),
                "destination": .string("export"),
            ]
            if let t = req.teamId { opts["teamID"] = .string(t) }
            if let s = req.signingStyle { opts["signingStyle"] = .string(s) }
            if let u = req.uploadSymbols { opts["uploadSymbols"] = .bool(u) }
            if let p = req.provisioningProfiles {
                guard p.count <= 32 else { throw bad("at most 32 provisioning_profiles") }
                for (k, v) in p {
                    guard Simctl.isValidBundleId(k) else { throw bad("invalid bundle id in provisioning_profiles") }
                    try checkValue("provisioning profile", v)
                }
                opts["provisioningProfiles"] = .dict(p.mapValues { .string($0) })
            }
            let archive = jobDir.appendingPathComponent("App.xcarchive")
            let export = jobDir.appendingPathComponent("export")
            let plist = jobDir.appendingPathComponent("ExportOptions.plist")
            let archiveCmd = Command(phase: "archive", executable: xcrun,
                                     arguments: ["xcodebuild"] + common + ["-archivePath", archive.path] + auth + signing
                                         + settings + ["archive"])
            let exportCmd = Command(phase: "export", executable: xcrun,
                                    arguments: ["xcodebuild", "-exportArchive", "-archivePath", archive.path,
                                                "-exportPath", export.path, "-exportOptionsPlist", plist.path] + auth)
            return XcodeBuildPlan(action: .archive, configuration: configuration, platform: platform, simulator: false,
                                  exportMethod: method, commands: [archiveCmd, exportCmd], exportOptions: opts,
                                  archivePath: archive, exportPath: export, exportOptionsPath: plist,
                                  productsPath: productsDir, timeout: .seconds(timeout))
        }
    }

    /// Resolves a relative container path; it must be a real directory chain inside `src`.
    static func checkContainer(_ rel: String, _ src: URL) throws -> String {
        let comps = try TarExtractor.normalize(rel)
        guard !comps.isEmpty else { throw bad("empty project path") }
        var path = src.path
        for c in comps {
            path += "/" + c
            var st = stat()
            guard lstat(path, &st) == 0 else { throw bad("\(rel) does not exist in the workspace") }
            guard (st.st_mode & S_IFMT) == S_IFDIR else { throw bad("\(rel) is not a directory (or is a symlink)") }
        }
        return path
    }

    /// Serialized exportOptions.plist (XML).
    public func exportOptionsData() throws -> Data? {
        guard let o = exportOptions else { return nil }
        return try PropertyListSerialization.data(fromPropertyList: AnyHashableSendable.dict(o).plistValue,
                                                  format: .xml, options: 0)
    }
}

/// Minimal Sendable property-list value.
public enum AnyHashableSendable: Sendable, Equatable {
    case string(String)
    case bool(Bool)
    case dict([String: AnyHashableSendable])

    var plistValue: Any {
        switch self {
        case .string(let s): s
        case .bool(let b): b
        case .dict(let d): d.mapValues(\.plistValue) as [String: Any]
        }
    }
}

/// Shell-style quoting, only for the human-readable command line written to job logs.
enum ShellQuote {
    static func line(_ exe: String, _ args: [String]) -> String {
        ([exe] + args).map(quote).joined(separator: " ")
    }

    static func quote(_ s: String) -> String {
        let safe = s.allSatisfy { $0.isASCII && ($0.isLetter || $0.isNumber || "-_./=:@%+,".contains($0)) }
        return safe && !s.isEmpty ? s : "'" + s.replacingOccurrences(of: "'", with: "'\\''") + "'"
    }
}
