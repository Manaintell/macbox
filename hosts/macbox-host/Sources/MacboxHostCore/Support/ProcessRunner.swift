import Foundation

public struct ProcessResult: Sendable, Equatable {
    public var exitCode: Int32
    public var stdout: Data
    public var stderr: Data

    public init(exitCode: Int32, stdout: Data = Data(), stderr: Data = Data()) {
        self.exitCode = exitCode
        self.stdout = stdout
        self.stderr = stderr
    }

    public var stdoutString: String { String(decoding: stdout, as: UTF8.self) }
    public var stderrString: String { String(decoding: stderr, as: UTF8.self) }
}

/// The environment handed to every child process (simctl, xcodebuild and everything a build
/// runs: script phases, package plugins, macros). The daemon's own secrets never reach them:
/// every `MACBOX_HOST_*` variable (the bearer token, its file path and daemon settings) is
/// removed. main.swift also unsets the token variables once they are loaded.
public enum ChildEnvironment {
    public static let strippedPrefix = "MACBOX_HOST_"

    public static func sanitized(_ env: [String: String] = ProcessInfo.processInfo.environment) -> [String: String] {
        env.filter { !$0.key.hasPrefix(strippedPrefix) }
    }
}

/// Abstraction over subprocess execution so simctl logic is unit-testable with fakes.
public protocol ProcessRunning: Sendable {
    /// Runs `executable` with an argv array (never a shell string). Throws `APIError.timeout`
    /// if the process outlives `timeout` (it is sent SIGTERM, then SIGKILL after 2 s).
    func run(_ executable: String, _ arguments: [String], timeout: Duration) async throws -> ProcessResult
}

public struct SystemProcessRunner: ProcessRunning {
    /// Output beyond this many bytes per stream is discarded (protects daemon memory).
    public var maxOutputBytes: Int

    public init(maxOutputBytes: Int = 64 << 20) {
        self.maxOutputBytes = maxOutputBytes
    }

    public func run(_ executable: String, _ arguments: [String], timeout: Duration) async throws -> ProcessResult {
        let process = Process()
        process.executableURL = URL(fileURLWithPath: executable)
        process.arguments = arguments
        process.standardInput = FileHandle.nullDevice
        process.environment = ChildEnvironment.sanitized()
        let outPipe = Pipe(), errPipe = Pipe()
        process.standardOutput = outPipe
        process.standardError = errPipe

        let cap = maxOutputBytes
        // Drain both pipes concurrently on background threads; otherwise a child writing
        // more than the pipe buffer (64 KiB) to either stream deadlocks.
        // Blocking reads run on GCD threads, never on the Swift cooperative pool.
        let outHandle = UncheckedBox(outPipe.fileHandleForReading)
        let errHandle = UncheckedBox(errPipe.fileHandleForReading)
        let outTask = Task { await Self.drainOffPool(outHandle, cap: cap) }
        let errTask = Task { await Self.drainOffPool(errHandle, cap: cap) }

        let exit = Locked<CheckedContinuation<Int32, Never>?>(nil)
        let launchError = Locked<String?>(nil)
        let status: Int32 = try await withTaskCancellationHandler {
            try await withThrowingTaskGroup(of: Int32?.self) { group in
                group.addTask {
                    await withCheckedContinuation { (cont: CheckedContinuation<Int32, Never>) in
                        exit.withLock { $0 = cont }
                        process.terminationHandler = { p in
                            exit.withLock { $0?.resume(returning: p.terminationStatus); $0 = nil }
                        }
                        do {
                            try process.run()
                        } catch {
                            launchError.withLock { $0 = error.localizedDescription }
                            // Close our write ends so the drain tasks see EOF.
                            try? outPipe.fileHandleForWriting.close()
                            try? errPipe.fileHandleForWriting.close()
                            exit.withLock { $0?.resume(returning: -1); $0 = nil }
                        }
                    }
                }
                group.addTask {
                    try? await Task.sleep(for: timeout)
                    return nil
                }
                defer { group.cancelAll() }
                let first = try await group.next() ?? nil
                if let code = first {
                    return code
                }
                Self.terminate(process)
                throw APIError.timeout("\((executable as NSString).lastPathComponent) \(arguments.first ?? "") timed out after \(timeout)")
            }
        } onCancel: {
            Self.terminate(process)
        }
        if let why = launchError.value {
            _ = await outTask.value
            _ = await errTask.value
            throw APIError.unavailable("tool_unavailable", "cannot execute \(executable): \(why)")
        }
        let out = await outTask.value
        let err = await errTask.value
        return ProcessResult(exitCode: status, stdout: out, stderr: err)
    }

    static func terminate(_ process: Process) {
        guard process.isRunning else { return }
        process.terminate()
        let pid = process.processIdentifier
        DispatchQueue.global().asyncAfter(deadline: .now() + 2) {
            if process.isRunning { kill(pid, SIGKILL) }
        }
    }

    static func drainOffPool(_ handle: UncheckedBox<FileHandle>, cap: Int) async -> Data {
        await withCheckedContinuation { (cont: CheckedContinuation<Data, Never>) in
            DispatchQueue.global(qos: .utility).async {
                cont.resume(returning: drain(handle.value, cap: cap))
            }
        }
    }

    static func drain(_ handle: FileHandle, cap: Int) -> Data {
        var out = Data()
        while true {
            let chunk = handle.availableData
            if chunk.isEmpty { break }
            if out.count < cap { out.append(chunk.prefix(cap - out.count)) }
        }
        return out
    }
}
