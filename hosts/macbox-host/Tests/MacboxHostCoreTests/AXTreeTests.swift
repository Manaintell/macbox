import CoreGraphics
import Foundation
import Testing
@testable import MacboxHostCore

@Suite struct AXTreeTests {
    /// Application > Window > [Button "OK", Group > [TextField(value), StaticText(desc)], hidden Button]
    func sampleApp(log: ActionLog? = nil) -> FakeElement {
        FakeElement("AXApplication", title: "Demo", frame: nil, [
            FakeElement("AXWindow", title: "Main", frame: CGRect(x: 0, y: 0, width: 800, height: 600), [
                FakeElement("AXButton", title: "OK", id: "ok", frame: CGRect(x: 10, y: 20, width: 80, height: 30),
                            actions: ["AXPress"], log: log),
                FakeElement("AXGroup", frame: CGRect(x: 0, y: 100, width: 400, height: 300), [
                    FakeElement("AXTextField", id: "email", value: "a@b.c", subrole: nil, log: log),
                    FakeElement("AXStaticText", desc: "Welcome back", enabled: false),
                ]),
                FakeElement("AXButton", title: "Ghost", hidden: true, log: log),
            ]),
        ])
    }

    /// Ref without its `@fingerprint` suffix.
    func bare(_ ref: String) -> String {
        ref.split(separator: "@").first.map(String.init) ?? ref
    }

    @Test func nodeMapping() {
        let n = AXTree.node(from: AXAttributes(role: "AXStaticText", title: "", axDescription: "Hello", identifier: "",
                                               value: "v", frame: CGRect(x: 1, y: 2, width: 3, height: 4), enabled: false))
        #expect(n.role == "StaticText")
        #expect(n.label == "Hello", "empty title falls back to AXDescription")
        #expect(n.identifier == nil, "empty identifier omitted")
        #expect(n.value == "v")
        #expect(n.frame == Rect(x: 1, y: 2, width: 3, height: 4))
        #expect(!n.enabled)
        #expect(n.visible)
        let z = AXTree.node(from: AXAttributes())
        #expect(z.role == "Unknown")
        #expect(z.frame == .zero)
        #expect(!z.visible, "no frame → not visible")
        #expect(z.enabled)
        #expect(AXTree.normalizeRole("AXButton") == "Button")
        #expect(AXTree.normalizeRole("CustomRole") == "CustomRole")
        #expect(AXTree.normalizeRole("AX") == "AX")
    }

    @Test func buildsFullTree() throws {
        let r = AXTree.build(sampleApp(), limits: TreeLimits())
        #expect(r.nodeCount == 7)
        #expect(!r.truncated)
        #expect(r.root.role == "Application")
        let win = r.root.children[0]
        #expect(win.role == "Window")
        #expect(win.children.map(\.role) == ["Button", "Group", "Button"])
        #expect(win.children[2].visible == false, "AXHidden")
        #expect(win.children[1].children[1].label == "Welcome back")
        // Serialized form maps 1:1 onto the Rust UiNode.
        let json = try JSON.encode(r.root)
        #expect(try JSON.decode(UiNode.self, from: json) == r.root)
    }

    @Test func depthLimitTruncates() {
        let r = AXTree.build(sampleApp(), limits: TreeLimits(maxDepth: 1))
        #expect(r.nodeCount == 2)
        #expect(r.truncated)
        #expect(r.root.children[0].children.isEmpty)
        let r0 = AXTree.build(sampleApp(), limits: TreeLimits(maxDepth: 0))
        #expect(r0.nodeCount == 1)
        #expect(r0.truncated)
    }

    @Test func nodeLimitTruncates() {
        let r = AXTree.build(sampleApp(), limits: TreeLimits(maxNodes: 4))
        #expect(r.nodeCount == 4)
        #expect(r.truncated)
    }

    @Test func limitsAreClamped() {
        let l = TreeLimits(maxDepth: 10_000, maxNodes: -5)
        #expect(l.maxDepth == TreeLimits.maxDepthCap)
        #expect(l.maxNodes == 1)
    }

