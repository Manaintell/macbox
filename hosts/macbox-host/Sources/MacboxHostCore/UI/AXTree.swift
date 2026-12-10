import CoreGraphics
import Foundation

/// Raw attributes read from one accessibility element.
public struct AXAttributes: Sendable, Equatable {
    public var role: String?
    public var subrole: String?
    public var title: String?
    public var axDescription: String?
    public var identifier: String?
    public var value: String?
    public var frame: CGRect?
    public var enabled: Bool?
    public var hidden: Bool?

    public init(role: String? = nil, subrole: String? = nil, title: String? = nil, axDescription: String? = nil,
                identifier: String? = nil, value: String? = nil, frame: CGRect? = nil, enabled: Bool? = nil,
                hidden: Bool? = nil) {
        self.role = role
        self.subrole = subrole
        self.title = title
        self.axDescription = axDescription
        self.identifier = identifier
        self.value = value
        self.frame = frame
        self.enabled = enabled
        self.hidden = hidden
    }
}

/// Abstraction over `AXUIElement` so the tree walk, query and ref resolution are
/// unit-testable with in-memory fakes.
public protocol AccessibilityElement {
    func attributes() -> AXAttributes
    func children() -> [Self]
    /// Perform a named AX action (e.g. `AXPress`); returns false if unsupported/failed.
    func perform(_ action: String) -> Bool
    /// Set `AXFocused` = true.
    func focus() -> Bool
}

public struct TreeLimits: Sendable, Equatable {
    public static let defaultDepth = 30
    public static let defaultNodes = 2000
    public static let maxDepthCap = 100
    public static let maxNodesCap = 20000

    public var maxDepth: Int
    public var maxNodes: Int

    public init(maxDepth: Int? = nil, maxNodes: Int? = nil) {
        self.maxDepth = min(max(maxDepth ?? Self.defaultDepth, 0), Self.maxDepthCap)
        self.maxNodes = min(max(maxNodes ?? Self.defaultNodes, 1), Self.maxNodesCap)
    }
}

public struct TreeResult: Sendable, Equatable {
    public var root: UiNode
    public var nodeCount: Int
    public var truncated: Bool
}

/// A handle to an element: `<pid>:<index path>:<role>[@<fingerprint>]`, e.g.
/// `4242:0.3.1:Button@1c9a07f2`. The root is `4242::Application`. The index path is
/// re-resolved on every use and the element found there must still have the same role
/// and, when the ref carries one, the same fingerprint (see `AXTree.fingerprint`);
/// otherwise the ref is stale (409 `stale_ref`). `query` always emits fingerprinted refs.
/// A ref without a fingerprint (e.g. derived by a client from a node's position in a
/// `tree` response) is only checked by role, so after sibling reordering it can resolve
/// to a different element of the same role.
public struct ElementRef: Sendable, Equatable, CustomStringConvertible {
    public var pid: Int32
    public var path: [Int]
    public var role: String
    /// 8 lowercase hex digits, or nil for a legacy/role-only ref.
    public var fingerprint: String?

    public init(pid: Int32, path: [Int], role: String, fingerprint: String? = nil) {
        self.pid = pid
        self.path = path
        self.role = role
        self.fingerprint = fingerprint
    }

    public var description: String {
        "\(pid):\(path.map(String.init).joined(separator: ".")):\(role)" + (fingerprint.map { "@\($0)" } ?? "")
    }

    static func isFingerprint<S: StringProtocol>(_ s: S) -> Bool {
        s.count == 8 && s.allSatisfy { ("0"..."9").contains($0) || ("a"..."f").contains($0) }
    }

    public init?(parsing s: String) {
        let parts = s.split(separator: ":", maxSplits: 2, omittingEmptySubsequences: false)
        guard parts.count == 3, let pid = Int32(parts[0]), pid > 0, !parts[2].isEmpty else { return nil }
        var path: [Int] = []
        if !parts[1].isEmpty {
            for c in parts[1].split(separator: ".", omittingEmptySubsequences: false) {
                guard let i = Int(c), i >= 0 else { return nil }
                path.append(i)
            }
        }
        guard path.count <= TreeLimits.maxDepthCap else { return nil }
        var role = String(parts[2])
        var fp: String?
        if let at = role.lastIndex(of: "@") {
            let suffix = role[role.index(after: at)...]
            guard Self.isFingerprint(suffix), at != role.startIndex else { return nil }
            fp = String(suffix)
            role = String(role[..<at])
        }
        self.init(pid: pid, path: path, role: role, fingerprint: fp)
    }
}

