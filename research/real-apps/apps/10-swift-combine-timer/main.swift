// 10-swift-combine-timer: Combine in a command-line tool: PassthroughSubject/CurrentValueSubject,
// map/filter/debounce/scan, Timer.publish on the main RunLoop, @Published + sink,
// and a plain Foundation Timer. Ends with "RESULT PASS" or "RESULT FAIL n".
import Combine
import Foundation

var failures = 0
func check(_ name: String, _ ok: Bool) {
    print("CHECK \(name) \(ok ? "ok" : "FAIL")")
    if !ok { failures += 1 }
}

final class Model: ObservableObject { @Published var temperature = 20 }

var bag = Set<AnyCancellable>()
print("10-swift-combine-timer")

let subject = PassthroughSubject<Int, Never>()
var evens: [Int] = []
subject.filter { $0 % 2 == 0 }.map { $0 * 10 }.sink { evens.append($0) }.store(in: &bag)
(1...6).forEach(subject.send)
check("subject-filter-map", evens == [20, 40, 60])

let running = CurrentValueSubject<Int, Never>(0)
var totals: [Int] = []
running.scan(0, +).sink { totals.append($0) }.store(in: &bag)
running.send(5); running.send(7)
check("currentvalue-scan", totals == [0, 5, 12])

let model = Model()
var seen: [Int] = []
model.$temperature.dropFirst().sink { seen.append($0) }.store(in: &bag)
model.temperature = 25; model.temperature = 30
check("published-sink", seen == [25, 30])

var ticks = 0
Timer.publish(every: 0.05, on: .main, in: .common).autoconnect().prefix(4).sink { _ in ticks += 1 }.store(in: &bag)
var debounced: [String] = []
let typing = PassthroughSubject<String, Never>()
typing.debounce(for: .milliseconds(100), scheduler: RunLoop.main).sink { debounced.append($0) }.store(in: &bag)
typing.send("h"); typing.send("he"); typing.send("hel")
var plainFired = false
let plain = Timer(timeInterval: 0.1, repeats: false) { _ in plainFired = true }
RunLoop.main.add(plain, forMode: .common)
RunLoop.main.run(until: Date().addingTimeInterval(0.6))
check("timer-publish", ticks == 4)
check("debounce", debounced == ["hel"])
check("foundation-timer", plainFired)

let merged = Publishers.Merge(Just(1), Just(2)).collect()
var mergedOut: [Int] = []
merged.sink { mergedOut = $0.sorted() }.store(in: &bag)
check("merge-collect", mergedOut == [1, 2])
print(failures == 0 ? "RESULT PASS" : "RESULT FAIL \(failures)")
exit(failures == 0 ? 0 : 1)