    @Test func refsRoundTrip() {
        let r = ElementRef(pid: 42, path: [0, 1, 0], role: "TextField")
        #expect(r.description == "42:0.1.0:TextField")
        #expect(ElementRef(parsing: r.description) == r)
        #expect(ElementRef(parsing: "42::Application") == ElementRef(pid: 42, path: [], role: "Application"))
        for bad in ["", "x:0:Button", "42:0.a:Button", "42:0.1", "-1:0:Button", "42:0..1:Button", "42:0.1:",
                    "42:0.1:Button@xyz", "42:0.1:@0123abcd", "42:0.1:Button@0123ABCD", "42:0.1:Button@0123abc"] {
            #expect(ElementRef(parsing: bad) == nil, "\(bad)")
        }
        let f = ElementRef(pid: 42, path: [0, 1], role: "Button", fingerprint: "0123abcd")
        #expect(f.description == "42:0.1:Button@0123abcd")
        #expect(ElementRef(parsing: f.description) == f)
        #expect(ElementRef(parsing: "42:0.1:Button")?.fingerprint == nil, "3-part refs stay valid")
    }

    @Test func fingerprintIsDeterministicAndSelective() {
        let base = AXAttributes(role: "AXButton", title: "OK", identifier: "ok", value: "1",
                                frame: CGRect(x: 10, y: 20, width: 80, height: 30))
        // FNV-1a("s=|i=ok|l=OK"): a fixed value, i.e. not Swift's per-process seeded Hasher.
        #expect(AXTree.fingerprint(base) == "2c8725e4")
        var moved = base
        moved.frame = CGRect(x: 500, y: 700, width: 80, height: 30)
        moved.value = "2"
        #expect(AXTree.fingerprint(moved) == AXTree.fingerprint(base), "value and frame origin are ignored")
        // List rows commonly share an identifier and differ only by label.
        var row2 = base
        row2.title = "Cancel"
        #expect(AXTree.fingerprint(row2) != AXTree.fingerprint(base), "label counts even with an identifier")
        var otherId = base
        otherId.identifier = "ok2"
        #expect(AXTree.fingerprint(otherId) != AXTree.fingerprint(base))
        let a = AXAttributes(role: "AXCell", frame: CGRect(x: 0, y: 0, width: 100, height: 44))
        let b = AXAttributes(role: "AXCell", frame: CGRect(x: 0, y: 44, width: 100, height: 60))
        #expect(AXTree.fingerprint(a) != AXTree.fingerprint(b), "unlabeled elements fall back to size")
    }

    /// The finding: after siblings are inserted/reordered, the same index path holds a
    /// different element of the same role. A fingerprinted ref must turn stale.
    @Test func reorderedSiblingsMakeRefStale() throws {
        let log = ActionLog()
        let before = sampleApp(log: log)
        let m = try #require(AXTree.query(before, pid: 9, QueryCriteria(name: "OK"), limits: TreeLimits()).matches.first)
        let ref = try #require(ElementRef(parsing: m.ref))
        #expect(ref.fingerprint != nil)
        #expect(try AXTree.resolveRef(before, ref).attributes.title == "OK")

        // A new "Delete" button is inserted in front of "OK": path 0.0 is now Delete.
        let after = FakeElement("AXApplication", frame: nil, [
            FakeElement("AXWindow", title: "Main", frame: CGRect(x: 0, y: 0, width: 800, height: 600), [
                FakeElement("AXButton", title: "Delete", id: "delete", actions: ["AXPress"], log: log),
                FakeElement("AXButton", title: "OK", id: "ok", actions: ["AXPress"], log: log),
            ]),
        ])
        #expect(throws: APIError.self) { try AXTree.resolveRef(after, ref) }
        do {
            _ = try AXTree.resolveRef(after, ref)
        } catch let e as APIError {
            #expect(e.code == "stale_ref")
        }
        // A role-only (legacy) ref still resolves, to the wrong element: documented limit.
        let legacy = ElementRef(pid: ref.pid, path: ref.path, role: ref.role)
        #expect(try AXTree.resolveRef(after, legacy).attributes.title == "Delete")
        #expect(log.all.isEmpty, "nothing was pressed")
    }