public struct QueryCriteria: Codable, Sendable, Equatable {
    public enum MatchMode: String, Codable, Sendable { case exact, contains }
    /// Normalized (`Button`) or raw (`AXButton`) role; case-insensitive.
    public var role: String?
    /// Matched against label, identifier and value.
    public var name: String?
    /// Exact match on identifier.
    public var identifier: String?
    public var match: MatchMode?
    public var enabledOnly: Bool?
    public var visibleOnly: Bool?
    public var limit: Int?

    public init(role: String? = nil, name: String? = nil, identifier: String? = nil, match: MatchMode? = nil,
                enabledOnly: Bool? = nil, visibleOnly: Bool? = nil, limit: Int? = nil) {
        self.role = role
        self.name = name
        self.identifier = identifier
        self.match = match
        self.enabledOnly = enabledOnly
        self.visibleOnly = visibleOnly
        self.limit = limit
    }
}

public struct QueryMatch: Codable, Sendable, Equatable {
    public var ref: String
    public var subrole: String?
    /// The matched element without children.
    public var node: UiNode
}

public enum AXTree {
    /// `AXButton` → `Button`; nil/empty → `Unknown`. Matches the Rust convention
    /// (`Button`, `StaticText`), cf. macbox-wda stripping `XCUIElementType`.
    public static func normalizeRole(_ raw: String?) -> String {
        guard let raw, !raw.isEmpty else { return "Unknown" }
        if raw.hasPrefix("AX"), raw.count > 2 { return String(raw.dropFirst(2)) }
        return raw
    }

    static func nonEmpty(_ s: String?) -> String? {
        guard let s, !s.isEmpty else { return nil }
        return s
    }

    /// Attribute → UiNode mapping (children not included).
    /// - label: `AXTitle`, else `AXDescription`
    /// - visible: not `AXHidden` and a non-empty frame
    public static func node(from a: AXAttributes) -> UiNode {
        let frame = a.frame.map(Rect.init) ?? .zero
        let hasArea = frame.width > 0 && frame.height > 0
        return UiNode(role: normalizeRole(a.role),
                      label: nonEmpty(a.title) ?? nonEmpty(a.axDescription),
                      identifier: nonEmpty(a.identifier),
                      value: a.value,
                      frame: frame,
                      enabled: a.enabled ?? true,
                      visible: !(a.hidden ?? false) && hasArea)
    }

    /// Depth-first walk bounded by `limits`. Node budget is shared across the walk; when
    /// it runs out (or depth is reached while children exist) `truncated` is set.
    public static func build<E: AccessibilityElement>(_ root: E, limits: TreeLimits) -> TreeResult {
        var count = 0
        var truncated = false
        func walk(_ e: E, depth: Int) -> UiNode {
            count += 1
            var n = node(from: e.attributes())
            let kids = e.children()
            if depth >= limits.maxDepth {
                if !kids.isEmpty { truncated = true }
                return n
            }
            for k in kids {
                if count >= limits.maxNodes { truncated = true; break }
                n.children.append(walk(k, depth: depth + 1))
            }
            return n
        }
        let r = walk(root, depth: 0)
        return TreeResult(root: r, nodeCount: count, truncated: truncated)
    }

    /// Deterministic identity hash for refs (FNV-1a 32-bit, so it is stable across daemon
    /// restarts, unlike Swift's per-process seeded `Hasher`). Covers subrole, identifier
    /// and label together (list rows often share one identifier and differ only by label),
    /// or the rounded size when the element has neither. It deliberately leaves out the
    /// value (typing would stale every ref) and the frame origin (scrolling and window
    /// moves would). Elements whose label changes (e.g. Play → Pause) get a new
    /// fingerprint, so the old ref turns stale and the client re-queries.
    public static func fingerprint(_ a: AXAttributes) -> String {
        var material = "s=\(a.subrole ?? "")|"
        let id = nonEmpty(a.identifier)
        let label = nonEmpty(a.title) ?? nonEmpty(a.axDescription)
        if id != nil || label != nil {
            material += "i=\(id ?? "")|l=\(label ?? "")"
        } else {
            let f = a.frame ?? .zero
            material += "z=\(Int(f.width.rounded()))x\(Int(f.height.rounded()))"
        }
        var h: UInt32 = 0x811c9dc5
        for b in material.utf8 {
            h ^= UInt32(b)
            h = h &* 0x01000193
        }
        let hex = String(h, radix: 16)
        return String(repeating: "0", count: 8 - hex.count) + hex
    }

