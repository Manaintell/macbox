// 06-swiftpm-cli: a SwiftPM command-line tool: Codable JSON, Foundation (FileManager, Date,
// URL, JSONEncoder date strategies), async/await with a TaskGroup and an actor, Dispatch.
// Ends with "RESULT PASS" or "RESULT FAIL n".
import Foundation

var failures = 0
func check(_ name: String, _ ok: Bool) {
    print("CHECK \(name) \(ok ? "ok" : "FAIL")")
    if !ok { failures += 1 }
}

struct TodoItem: Codable, Equatable {
    enum Priority: String, Codable { case low, normal, high }
    var id: UUID
    var title: String
    var done: Bool
    var priority: Priority
    var due: Date?
    var tags: [String]
}

struct TodoList: Codable { var owner: String; var items: [TodoItem] }

actor Counter {
    private(set) var value = 0
    func add(_ n: Int) { value += n }
}

func slowSquare(_ n: Int) async -> Int {
    try? await Task.sleep(nanoseconds: 5_000_000)
    return n * n
}

@main
struct SwiftPMCli {
    static func main() async {
        print("06-swiftpm-cli \(ProcessInfo.processInfo.operatingSystemVersionString)")
        let list = TodoList(owner: "dev", items: [
            TodoItem(id: UUID(), title: "Write corpus", done: true, priority: .high, due: Date(timeIntervalSince1970: 1_700_000_000), tags: ["work"]),
            TodoItem(id: UUID(), title: "Run in Darling", done: false, priority: .normal, due: nil, tags: []),
        ])
        let enc = JSONEncoder()
        enc.outputFormatting = [.prettyPrinted, .sortedKeys]
        enc.dateEncodingStrategy = .iso8601
        let dec = JSONDecoder()
        dec.dateDecodingStrategy = .iso8601
        do {
            let data = try enc.encode(list)
            check("codable-encode", String(decoding: data, as: UTF8.self).contains("\"priority\" : \"high\""))
            let back = try dec.decode(TodoList.self, from: data)
            check("codable-roundtrip", back.items == list.items)
            let url = FileManager.default.temporaryDirectory.appendingPathComponent("realapps-todo.json")
            try data.write(to: url, options: .atomic)
            let again = try dec.decode(TodoList.self, from: Data(contentsOf: url))
            check("file-roundtrip", again.items.count == 2)
            try FileManager.default.removeItem(at: url)
            check("filemanager-remove", !FileManager.default.fileExists(atPath: url.path))
        } catch {
            check("codable: \(error)", false)
        }
        let bad = Data("{\"owner\": 1}".utf8)
        check("decode-error", (try? dec.decode(TodoList.self, from: bad)) == nil)

        // async/await
        let squares = await withTaskGroup(of: Int.self) { group -> [Int] in
            for i in 1...10 { group.addTask { await slowSquare(i) } }
            var all: [Int] = []
            for await v in group { all.append(v) }
            return all.sorted()
        }
        check("taskgroup", squares.reduce(0, +) == 385)
        let counter = Counter()
        await withTaskGroup(of: Void.self) { g in for _ in 0..<50 { g.addTask { await counter.add(2) } } }
        check("actor", await counter.value == 100)
        let viaContinuation: String = await withCheckedContinuation { cont in
            DispatchQueue.global().asyncAfter(deadline: .now() + 0.02) { cont.resume(returning: "dispatched") }
        }
        check("continuation+dispatch", viaContinuation == "dispatched")

        let fmt = DateFormatter()
        fmt.locale = Locale(identifier: "en_US_POSIX")
        fmt.timeZone = TimeZone(identifier: "UTC")
        fmt.dateFormat = "yyyy-MM-dd"
        check("dateformatter", fmt.string(from: Date(timeIntervalSince1970: 0)) == "1970-01-01")
        check("url-components", URLComponents(string: "http://localhost:8080/a?x=1")?.queryItems?.first?.value == "1")
        print(failures == 0 ? "RESULT PASS" : "RESULT FAIL \(failures)")
        exit(failures == 0 ? 0 : 1)
    }
}