    @Test func resolvesPaths() {
        let app = sampleApp()
        #expect(AXTree.resolve(app, path: [0, 1, 0])?.attributes().identifier == "email")
        #expect(AXTree.resolve(app, path: [])?.attributes().role == "AXApplication")
        #expect(AXTree.resolve(app, path: [0, 9]) == nil)
    }

    @Test func queryByRoleAndName() {
        let app = sampleApp()
        let buttons = AXTree.query(app, pid: 7, QueryCriteria(role: "button"), limits: TreeLimits()).matches
        #expect(buttons.map { bare($0.ref) } == ["7:0.0:Button", "7:0.2:Button"])
        #expect(buttons.allSatisfy { ElementRef(parsing: $0.ref)?.fingerprint != nil }, "query emits fingerprinted refs")
        let raw = AXTree.query(app, pid: 7, QueryCriteria(role: "AXButton", visibleOnly: true), limits: TreeLimits()).matches
        #expect(raw.map(\.node.label) == ["OK"])
        let exact = AXTree.query(app, pid: 7, QueryCriteria(name: "a@b.c"), limits: TreeLimits()).matches
        #expect(exact.map { bare($0.ref) } == ["7:0.1.0:TextField"])
        #expect(exact.first?.node.children.isEmpty == true)
        let contains = AXTree.query(app, pid: 7, QueryCriteria(name: "welcome", match: .contains), limits: TreeLimits()).matches
        #expect(contains.map(\.node.role) == ["StaticText"])
        let none = AXTree.query(app, pid: 7, QueryCriteria(name: "welcome"), limits: TreeLimits()).matches
        #expect(none.isEmpty, "exact match is case-sensitive")
        let enabled = AXTree.query(app, pid: 7, QueryCriteria(role: "StaticText", enabledOnly: true), limits: TreeLimits()).matches
        #expect(enabled.isEmpty)
        let byId = AXTree.query(app, pid: 7, QueryCriteria(identifier: "ok"), limits: TreeLimits()).matches
        #expect(byId.count == 1)
    }

    @Test func queryLimits() {
        let app = sampleApp()
        let one = AXTree.query(app, pid: 7, QueryCriteria(role: "Button", limit: 1), limits: TreeLimits()).matches
        #expect(one.count == 1)
        let shallow = AXTree.query(app, pid: 7, QueryCriteria(role: "TextField"), limits: TreeLimits(maxDepth: 2))
        #expect(shallow.matches.isEmpty)
        let budget = AXTree.query(app, pid: 7, QueryCriteria(role: "StaticText"), limits: TreeLimits(maxNodes: 3))
        #expect(budget.matches.isEmpty)
        #expect(budget.truncated)
    }

    @Test func refThenActOnFake() throws {
        let log = ActionLog()
        let app = sampleApp(log: log)
        let m = try #require(AXTree.query(app, pid: 9, QueryCriteria(name: "OK"), limits: TreeLimits()).matches.first)
        let ref = try #require(ElementRef(parsing: m.ref))
        let el = try AXTree.resolveRef(app, ref).element
        #expect(AXTree.node(from: el.attributes()).role == ref.role)
        #expect(el.perform("AXPress"))
        #expect(log.all == ["AXButton:AXPress"])
    }
}