    /// Resolves `ref` under `root` and checks it still denotes the same element: same
    /// role, and the same fingerprint when the ref has one. Throws 409 `stale_ref`.
    public static func resolveRef<E: AccessibilityElement>(_ root: E, _ ref: ElementRef) throws -> (element: E, attributes: AXAttributes) {
        guard let el = resolve(root, path: ref.path) else {
            throw APIError.conflict("stale_ref", "element no longer exists; re-query")
        }
        let a = el.attributes()
        let role = normalizeRole(a.role)
        guard role == ref.role else {
            throw APIError.conflict("stale_ref", "element at ref is now \(role), expected \(ref.role); re-query")
        }
        if let fp = ref.fingerprint, fingerprint(a) != fp {
            throw APIError.conflict("stale_ref", "element at ref is a different \(role) now (identifier/label changed); re-query")
        }
        return (el, a)
    }

    /// Follows an index path from `root`. Returns nil if any index is out of range.
    public static func resolve<E: AccessibilityElement>(_ root: E, path: [Int]) -> E? {
        var cur = root
        for i in path {
            let kids = cur.children()
            guard i < kids.count else { return nil }
            cur = kids[i]
        }
        return cur
    }

    public static func matches(_ n: UiNode, rawRole: String?, _ q: QueryCriteria) -> Bool {
        if let r = q.role {
            let want = normalizeRole(r).lowercased()
            guard n.role.lowercased() == want || (rawRole?.lowercased() == r.lowercased()) else { return false }
        }
        if let id = q.identifier, n.identifier != id { return false }
        if q.enabledOnly == true && !n.enabled { return false }
        if q.visibleOnly == true && !n.visible { return false }
        if let name = q.name {
            let fields = [n.label, n.identifier, n.value].compactMap { $0 }
            switch q.match ?? .exact {
            case .exact:
                guard fields.contains(name) else { return false }
            case .contains:
                guard fields.contains(where: { $0.range(of: name, options: [.caseInsensitive, .diacriticInsensitive]) != nil }) else {
                    return false
                }
            }
        }
        return true
    }

    /// Finds elements matching `q` (pre-order), bounded by `limits` and `q.limit` (default 50).
    public static func query<E: AccessibilityElement>(_ root: E, pid: Int32, _ q: QueryCriteria,
                                                      limits: TreeLimits) -> (matches: [QueryMatch], truncated: Bool) {
        let maxResults = min(max(q.limit ?? 50, 1), 1000)
        var results: [QueryMatch] = []
        var visited = 0
        var truncated = false
        func walk(_ e: E, path: [Int], depth: Int) {
            guard results.count < maxResults else { return }
            if visited >= limits.maxNodes { truncated = true; return }
            visited += 1
            let a = e.attributes()
            let n = node(from: a)
            if matches(n, rawRole: a.role, q) {
                results.append(QueryMatch(ref: ElementRef(pid: pid, path: path, role: n.role,
                                                          fingerprint: fingerprint(a)).description,
                                          subrole: a.subrole, node: n))
            }
            guard depth < limits.maxDepth else { return }
            for (i, k) in e.children().enumerated() {
                walk(k, path: path + [i], depth: depth + 1)
                if results.count >= maxResults { return }
            }
        }
        walk(root, path: [], depth: 0)
        return (results, truncated)
    }
}

/// Coordinate helpers. All "screen" coordinates are global display points with the
/// origin at the top-left of the main display (CoreGraphics / AX convention).
public enum Geometry {
    /// Maps a point in device points (e.g. an iOS point from the app's perspective) into
    /// the screen rect where the device's display is drawn. If `deviceSize` is nil the
    /// mapping is 1:1 (Simulator "Point Accurate" scale), otherwise it scales per axis.
    public static func deviceToScreen(_ p: CGPoint, screenFrame: CGRect, deviceSize: CGSize?) -> CGPoint {
        guard let d = deviceSize, d.width > 0, d.height > 0 else {
            return CGPoint(x: screenFrame.minX + p.x, y: screenFrame.minY + p.y)
        }
        return CGPoint(x: screenFrame.minX + p.x * screenFrame.width / d.width,
                       y: screenFrame.minY + p.y * screenFrame.height / d.height)
    }

    /// Picks the largest non-window element strictly inside the window — the heuristic
    /// for the Simulator's device-screen view. Returns nil if nothing qualifies.
    public static func largestInnerFrame(window: CGRect, candidates: [CGRect]) -> CGRect? {
        candidates
            .filter { $0.width > 0 && $0.height > 0 && window.contains($0) && $0 != window }
            .max { $0.width * $0.height < $1.width * $1.height }
    }

