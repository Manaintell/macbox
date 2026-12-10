import ApplicationServices
import Foundation

/// `AccessibilityElement` over a live `AXUIElement`. Synchronous IPC to the target app;
/// only call from the UI controller's serial queue.
public struct SystemAXElement: AccessibilityElement {
    public let element: AXUIElement

    public init(_ element: AXUIElement) {
        self.element = element
    }

    public static func application(pid: pid_t) -> SystemAXElement {
        SystemAXElement(AXUIElementCreateApplication(pid))
    }

    /// Bound every AX IPC call so a hung target app cannot wedge the daemon.
    public static func setGlobalMessagingTimeout(seconds: Float) {
        AXUIElementSetMessagingTimeout(AXUIElementCreateSystemWide(), seconds)
    }

    static let attributeNames: [String] = [
        kAXRoleAttribute, kAXSubroleAttribute, kAXTitleAttribute, kAXDescriptionAttribute,
        kAXIdentifierAttribute, kAXValueAttribute, kAXPositionAttribute, kAXSizeAttribute,
        kAXEnabledAttribute, kAXHiddenAttribute,
    ]

    public func attributes() -> AXAttributes {
        var raw: CFArray?
        let err = AXUIElementCopyMultipleAttributeValues(element, Self.attributeNames as CFArray,
                                                         AXCopyMultipleAttributeOptions(rawValue: 0), &raw)
        guard err == .success, let arr = raw as? [AnyObject], arr.count == Self.attributeNames.count else {
            return AXAttributes()
        }
        func v(_ i: Int) -> CFTypeRef? {
            let o = arr[i] as CFTypeRef
            if CFGetTypeID(o) == AXValueGetTypeID(), AXValueGetType(o as! AXValue) == .axError { return nil }
            return o
        }
        var a = AXAttributes()
        a.role = v(0) as? String
        a.subrole = v(1) as? String
        a.title = Self.string(v(2))
        a.axDescription = Self.string(v(3))
        a.identifier = v(4) as? String
        a.value = Self.string(v(5))
        if let p = Self.point(v(6)), let s = Self.size(v(7)) {
            a.frame = CGRect(origin: p, size: s)
        }
        a.enabled = Self.bool(v(8))
        a.hidden = Self.bool(v(9))
        return a
    }

    public func children() -> [SystemAXElement] {
        var raw: CFTypeRef?
        guard AXUIElementCopyAttributeValue(element, kAXChildrenAttribute as CFString, &raw) == .success,
              let kids = raw as? [AXUIElement] else { return [] }
        return kids.map(SystemAXElement.init)
    }

    public func perform(_ action: String) -> Bool {
        AXUIElementPerformAction(element, action as CFString) == .success
    }

    public func focus() -> Bool {
        AXUIElementSetAttributeValue(element, kAXFocusedAttribute as CFString, kCFBooleanTrue) == .success
    }

    public func setFrontmost() -> Bool {
        AXUIElementSetAttributeValue(element, kAXFrontmostAttribute as CFString, kCFBooleanTrue) == .success
    }

    /// Reads `AXFrontmost` back from the application element. The target app answers
    /// this itself over AX IPC, so unlike `NSWorkspace.frontmostApplication` it does not
    /// depend on this daemon's run loop delivering workspace notifications.
    public func isFrontmost() -> Bool {
        var raw: CFTypeRef?
        guard AXUIElementCopyAttributeValue(element, kAXFrontmostAttribute as CFString, &raw) == .success else { return false }
        return Self.bool(raw) ?? false
    }

    public func windows() -> [SystemAXElement] {
        var raw: CFTypeRef?
        guard AXUIElementCopyAttributeValue(element, kAXWindowsAttribute as CFString, &raw) == .success,
              let ws = raw as? [AXUIElement] else { return [] }
        return ws.map(SystemAXElement.init)
    }

    // MARK: CF → Swift conversions

    /// Strings, numbers, booleans, attributed strings and URLs become strings; geometry
    /// values and element references are dropped.
    static func string(_ v: CFTypeRef?) -> String? {
        guard let v else { return nil }
        let t = CFGetTypeID(v)
        if t == CFStringGetTypeID() { return v as? String }
        if t == CFBooleanGetTypeID() { return CFBooleanGetValue((v as! CFBoolean)) ? "true" : "false" }
        if t == CFNumberGetTypeID() { return (v as? NSNumber)?.stringValue }
        if t == CFAttributedStringGetTypeID() { return (v as? NSAttributedString)?.string }
        if t == CFURLGetTypeID() { return (v as? URL)?.absoluteString }
        return nil
    }

    static func bool(_ v: CFTypeRef?) -> Bool? {
        guard let v else { return nil }
        if CFGetTypeID(v) == CFBooleanGetTypeID() { return CFBooleanGetValue((v as! CFBoolean)) }
        return (v as? NSNumber)?.boolValue
    }

    static func point(_ v: CFTypeRef?) -> CGPoint? {
        guard let v, CFGetTypeID(v) == AXValueGetTypeID() else { return nil }
        var p = CGPoint.zero
        return AXValueGetValue(v as! AXValue, .cgPoint, &p) ? p : nil
    }

    static func size(_ v: CFTypeRef?) -> CGSize? {
        guard let v, CFGetTypeID(v) == AXValueGetTypeID() else { return nil }
        var s = CGSize.zero
        return AXValueGetValue(v as! AXValue, .cgSize, &s) ? s : nil
    }
}