@Suite struct GeometryTests {
    @Test func deviceToScreen() {
        let f = CGRect(x: 100, y: 200, width: 393, height: 852)
        #expect(Geometry.deviceToScreen(CGPoint(x: 10, y: 20), screenFrame: f, deviceSize: nil) == CGPoint(x: 110, y: 220))
        let half = CGRect(x: 0, y: 0, width: 196.5, height: 426)
        #expect(Geometry.deviceToScreen(CGPoint(x: 393, y: 852), screenFrame: half, deviceSize: CGSize(width: 393, height: 852))
                == CGPoint(x: 196.5, y: 426))
        #expect(Geometry.deviceToScreen(CGPoint(x: 5, y: 5), screenFrame: f, deviceSize: CGSize(width: 0, height: 0))
                == CGPoint(x: 105, y: 205))
    }

    @Test func largestInnerFrame() {
        let win = CGRect(x: 0, y: 0, width: 500, height: 1000)
        let cands = [win, CGRect(x: 10, y: 40, width: 480, height: 940), CGRect(x: 0, y: 0, width: 40, height: 20),
                     CGRect(x: 400, y: 900, width: 200, height: 200), .zero]
        #expect(Geometry.largestInnerFrame(window: win, candidates: cands) == CGRect(x: 10, y: 40, width: 480, height: 940))
        #expect(Geometry.largestInnerFrame(window: win, candidates: [win]) == nil)
    }

    @Test func chunksUTF16WithoutSplittingClusters() {
        #expect(Geometry.chunkUTF16("") == [])
        #expect(Geometry.chunkUTF16("hello") == ["hello"])
        let long = String(repeating: "a", count: 45)
        #expect(Geometry.chunkUTF16(long).map(\.count) == [20, 20, 5])
        let emoji = String(repeating: "👍🏽", count: 6) // 4 UTF-16 units each
        let chunks = Geometry.chunkUTF16(emoji)
        #expect(chunks.joined() == emoji)
        #expect(chunks.allSatisfy { $0.utf16.count <= 20 })
        #expect(chunks.map(\.count) == [5, 1])
    }

    @Test func windowSelection() {
        let ws = [
            WindowInfo(windowId: 1, pid: 5, title: "iPhone 16", frame: Rect(x: 0, y: 0, width: 400, height: 900), layer: 0, onScreen: true),
            WindowInfo(windowId: 2, pid: 5, title: "iPad Pro", frame: Rect(x: 0, y: 0, width: 1000, height: 1300), layer: 0, onScreen: true),
            WindowInfo(windowId: 3, pid: 5, title: "menu", frame: Rect(x: 0, y: 0, width: 5000, height: 30), layer: 25, onScreen: true),
            WindowInfo(windowId: 4, pid: 6, title: "other", frame: Rect(x: 0, y: 0, width: 9000, height: 9000), layer: 0, onScreen: true),
        ]
        #expect(WindowInfo.select(ws, pid: 5, titleContains: nil)?.windowId == 2)
        #expect(WindowInfo.select(ws, pid: 5, titleContains: "iphone")?.windowId == 1)
        #expect(WindowInfo.select(ws, pid: 5, titleContains: "watch") == nil)
        #expect(WindowInfo.select(ws, pid: 99, titleContains: nil) == nil)
    }
}

@Suite struct UITargetTests {
    @Test func validation() throws {
        try UITarget(kind: .simulator).validate()
        try UITarget(kind: .app, bundleId: "com.apple.TextEdit").validate()
        try UITarget(kind: .app, pid: 12).validate()
        #expect(throws: APIError.self) { try UITarget(kind: .app).validate() }
        #expect(throws: APIError.self) { try UITarget(kind: .app, bundleId: "a.b", pid: 3).validate() }
        #expect(throws: APIError.self) { try UITarget(kind: .app, pid: -1).validate() }
        #expect(throws: APIError.self) { try UITarget(kind: .app, bundleId: "bad id").validate() }
    }

    @Test func keyAndModifierTables() throws {
        #expect(InputSynth.keyCodes["return"] == 0x24)
        #expect(try InputSynth.modifierFlags(["cmd", "Shift"]) == [.maskCommand, .maskShift])
        #expect(throws: APIError.self) { try InputSynth.modifierFlags(["hyper"]) }
    }
}

@Suite struct InputSafetyTests {
    func w(_ id: UInt32, pid: Int32, _ r: CGRect, layer: Int = 0, title: String? = nil) -> WindowInfo {
        WindowInfo(windowId: id, pid: pid, title: title, frame: Rect(r), layer: layer, onScreen: true)
    }

