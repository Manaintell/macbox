import CoreGraphics
import Foundation

/// Synthesised input through the HID event tap (requires Accessibility permission).
/// Events go to whatever is under the cursor / frontmost, so callers activate the target
/// first. The shared cursor moves — a known trade-off vs. private per-pid posting APIs.
public enum InputSynth {
    public static func click(at p: CGPoint, clickCount: Int = 1) async throws {
        guard let src = CGEventSource(stateID: .hidSystemState) else { throw APIError.internalError("no event source") }
        post(CGEvent(mouseEventSource: src, mouseType: .mouseMoved, mouseCursorPosition: p, mouseButton: .left))
        try await Task.sleep(for: .milliseconds(30))
        for n in 1...max(1, clickCount) {
            let down = CGEvent(mouseEventSource: src, mouseType: .leftMouseDown, mouseCursorPosition: p, mouseButton: .left)
            let up = CGEvent(mouseEventSource: src, mouseType: .leftMouseUp, mouseCursorPosition: p, mouseButton: .left)
            down?.setIntegerValueField(.mouseEventClickState, value: Int64(n))
            up?.setIntegerValueField(.mouseEventClickState, value: Int64(n))
            post(down)
            try await Task.sleep(for: .milliseconds(40))
            post(up)
            try await Task.sleep(for: .milliseconds(40))
        }
    }

    /// `beforeChunk` runs before each chunk is posted (used to stop if the target lost focus).
    public static func type(_ text: String, beforeChunk: (() async throws -> Void)? = nil) async throws {
        guard let src = CGEventSource(stateID: .hidSystemState) else { throw APIError.internalError("no event source") }
        for chunk in Geometry.chunkUTF16(text) {
            try await beforeChunk?()
            let units = Array(chunk.utf16)
            for keyDown in [true, false] {
                let e = CGEvent(keyboardEventSource: src, virtualKey: 0, keyDown: keyDown)
                units.withUnsafeBufferPointer { e?.keyboardSetUnicodeString(stringLength: $0.count, unicodeString: $0.baseAddress) }
                post(e)
            }
            try await Task.sleep(for: .milliseconds(15))
        }
    }

    /// Named keys → macOS virtual key codes (HIToolbox/Events.h, ANSI layout).
    public static let keyCodes: [String: CGKeyCode] = [
        "return": 0x24, "enter": 0x4C, "tab": 0x30, "space": 0x31, "delete": 0x33, "forward_delete": 0x75,
        "escape": 0x35, "left": 0x7B, "right": 0x7C, "down": 0x7D, "up": 0x7E, "home": 0x73, "end": 0x77,
        "page_up": 0x74, "page_down": 0x79,
        "a": 0x00, "c": 0x08, "v": 0x09, "x": 0x07, "z": 0x06, "h": 0x04, "l": 0x25, "s": 0x01, "w": 0x0D, "q": 0x0C,
    ]

    public static func modifierFlags(_ names: [String]) throws -> CGEventFlags {
        var f: CGEventFlags = []
        for n in names {
            switch n.lowercased() {
            case "cmd", "command": f.insert(.maskCommand)
            case "shift": f.insert(.maskShift)
            case "alt", "option": f.insert(.maskAlternate)
            case "ctrl", "control": f.insert(.maskControl)
            case "fn": f.insert(.maskSecondaryFn)
            default: throw APIError.badRequest("unknown modifier \(n)")
            }
        }
        return f
    }

    public static func key(_ name: String, modifiers: [String]) async throws {
        guard let code = keyCodes[name.lowercased()] else {
            throw APIError.badRequest("unknown key \(name); known: \(keyCodes.keys.sorted().joined(separator: ", "))")
        }
        let flags = try modifierFlags(modifiers)
        guard let src = CGEventSource(stateID: .hidSystemState) else { throw APIError.internalError("no event source") }
        for down in [true, false] {
            let e = CGEvent(keyboardEventSource: src, virtualKey: code, keyDown: down)
            e?.flags = flags
            post(e)
            try await Task.sleep(for: .milliseconds(20))
        }
    }

    static func post(_ e: CGEvent?) {
        e?.post(tap: .cghidEventTap)
    }
}
