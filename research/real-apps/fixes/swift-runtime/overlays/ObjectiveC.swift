// Clean-room minimal `ObjectiveC` Swift overlay for Darling (macbox research/real-apps).
// Written from the public Swift API only; no Apple SDK overlay source or binary is used.
// Provides ObjCBool, Selector, NSObject's Equatable/Hashable conformance and
// autoreleasepool(invoking:), the pieces Swift apps most often bind from this overlay.
// Layouts follow the public declarations for x86_64 macOS: BOOL is `signed char`, SEL is a pointer.
@_exported import ObjectiveC

@frozen
public struct ObjCBool: ExpressibleByBooleanLiteral, CustomStringConvertible {
    @usableFromInline var _value: Int8
    @_transparent public init(_ value: Bool) { _value = value ? 1 : 0 }
    @_transparent public init(booleanLiteral value: Bool) { self.init(value) }
    @_transparent public var boolValue: Bool { return _value != 0 }
    public var description: String { return boolValue.description }
}

@_transparent public func _convertBoolToObjCBool(_ x: Bool) -> ObjCBool { return ObjCBool(x) }
@_transparent public func _convertObjCBoolToBool(_ x: ObjCBool) -> Bool { return x.boolValue }

@frozen
public struct Selector: ExpressibleByStringLiteral, Equatable, Hashable, CustomStringConvertible {
    @usableFromInline var ptr: OpaquePointer
    public init(_ str: String) { self = str.withCString { sel_registerName($0) } }
    public init(stringLiteral value: String) { self.init(value) }
    public var description: String { return String(cString: sel_getName(self)) }
    public static func == (a: Selector, b: Selector) -> Bool { return a.ptr == b.ptr }
    public func hash(into hasher: inout Hasher) { hasher.combine(UnsafeRawPointer(ptr)) }
}

@frozen
public struct NSZone { @usableFromInline var pointer: OpaquePointer }

@_silgen_name("objc_autoreleasePoolPush")
internal func _realapps_poolPush() -> UnsafeMutableRawPointer?
@_silgen_name("objc_autoreleasePoolPop")
internal func _realapps_poolPop(_ p: UnsafeMutableRawPointer?)

public func autoreleasepool<Result>(invoking body: () throws -> Result) rethrows -> Result {
    let pool = _realapps_poolPush()
    defer { _realapps_poolPop(pool) }
    return try body()
}

extension NSObject: Equatable, Hashable {
    public static func == (lhs: NSObject, rhs: NSObject) -> Bool {
        return lhs.isEqual(rhs)
    }
    @nonobjc public var hashValue: Int { return self.hash }
    public func hash(into hasher: inout Hasher) { hasher.combine(self.hash) }
    public func _rawHashValue(seed: Int) -> Int { return self.hash._rawHashValue(seed: seed) }
}
