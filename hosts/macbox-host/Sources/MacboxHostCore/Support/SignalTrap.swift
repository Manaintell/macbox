import Foundation

/// Converts SIGTERM/SIGINT into a callback on a private queue. The first signal invokes
/// `onFirst`; any later signal invokes `onRepeat` (typically an immediate exit).
public final class SignalTrap: Sendable {
    private let queue = DispatchQueue(label: "macbox-host.signals")
    private let sources: Locked<[UncheckedSignalSource]> = Locked([])
    private let fired = Locked(false)

    struct UncheckedSignalSource: @unchecked Sendable { let source: DispatchSourceSignal }

    public init() {}

    public func install(_ signals: [Int32], onFirst: @escaping @Sendable (Int32) -> Void,
                        onRepeat: @escaping @Sendable (Int32) -> Void) {
        for sig in signals {
            signal(sig, SIG_IGN)
            let src = DispatchSource.makeSignalSource(signal: sig, queue: queue)
            src.setEventHandler { [fired] in
                let already = fired.withLock { v -> Bool in
                    defer { v = true }
                    return v
                }
                if already { onRepeat(sig) } else { onFirst(sig) }
            }
            src.resume()
            sources.withLock { $0.append(UncheckedSignalSource(source: src)) }
        }
    }
}
