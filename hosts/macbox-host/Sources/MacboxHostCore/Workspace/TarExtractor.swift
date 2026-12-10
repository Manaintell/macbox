import Foundation

/// One validated archive member, ready to be written.
public struct TarEntry: Sendable, Equatable {
    public enum Kind: Sendable, Equatable { case file, directory }
    /// Normalized, relative path components (no `.`/`..`/empty components).
    public var components: [String]
    public var kind: Kind
    /// Byte range of the file data inside the archive (empty for directories).
    public var dataRange: Range<Int>
    public var executable: Bool

    public var path: String { components.joined(separator: "/") }
}

public struct TarLimits: Sendable, Equatable {
    public var maxEntries: Int
    public var maxTotalBytes: Int64
    public var maxPathBytes: Int

    public init(maxEntries: Int = 200_000, maxTotalBytes: Int64 = 8 << 30, maxPathBytes: Int = 1024) {
        self.maxEntries = maxEntries
        self.maxTotalBytes = maxTotalBytes
        self.maxPathBytes = maxPathBytes
    }
}

public struct TarExtractResult: Codable, Sendable, Equatable {
    public var filesWritten: Int
    public var directoriesCreated: Int
    public var bytesWritten: Int64
}

/// Strict, dependency-free reader for POSIX ustar / pax / GNU-longname tar archives, and
/// an extractor that cannot write outside its root directory.
///
/// Safety rules (each enforced in `parse`, i.e. before anything is written):
/// - only regular files (`0`, `\0`, `7`) and directories (`5`) are extracted; pax `x`
///   headers and GNU `L` long names are honoured, pax `g` global headers are ignored;
/// - symlinks, hard links, devices, FIFOs and every other type are rejected (the Rust
///   client dereferences in-project symlinks before upload, see docs/RELEASE.md);
/// - absolute paths, `..` components, NUL bytes and backslashes are rejected;
/// - header checksums are verified; sizes, entry count and total bytes are capped.
/// While writing (`extract`) every parent directory is checked with `lstat`, so nothing is
/// ever written through a symlink that a build may have left in the tree; files are written
/// to a temp name with `O_NOFOLLOW|O_EXCL` and renamed into place.
public enum TarExtractor {
    static let block = 512

    public static func parse(_ data: Data, limits: TarLimits = TarLimits()) throws -> [TarEntry] {
        let base = data.startIndex
        let count = data.count
        var off = 0
        var entries: [TarEntry] = []
        var total: Int64 = 0
        var paxPath: String?
        var gnuLongName: String?
        var sawEnd = false

        func bytes(_ start: Int, _ len: Int) -> Data { data.subdata(in: (base + start)..<(base + start + len)) }

        while off + block <= count {
            let header = bytes(off, block)
            if header.allSatisfy({ $0 == 0 }) {
                sawEnd = true
                break
            }
            try verifyChecksum(header)
            let size = try parseNumber(header, 124, 12)
            guard size >= 0, size <= Int64(Int32.max) * 4 else { throw bad("entry size out of range") }
            let dataStart = off + block
            let padded = Int((size + Int64(block) - 1) / Int64(block)) * block
            guard dataStart + Int(size) <= count else { throw bad("archive truncated") }
            let type = header[header.startIndex + 156]
            let range = dataStart..<(dataStart + Int(size))
            off = dataStart + padded

            switch type {
            case UInt8(ascii: "x"):
                let records = try parsePax(bytes(range.lowerBound, range.count))
                if let p = records["path"] { paxPath = p }
                if records["size"] != nil { throw bad("pax size override is not supported") }
                continue
            case UInt8(ascii: "g"):
                continue
            case UInt8(ascii: "L"):
                guard size <= 4096 else { throw bad("GNU long name too long") }
                gnuLongName = cString(bytes(range.lowerBound, range.count))
                continue
            default:
                break
            }

            let rawName: String
            if let p = paxPath {
                rawName = p
            } else if let l = gnuLongName {
                rawName = l
            } else {
                let name = cString(header.subdata(in: (header.startIndex)..<(header.startIndex + 100)))
                let magic = header.subdata(in: (header.startIndex + 257)..<(header.startIndex + 262))
                let prefix = magic == Data("ustar".utf8)
                    ? cString(header.subdata(in: (header.startIndex + 345)..<(header.startIndex + 500))) : ""
                rawName = prefix.isEmpty ? name : prefix + "/" + name
            }
            paxPath = nil
            gnuLongName = nil

            let kind: TarEntry.Kind
            switch type {
            case 0, UInt8(ascii: "0"), UInt8(ascii: "7"): kind = .file
            case UInt8(ascii: "5"): kind = .directory
            case UInt8(ascii: "1"): throw bad("hard links are not accepted: \(rawName)")
            case UInt8(ascii: "2"): throw bad("symlinks are not accepted (dereference them before upload): \(rawName)")
            default: throw bad("unsupported tar entry type '\(Character(UnicodeScalar(type)))' for \(rawName)")
            }
            let comps = try normalize(rawName, limits: limits)
            if comps.isEmpty {
                if kind == .directory { continue }
                throw bad("empty file name in archive")
            }
            let mode = (try? parseNumber(header, 100, 8)) ?? 0o644
            entries.append(TarEntry(components: comps, kind: kind,
                                    dataRange: kind == .file ? range : range.lowerBound..<range.lowerBound,
                                    executable: mode & 0o111 != 0))
            total += kind == .file ? size : 0
            guard entries.count <= limits.maxEntries else { throw bad("too many entries (max \(limits.maxEntries))") }
            guard total <= limits.maxTotalBytes else { throw bad("archive expands beyond \(limits.maxTotalBytes) bytes") }
        }
        if !sawEnd && off != count { throw bad("archive truncated") }
        return entries
    }

