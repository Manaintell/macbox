// Clean-room minimal `Dispatch` Swift overlay for Darling (macbox research/real-apps).
// Written from the public Swift API (names and signatures as documented for DispatchQueue,
// DispatchTime, DispatchQoS, DispatchWorkItemFlags, DispatchGroup and DispatchSemaphore);
// no Apple overlay source or binary is used. The types are not @frozen, so apps reach them
// through metadata accessors and value witnesses, and this layout only has to be self-consistent.
// QoS and work-item flags are accepted but not applied (blocks run on the queue as given).
// Not provided: DispatchQueue(label:...), DispatchWorkItem, DispatchSource, DispatchData, generic sync.
@_exported import Dispatch
import RealAppsDispatchShims

public struct DispatchTime: Comparable {
    public let rawValue: dispatch_time_t
    public init(rawValue: dispatch_time_t) { self.rawValue = rawValue }
    public static func now() -> DispatchTime { return DispatchTime(rawValue: realapps_dispatch_time(0, 0)) }
    public static let distantFuture = DispatchTime(rawValue: ~0)
    public init(uptimeNanoseconds: UInt64) { self.rawValue = realapps_dispatch_time(0, Int64(clamping: uptimeNanoseconds)) }
    public var uptimeNanoseconds: UInt64 { return rawValue }
    public static func < (a: DispatchTime, b: DispatchTime) -> Bool { return a.rawValue < b.rawValue }
}

public enum DispatchTimeInterval: Equatable {
    case seconds(Int), milliseconds(Int), microseconds(Int), nanoseconds(Int), never
    var nanos: Int64 {
        switch self {
        case .seconds(let s): return Int64(s) &* 1_000_000_000
        case .milliseconds(let m): return Int64(m) &* 1_000_000
        case .microseconds(let u): return Int64(u) &* 1_000
        case .nanoseconds(let n): return Int64(n)
        case .never: return Int64.max
        }
    }
}

public enum DispatchTimeoutResult { case success, timedOut }

public func + (time: DispatchTime, seconds: Double) -> DispatchTime {
    return DispatchTime(rawValue: realapps_dispatch_time(time.rawValue, Int64(seconds * 1_000_000_000)))
}
public func - (time: DispatchTime, seconds: Double) -> DispatchTime {
    return DispatchTime(rawValue: realapps_dispatch_time(time.rawValue, Int64(-seconds * 1_000_000_000)))
}
public func + (time: DispatchTime, interval: DispatchTimeInterval) -> DispatchTime {
    return DispatchTime(rawValue: realapps_dispatch_time(time.rawValue, interval.nanos))
}

public struct DispatchQoS: Equatable {
    public enum QoSClass {
        case background, utility, `default`, userInitiated, userInteractive, unspecified
    }
    public let qosClass: QoSClass
    public let relativePriority: Int
    public init(qosClass: QoSClass, relativePriority: Int) {
        self.qosClass = qosClass
        self.relativePriority = relativePriority
    }
    public static let background = DispatchQoS(qosClass: .background, relativePriority: 0)
    public static let utility = DispatchQoS(qosClass: .utility, relativePriority: 0)
    public static let `default` = DispatchQoS(qosClass: .default, relativePriority: 0)
    public static let userInitiated = DispatchQoS(qosClass: .userInitiated, relativePriority: 0)
    public static let userInteractive = DispatchQoS(qosClass: .userInteractive, relativePriority: 0)
    public static let unspecified = DispatchQoS(qosClass: .unspecified, relativePriority: 0)
}

extension DispatchQoS.QoSClass {
    var identifier: Int {  // values of qos_class_t
        switch self {
        case .userInteractive: return 0x21
        case .userInitiated: return 0x19
        case .default, .unspecified: return 0x15
        case .utility: return 0x11
        case .background: return 0x09
        }
    }
}

public struct DispatchWorkItemFlags: OptionSet {
    public let rawValue: UInt
    public init(rawValue: UInt) { self.rawValue = rawValue }
    public static let barrier = DispatchWorkItemFlags(rawValue: 0x1)
    public static let detached = DispatchWorkItemFlags(rawValue: 0x2)
    public static let assignCurrentContext = DispatchWorkItemFlags(rawValue: 0x4)
    public static let noQoS = DispatchWorkItemFlags(rawValue: 0x8)
    public static let inheritQoS = DispatchWorkItemFlags(rawValue: 0x10)
    public static let enforceQoS = DispatchWorkItemFlags(rawValue: 0x20)
}

extension DispatchQueue {
    public enum Attributes { case concurrent, initiallyInactive }
    public class var main: DispatchQueue { return realapps_main_queue() }
    public class func global(qos: DispatchQoS.QoSClass = .default) -> DispatchQueue {
        return realapps_global_queue(qos.identifier)
    }
    public func async(group: DispatchGroup? = nil, qos: DispatchQoS = .unspecified,
                      flags: DispatchWorkItemFlags = [], execute work: @escaping @convention(block) () -> Void) {
        if let g = group { realapps_group_async(g, self, work) } else { realapps_dispatch_async(self, work) }
    }
    public func asyncAfter(deadline: DispatchTime, qos: DispatchQoS = .unspecified,
                           flags: DispatchWorkItemFlags = [], execute work: @escaping @convention(block) () -> Void) {
        realapps_dispatch_after(deadline.rawValue, self, work)
    }
    public func sync(execute work: () -> Void) {
        withoutActuallyEscaping(work) { w in realapps_dispatch_sync(self, w) }
    }
}

extension DispatchGroup {
    public func wait(timeout: DispatchTime = .distantFuture) -> DispatchTimeoutResult {
        return realapps_group_wait(self, timeout.rawValue) == 0 ? .success : .timedOut
    }
    public func notify(qos: DispatchQoS = .unspecified, flags: DispatchWorkItemFlags = [], queue: DispatchQueue,
                       execute work: @escaping @convention(block) () -> Void) {
        realapps_group_notify(self, queue, work)
    }
}

extension DispatchSemaphore {
    public func wait(timeout: DispatchTime = .distantFuture) -> DispatchTimeoutResult {
        return realapps_sema_wait(self, timeout.rawValue) == 0 ? .success : .timedOut
    }
    @discardableResult public func signal() -> Int { return realapps_sema_signal(self) }
}
