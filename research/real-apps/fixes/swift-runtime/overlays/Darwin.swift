// Clean-room minimal `Darwin` Swift overlay for Darling (macbox research/real-apps).
// Written from the public Swift API only; no Apple SDK overlay source or binary is used.
// Apps built against the macOS SDK bind a few Swift-level Darwin symbols (for example the
// `stdout`/`stderr` globals used by `fflush(stdout)`). The C API itself comes from libSystem.
@_exported import Darwin

public var stdout: UnsafeMutablePointer<FILE> {
    get { return __stdoutp }
    set { __stdoutp = newValue }
}
public var stderr: UnsafeMutablePointer<FILE> {
    get { return __stderrp }
    set { __stderrp = newValue }
}
public var stdin: UnsafeMutablePointer<FILE> {
    get { return __stdinp }
    set { __stdinp = newValue }
}
public var errno: Int32 {
    get { return __error().pointee }
    set { __error().pointee = newValue }
}
