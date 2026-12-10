import os

/// A tiny mutex-protected box. `OSAllocatedUnfairLock` is available on macOS 13+.
public final class Locked<Value: Sendable>: Sendable {
    private let lock: OSAllocatedUnfairLock<Value>

    public init(_ value: Value) {
        lock = OSAllocatedUnfairLock(initialState: value)
    }

    public func withLock<R: Sendable>(_ body: @Sendable (inout Value) throws -> R) rethrows -> R {
        try lock.withLock(body)
    }

    public var value: Value {
        lock.withLock { $0 }
    }
}
