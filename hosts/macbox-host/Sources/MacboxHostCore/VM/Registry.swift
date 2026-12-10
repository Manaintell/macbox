import Foundation

/// On-disk registry document (`<data-dir>/registry.json`).
public struct RegistryDocument: Codable, Sendable, Equatable {
    public static let currentVersion = 1
    public var version: Int
    public var images: [ImageRecord]
    public var sessions: [SessionRecord]

    public init(version: Int = RegistryDocument.currentVersion, images: [ImageRecord] = [], sessions: [SessionRecord] = []) {
        self.version = version
        self.images = images
        self.sessions = sessions
    }
}

/// Persists images and sessions as JSON with atomic replace (write temp + rename).
/// Not thread-safe by itself; `VMManager` (an actor) is its only user.
public struct SessionRegistry: Sendable {
    public let url: URL

    public init(dataDir: URL) {
        url = dataDir.appendingPathComponent("registry.json")
    }

    public func load() throws -> RegistryDocument {
        guard FileManager.default.fileExists(atPath: url.path) else { return RegistryDocument() }
        let data = try Data(contentsOf: url)
        let doc = try JSON.decode(RegistryDocument.self, from: data)
        guard doc.version <= RegistryDocument.currentVersion else {
            throw ConfigError("registry version \(doc.version) is newer than this binary supports")
        }
        return doc
    }

    public func save(_ doc: RegistryDocument) throws {
        let enc = JSON.encoder()
        enc.outputFormatting.insert(.prettyPrinted)
        let data = try enc.encode(doc)
        let dir = url.deletingLastPathComponent()
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        let tmp = dir.appendingPathComponent(".registry.\(UUID().uuidString).tmp")
        try Self.writeDurably(data, to: tmp)
        // rename(2) is atomic within a filesystem.
        guard rename(tmp.path, url.path) == 0 else {
            let err = String(cString: strerror(errno))
            try? FileManager.default.removeItem(at: tmp)
            throw ConfigError("cannot replace registry: \(err)")
        }
    }

    /// open(O_EXCL, 0600) + write + fsync. (FileManager.createFile stages atomic writes
    /// through the per-user temp dir; we want the temp file next to the target so the
    /// following rename(2) is atomic on the same volume.)
    static func writeDurably(_ data: Data, to url: URL) throws {
        let fd = open(url.path, O_WRONLY | O_CREAT | O_EXCL | O_CLOEXEC, 0o600)
        guard fd >= 0 else { throw ConfigError("cannot create \(url.path): \(String(cString: strerror(errno)))") }
        defer { close(fd) }
        try data.withUnsafeBytes { raw in
            var off = 0
            while off < raw.count {
                let n = write(fd, raw.baseAddress! + off, raw.count - off)
                if n < 0 {
                    if errno == EINTR { continue }
                    throw ConfigError("cannot write \(url.path): \(String(cString: strerror(errno)))")
                }
                off += n
            }
        }
        guard fsync(fd) == 0 else { throw ConfigError("fsync failed for \(url.path)") }
    }

    /// Crash/restart recovery: VMs never survive the daemon, so every active session is
    /// reset to `stopped`, and interrupted image installs are marked `failed`.
    public static func reconcile(_ doc: RegistryDocument, savedStateExists: (SessionRecord) -> Bool) -> RegistryDocument {
        var d = doc
        let now = Date()
        for i in d.sessions.indices {
            if d.sessions[i].state.isActive {
                d.sessions[i].state = .stopped
                d.sessions[i].lastError = "host daemon restarted while VM was active"
                d.sessions[i].updatedAt = now
            }
            d.sessions[i].hasSavedState = savedStateExists(d.sessions[i])
        }
        for i in d.images.indices where d.images[i].status == .installing {
            d.images[i].status = .failed
            d.images[i].error = "host daemon restarted during install"
        }
        return d
    }
}