    @Test func hitTestFollowsFrontToBackOrder() {
        let target: Int32 = 5
        // Front to back: a menu-bar-like overlay of another app, a terminal window partly
        // covering the target, then the target window.
        let ws = [
            w(1, pid: 99, CGRect(x: 0, y: 0, width: 2000, height: 25), layer: 24),
            w(2, pid: 77, CGRect(x: 0, y: 100, width: 300, height: 300)),
            w(3, pid: target, CGRect(x: 0, y: 0, width: 800, height: 600)),
        ]
        #expect(WindowInfo.pointHitsTarget(CGPoint(x: 500, y: 300), pid: target, windows: ws))
        #expect(!WindowInfo.pointHitsTarget(CGPoint(x: 100, y: 200), pid: target, windows: ws), "covered by pid 77")
        #expect(!WindowInfo.pointHitsTarget(CGPoint(x: 1500, y: 300), pid: target, windows: ws), "outside every window")
        #expect(WindowInfo.pointHitsTarget(CGPoint(x: 500, y: 10), pid: target, windows: ws),
                "other apps' higher-layer windows are not treated as covering")
        // The target's own popup above another app's window counts.
        let menu = [w(4, pid: target, CGRect(x: 50, y: 150, width: 100, height: 100), layer: 101)] + ws
        #expect(WindowInfo.pointHitsTarget(CGPoint(x: 100, y: 200), pid: target, windows: menu))
    }

    @Test func windowTitlesFilledFromAccessibility() {
        // Without Screen Recording, CoreGraphics reports nil titles for other apps.
        let ws = [
            w(1, pid: 5, CGRect(x: 0, y: 0, width: 400, height: 900)),
            w(2, pid: 5, CGRect(x: 500, y: 0, width: 1000, height: 1300)),
            w(3, pid: 6, CGRect(x: 0, y: 0, width: 400, height: 900)),
        ]
        let ax: [(title: String?, frame: CGRect?)] = [
            ("iPad Pro", CGRect(x: 500.4, y: 0, width: 1000, height: 1300)),
            ("iPhone 16", CGRect(x: 0, y: 0, width: 400, height: 900)),
        ]
        let filled = WindowInfo.fillTitles(ws, pid: 5, axWindows: ax)
        #expect(filled.map(\.title) == ["iPhone 16", "iPad Pro", nil], "other pids untouched")
        #expect(WindowInfo.select(filled, pid: 5, titleContains: "iphone")?.windowId == 1)
        #expect(WindowInfo.select(ws, pid: 5, titleContains: "iphone") == nil, "the bug: nil titles never match")
        // Existing titles are kept.
        let titled = [w(1, pid: 5, CGRect(x: 0, y: 0, width: 400, height: 900), title: "CG title")]
        #expect(WindowInfo.fillTitles(titled, pid: 5, axWindows: ax).first?.title == "CG title")
    }

    @Test func titleFilterWithoutAnyTitlesIsReported() {
        let untitled = [w(1, pid: 5, CGRect(x: 0, y: 0, width: 400, height: 900)),
                        w(2, pid: 6, CGRect(x: 0, y: 0, width: 400, height: 900), title: "other app")]
        #expect(WindowInfo.titlesUnavailable(untitled, pid: 5, titleContains: "iPhone"))
        #expect(!WindowInfo.titlesUnavailable(untitled, pid: 5, titleContains: nil), "no filter, nothing to report")
        let titled = [w(1, pid: 5, CGRect(x: 0, y: 0, width: 400, height: 900), title: "iPad")]
        #expect(!WindowInfo.titlesUnavailable(titled, pid: 5, titleContains: "iPhone"), "titles known: a real 404")
        #expect(!WindowInfo.titlesUnavailable([], pid: 5, titleContains: "iPhone"), "no windows at all: a real 404")
    }

    @Test func pollStopsAtTimeoutOrSuccess() async throws {
        let n = Locked(0)
        let ok = try await UIController.poll(timeout: .seconds(2), interval: .milliseconds(1)) {
            n.withLock { $0 += 1; return $0 >= 3 }
        }
        #expect(ok)
        #expect(n.withLock { $0 } == 3)
        let start = ContinuousClock.now
        let never = try await UIController.poll(timeout: .milliseconds(50), interval: .milliseconds(5)) { false }
        #expect(!never)
        #expect(ContinuousClock.now - start < .seconds(2))
    }
}