    /// Splits text into ≤ `maxUnits` UTF-16 chunks without breaking grapheme clusters.
    /// `CGEventKeyboardSetUnicodeString` only delivers ~20 UTF-16 units per event.
    public static func chunkUTF16(_ s: String, maxUnits: Int = 20) -> [String] {
        var out: [String] = []
        var cur = ""
        var curUnits = 0
        for ch in s {
            let u = String(ch).utf16.count
            if curUnits + u > maxUnits && !cur.isEmpty {
                out.append(cur)
                cur = ""
                curUnits = 0
            }
            cur.append(ch)
            curUnits += u
        }
        if !cur.isEmpty { out.append(cur) }
        return out
    }
}

/// On-screen window metadata (from `CGWindowListCopyWindowInfo`).
public struct WindowInfo: Codable, Sendable, Equatable {
    public var windowId: UInt32
    public var pid: Int32
    public var title: String?
    public var frame: Rect
    public var layer: Int
    public var onScreen: Bool

    public init(windowId: UInt32, pid: Int32, title: String?, frame: Rect, layer: Int, onScreen: Bool) {
        self.windowId = windowId
        self.pid = pid
        self.title = title
        self.frame = frame
        self.layer = layer
        self.onScreen = onScreen
    }

    /// Fills in missing titles of `pid`'s windows from the app's AX windows
    /// (`kAXTitleAttribute`), matched by frame (within 1 pt). `CGWindowListCopyWindowInfo`
    /// only reports other apps' window titles with Screen Recording permission, while AX
    /// titles need only Accessibility.
    public static func fillTitles(_ windows: [WindowInfo], pid: Int32,
                                  axWindows: [(title: String?, frame: CGRect?)]) -> [WindowInfo] {
        windows.map { w in
            guard w.pid == pid, w.title?.isEmpty ?? true else { return w }
            let f = w.frame.cgRect
            let match = axWindows.first { ax in
                guard let t = ax.title, !t.isEmpty, let af = ax.frame else { return false }
                return abs(af.minX - f.minX) <= 1 && abs(af.minY - f.minY) <= 1
                    && abs(af.width - f.width) <= 1 && abs(af.height - f.height) <= 1
            }
            var out = w
            if let t = match?.title { out.title = t }
            return out
        }
    }

    /// Decides whether a synthetic click at `point` would land in a window of `pid`.
    /// `windows` must be in front-to-back order, as `CGWindowListCopyWindowInfo` returns
    /// on-screen windows (CGWindow.h: "ordered from front to back"). Walking from the
    /// front: a window of `pid` (any layer, so its own menus and popovers count) → true;
    /// another app's normal (layer 0) window → false (it covers the point); another app's
    /// higher-layer window is skipped (menu bar, panels, overlays: delivery there cannot be
    /// decided from the list, so it is not treated as covering). No window → false.
    public static func pointHitsTarget(_ point: CGPoint, pid: Int32, windows: [WindowInfo]) -> Bool {
        for w in windows where w.onScreen && w.layer >= 0 && w.frame.cgRect.contains(point) {
            if w.pid == pid { return true }
            if w.layer == 0 { return false }
        }
        return false
    }

    /// True when a title filter cannot work: one is set, but none of `pid`'s windows has
    /// a known title (Screen Recording missing and the Accessibility fill found nothing).
    /// Callers then report a permission error instead of a misleading 404.
    public static func titlesUnavailable(_ all: [WindowInfo], pid: Int32, titleContains: String?) -> Bool {
        guard titleContains != nil else { return false }
        let mine = all.filter { $0.pid == pid && $0.layer == 0 }
        return !mine.isEmpty && mine.allSatisfy { $0.title?.isEmpty ?? true }
    }

    /// Normal (layer 0), on-screen windows of `pid`; optional case-insensitive title filter;
    /// largest first.
    public static func select(_ all: [WindowInfo], pid: Int32, titleContains: String?) -> WindowInfo? {
        all.filter { w in
            w.pid == pid && w.layer == 0 && w.onScreen && w.frame.width > 1 && w.frame.height > 1
                && (titleContains.map { t in (w.title ?? "").range(of: t, options: .caseInsensitive) != nil } ?? true)
        }
        .max { $0.frame.width * $0.frame.height < $1.frame.width * $1.frame.height }
    }
}