    /// Splits and validates a member path. Returns the normalized components.
    public static func normalize(_ raw: String, limits: TarLimits = TarLimits()) throws -> [String] {
        guard raw.utf8.count <= limits.maxPathBytes else { throw bad("path too long: \(raw.prefix(80))…") }
        guard !raw.contains("\0"), !raw.contains("\\") else { throw bad("invalid character in path \(raw)") }
        guard !raw.hasPrefix("/") else { throw bad("absolute paths are not accepted: \(raw)") }
        var out: [String] = []
        for c in raw.split(separator: "/", omittingEmptySubsequences: true) {
            if c == "." { continue }
            if c == ".." { throw bad("'..' is not accepted in paths: \(raw)") }
            guard c.utf8.count <= 255 else { throw bad("path component too long in \(raw)") }
            out.append(String(c))
        }
        return out
    }

    /// Parses `data` and writes its members under `root` (which must exist).
    @discardableResult
    public static func extract(_ data: Data, into root: URL, limits: TarLimits = TarLimits()) throws -> TarExtractResult {
        let entries = try parse(data, limits: limits)
        var result = TarExtractResult(filesWritten: 0, directoriesCreated: 0, bytesWritten: 0)
        for e in entries {
            switch e.kind {
            case .directory:
                result.directoriesCreated += try ensureDirectories(root: root, components: e.components)
            case .file:
                result.directoriesCreated += try ensureDirectories(root: root, components: Array(e.components.dropLast()))
                let payload = data.subdata(in: (data.startIndex + e.dataRange.lowerBound)..<(data.startIndex + e.dataRange.upperBound))
                try writeFile(root: root, components: e.components, contents: payload, executable: e.executable)
                result.filesWritten += 1
                result.bytesWritten += Int64(payload.count)
            }
        }
        return result
    }

    /// Creates the directory chain `root/components…`, refusing to traverse anything that
    /// is not a real directory (symlinks included). Returns how many directories were made.
    static func ensureDirectories(root: URL, components: [String]) throws -> Int {
        var made = 0
        var path = root.path
        for c in components {
            path += "/" + c
            var st = stat()
            if lstat(path, &st) == 0 {
                guard (st.st_mode & S_IFMT) == S_IFDIR else {
                    throw bad("path conflict: \(relative(path, root)) exists and is not a directory")
                }
            } else {
                guard errno == ENOENT else { throw APIError.internalError("lstat \(c): errno \(errno)") }
                guard mkdir(path, 0o755) == 0 else {
                    if errno == ENOSPC { throw APIError.unavailable("disk_full", "no space left on device") }
                    throw APIError.internalError("mkdir \(relative(path, root)): errno \(errno)")
                }
                made += 1
            }
        }
        return made
    }

