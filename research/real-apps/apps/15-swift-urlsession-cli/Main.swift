// 15-swift-urlsession-cli: URLSession from Swift with async/await against the same local
// server as 14 (default http://127.0.0.1:8765, or the first argument): Decodable responses,
// POST with an encoded body, status codes, bytes(for:) streaming. Ends with "RESULT PASS"/"FAIL n".
import Foundation

var failures = 0
func check(_ name: String, _ ok: Bool) {
    print("CHECK \(name) \(ok ? "ok" : "FAIL")")
    if !ok { failures += 1 }
}

struct Items: Decodable { let items: [Item] }
struct Item: Decodable { let id: Int; let name: String }
struct Echo: Decodable { let method: String; let received: Payload }
struct Payload: Codable { let hello: String; let n: Int }

@main
struct Main {
    static func main() async {
        let base = CommandLine.arguments.count > 1 ? CommandLine.arguments[1] : "http://127.0.0.1:8765"
        print("15-swift-urlsession-cli base=\(base)")
        let session = URLSession(configuration: .ephemeral)
        do {
            let (data, resp) = try await session.data(from: URL(string: base + "/api/items")!)
            let http = resp as? HTTPURLResponse
            check("get-status", http?.statusCode == 200)
            let items = try JSONDecoder().decode(Items.self, from: data)
            check("get-decodable", items.items.map(\.name) == ["alpha", "beta", "gamma"])

            var req = URLRequest(url: URL(string: base + "/api/echo")!)
            req.httpMethod = "POST"
            req.setValue("application/json", forHTTPHeaderField: "Content-Type")
            req.httpBody = try JSONEncoder().encode(Payload(hello: "darling", n: 3))
            let (edata, _) = try await session.data(for: req)
            let echo = try JSONDecoder().decode(Echo.self, from: edata)
            check("post-echo", echo.method == "POST" && echo.received.hello == "darling")

            let (_, r404) = try await session.data(from: URL(string: base + "/missing")!)
            check("status-404", (r404 as? HTTPURLResponse)?.statusCode == 404)

            let (bytes, _) = try await session.bytes(from: URL(string: base + "/blob")!)
            var n = 0
            for try await _ in bytes { n += 1 }
            check("bytes-stream", n == 65536)
        } catch {
            check("urlsession: \(error)", false)
        }
        print(failures == 0 ? "RESULT PASS" : "RESULT FAIL \(failures)")
        exit(failures == 0 ? 0 : 1)
    }
}
