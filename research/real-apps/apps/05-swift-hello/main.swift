// 05-swift-hello: Swift standard library only (no Foundation): structs, enums with payloads,
// protocols + generics, closures, String/Unicode, Dictionary/Set, Optional, error handling,
// classes with ARC/deinit. The smallest possible Swift-runtime probe.
// Ends with "RESULT PASS" or "RESULT FAIL n".
var failures = 0
func check(_ name: String, _ ok: Bool) {
    print("CHECK \(name) \(ok ? "ok" : "FAIL")")
    if !ok { failures += 1 }
}

protocol Shape { var area: Double { get } }
struct Square: Shape { let side: Double; var area: Double { side * side } }
struct Circle: Shape { let r: Double; var area: Double { 3.0 * r * r } }
enum Token: Equatable { case number(Int), op(Character), end }
enum ParseError: Error { case bad(String) }

func tokenize(_ s: String) throws -> [Token] {
    var out: [Token] = []
    var num = ""
    for ch in s {
        if ch.isNumber { num.append(ch); continue }
        if !num.isEmpty { out.append(.number(Int(num)!)); num = "" }
        if "+-*".contains(ch) { out.append(.op(ch)) } else if ch != " " { throw ParseError.bad(String(ch)) }
    }
    if !num.isEmpty { out.append(.number(Int(num)!)) }
    out.append(.end)
    return out
}

final class Tracker { static var alive = 0; init() { Tracker.alive += 1 }; deinit { Tracker.alive -= 1 } }
func largest<T: Comparable>(_ xs: [T]) -> T? { xs.max() }

print("05-swift-hello")
let shapes: [any Shape] = [Square(side: 2), Circle(r: 1)]
check("protocol-existential", shapes.map(\.area).reduce(0, +) == 7)
check("generics", largest([3, 9, 2]) == 9 && largest(["b", "a"]) == "b")
check("enum-payload", (try? tokenize("12 + 3")) == [.number(12), .op("+"), .number(3), .end])
do { _ = try tokenize("1 / 2"); check("throws", false) } catch ParseError.bad(let c) { check("throws", c == "/") } catch { check("throws", false) }
let word = "naïve café 👍🏽"
check("unicode-count", word.count == 12 && word.unicodeScalars.count == 13)
check("string-ops", word.uppercased().hasPrefix("NAÏVE") && word.split(separator: " ").count == 3)
var freq: [Character: Int] = [:]
for c in "mississippi" { freq[c, default: 0] += 1 }
check("dictionary", freq["s"] == 4 && freq["p"] == 2)
check("set", Set([1, 2, 2, 3]).count == 3)
let evens = (1...20).filter { $0 % 2 == 0 }.map { $0 * $0 }
check("closures", evens.reduce(0, +) == 1540)
do { let a = Tracker(); let b = Tracker(); _ = (a, b); check("arc-alive", Tracker.alive == 2) }
check("arc-deinit", Tracker.alive == 0)
let opt: Int? = Int("42")
check("optional", (opt ?? 0) + 1 == 43)
print(failures == 0 ? "RESULT PASS" : "RESULT FAIL \(failures)")
