import Foundation
import Testing
@testable import MacboxHostCore

@Suite struct UiNodeJSONTests {
    /// The exact key set of the Rust `macbox_core::UiNode` (crates/macbox-core/src/types.rs:169-185).
    static let rustKeys: Set<String> = ["role", "label", "identifier", "value", "frame", "enabled", "visible", "children"]

    @Test func encodesRustShape() throws {
        let n = UiNode(role: "Button", label: "OK", identifier: "ok-btn", value: nil,
                       frame: Rect(x: 1, y: 2, width: 3, height: 4), enabled: false, visible: true,
                       children: [UiNode(role: "StaticText", label: "OK")])
        let obj = try #require(try JSONSerialization.jsonObject(with: try JSON.encode(n)) as? [String: Any])
        #expect(Set(obj.keys).isSubset(of: Self.rustKeys))
        #expect(obj["value"] == nil, "nil optionals are omitted like serde skip_serializing_if")
        #expect(obj["enabled"] as? Bool == false)
        #expect(obj["visible"] as? Bool == true)
        let frame = try #require(obj["frame"] as? [String: Double])
        #expect(frame == ["x": 1, "y": 2, "width": 3, "height": 4])
        let kids = try #require(obj["children"] as? [[String: Any]])
        #expect(kids.count == 1)
        #expect(kids[0]["children"] == nil, "empty children omitted")
        #expect(kids[0]["enabled"] as? Bool == true, "enabled always emitted")
    }

    @Test func decodesRustDefaults() throws {
        // What serde would produce for a leaf with defaults elided.
        let n = try JSON.decode(UiNode.self, from: Data(#"{"role":"Other","frame":{"x":0,"y":0,"width":0,"height":0}}"#.utf8))
        #expect(n.enabled)
        #expect(n.visible)
        #expect(n.children.isEmpty)
        #expect(n.label == nil)
    }

    @Test func roundTrips() throws {
        let n = UiNode(role: "Window", label: "Main", frame: Rect(x: 0, y: 0, width: 100, height: 50),
                       children: [UiNode(role: "Button", identifier: "b", value: "1", enabled: false, visible: false)])
        #expect(try JSON.decode(UiNode.self, from: try JSON.encode(n)) == n)
    }
}

@Suite struct WireModelTests {
    func keys(_ v: some Encodable) throws -> Set<String> {
        let obj = try JSONSerialization.jsonObject(with: try JSON.encode(v)) as? [String: Any]
        return Set(obj?.keys.map { $0 } ?? [])
    }

    @Test func sessionRecordIsSnakeCase() throws {
        let s = SessionRecord(id: "ses_1", name: nil, imageId: "img_1", bundlePath: "/b", cpuCount: 2,
                              memoryBytes: 4 << 30, macAddress: "02:00:00:00:00:01")
        let k = try keys(s)
        #expect(k.isSuperset(of: ["id", "image_id", "bundle_path", "state", "cpu_count", "memory_bytes", "display",
                                  "mac_address", "has_saved_state", "created_at", "updated_at"]))
        #expect(!k.contains("imageId"))
        let back = try JSON.decode(SessionRecord.self, from: try JSON.encode(s))
        #expect(back.imageId == "img_1")
        #expect(back.state == .stopped)
    }

    @Test func errorEnvelopeShape() throws {
        let data = try JSON.encode(ErrorEnvelope(.vmLimit(2), requestId: "r1"))
        let obj = try #require(try JSONSerialization.jsonObject(with: data) as? [String: [String: String]])
        #expect(obj["error"] == ["code": "vm_limit_exceeded",
                                 "message": "at most 2 macOS VMs may run concurrently on this host",
                                 "request_id": "r1"])
    }

    @Test func requestBodiesDecodeFromSnakeCase() throws {
        let c = try JSON.decode(CreateSessionRequest.self,
                                from: Data(#"{"image_id":"img_x","cpu_count":2,"memory_bytes":4294967296,"display":{"width_pixels":1280,"height_pixels":800,"pixels_per_inch":110}}"#.utf8))
        #expect(c.imageId == "img_x")
        #expect(c.display?.widthPixels == 1280)
        let t = try JSON.decode(UITarget.self, from: Data(#"{"kind":"app","bundle_id":"com.apple.TextEdit"}"#.utf8))
        #expect(t.bundleId == "com.apple.TextEdit")
        #expect(t.kind == .app)
    }

    @Test func idsAndMACs() {
        let id = Ident.make("ses")
        #expect(id.hasPrefix("ses_"))
        #expect(Ident.isValid(id))
        #expect(!Ident.isValid("../etc"))
        #expect(!Ident.isValid("ABC"))
        #expect(!Ident.isValid("a"))
        for _ in 0..<50 {
            let m = MACAddress.random()
            #expect(MACAddress.isValid(m))
            let first = UInt8(m.prefix(2), radix: 16)!
            #expect(first & 0x02 == 0x02, "locally administered")
            #expect(first & 0x01 == 0, "unicast")
        }
        #expect(!MACAddress.isValid("zz:00:00:00:00:00"))
    }

    @Test func sessionStateSlots() {
        #expect(!SessionState.stopped.isActive)
        #expect(!SessionState.error.isActive)
        for s in [SessionState.starting, .running, .pausing, .paused, .resuming, .saving, .restoring, .stopping] {
            #expect(s.isActive, "\(s) holds a VM slot")
        }
        #expect(!SessionState.running.isTransitional)
        #expect(SessionState.saving.isTransitional)
    }
}