    static func writeFile(root: URL, components: [String], contents: Data, executable: Bool) throws {
        let dir = ([root.path] + components.dropLast()).joined(separator: "/")
        let dest = dir + "/" + components.last!
        var st = stat()
        if lstat(dest, &st) == 0, (st.st_mode & S_IFMT) == S_IFDIR {
            throw bad("path conflict: \(components.joined(separator: "/")) exists and is a directory")
        }
        let tmp = dir + "/.macbox-upload-\(UUID().uuidString.lowercased())"
        let mode: mode_t = executable ? 0o755 : 0o644
        let fd = open(tmp, O_WRONLY | O_CREAT | O_EXCL | O_NOFOLLOW | O_CLOEXEC, mode)
        guard fd >= 0 else { throw APIError.internalError("create \(components.joined(separator: "/")): errno \(errno)") }
        var ok = false
        defer {
            if !ok { unlink(tmp) }
        }
        try contents.withUnsafeBytes { (buf: UnsafeRawBufferPointer) in
            var written = 0
            while written < buf.count {
                let n = write(fd, buf.baseAddress! + written, buf.count - written)
                if n < 0 {
                    if errno == EINTR { continue }
                    let e = errno
                    close(fd)
                    if e == ENOSPC || e == EDQUOT { throw APIError.unavailable("disk_full", "no space left on device") }
                    throw APIError.internalError("write failed: errno \(e)")
                }
                written += n
            }
        }
        _ = fchmod(fd, mode)
        guard close(fd) == 0 else { throw APIError.internalError("close failed: errno \(errno)") }
        guard rename(tmp, dest) == 0 else { throw APIError.internalError("rename failed: errno \(errno)") }
        ok = true
    }

    // MARK: helpers

    static func bad(_ m: String) -> APIError { APIError(status: 400, code: "invalid_archive", message: m) }

    static func relative(_ path: String, _ root: URL) -> String {
        path.hasPrefix(root.path + "/") ? String(path.dropFirst(root.path.count + 1)) : path
    }

    static func cString(_ d: Data) -> String {
        let bytes = d.prefix { $0 != 0 }
        return String(decoding: bytes, as: UTF8.self)
    }

    /// Octal (NUL/space terminated) or GNU base-256 (high bit set) numeric field.
    static func parseNumber(_ header: Data, _ offset: Int, _ len: Int) throws -> Int64 {
        let f = header.subdata(in: (header.startIndex + offset)..<(header.startIndex + offset + len))
        if let first = f.first, first & 0x80 != 0 {
            var v: Int64 = Int64(first & 0x7f)
            for b in f.dropFirst() {
                guard v < (Int64.max >> 8) else { throw bad("numeric field overflow") }
                v = (v << 8) | Int64(b)
            }
            return v
        }
        let s = String(decoding: f.prefix { $0 != 0 }, as: UTF8.self).trimmingCharacters(in: .whitespaces)
        if s.isEmpty { return 0 }
        guard let v = Int64(s, radix: 8) else { throw bad("invalid numeric field") }
        return v
    }

    static func verifyChecksum(_ header: Data) throws {
        let stored = try parseNumber(header, 148, 8)
        var sum: Int64 = 0
        for (i, b) in header.enumerated() {
            sum += (148..<156).contains(i) ? 32 : Int64(b)
        }
        guard sum == stored else { throw bad("tar header checksum mismatch") }
    }

    /// pax records: `"<len> <key>=<value>\n"`, where `<len>` counts the whole record.
    /// Every bound is checked before slicing: a malformed record must be a 400, never a
    /// range or overflow trap (which would kill the daemon).
    static func parsePax(_ d: Data) throws -> [String: String] {
        var out: [String: String] = [:]
        var i = d.startIndex
        while i < d.endIndex {
            // The length field is at most 20 ASCII digits (Int.max), so look no further.
            let window = d[i..<min(d.endIndex, i + 21)]
            guard let space = window.firstIndex(of: UInt8(ascii: " ")), space > i,
                  d[i..<space].allSatisfy({ (UInt8(ascii: "0")...UInt8(ascii: "9")).contains($0) }),
                  let len = Int(String(decoding: d[i..<space], as: UTF8.self)), len > 0,
                  len <= d.endIndex - i,          // fits in what is left (no overflow: both sides in range)
                  space - i + 1 < len             // separator lies inside the record, record body non-empty
            else { throw bad("malformed pax header") }
            let end = i + len
            let rec = d[(space + 1)..<end]
            guard rec.last == UInt8(ascii: "\n"), let eq = rec.firstIndex(of: UInt8(ascii: "=")) else {
                throw bad("malformed pax record")
            }
            let key = String(decoding: rec[rec.startIndex..<eq], as: UTF8.self)
            let value = String(decoding: rec[(eq + 1)..<(rec.endIndex - 1)], as: UTF8.self)
            out[key] = value
            i += len
        }
        return out
    }
}
