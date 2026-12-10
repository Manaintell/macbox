// 02-cpp-cli: modern C++17 on macOS: std::thread/std::async, std::filesystem, std::regex,
// containers and algorithms, iostreams, exceptions, std::chrono, shared_ptr.
// Ends with "RESULT PASS" or "RESULT FAIL <n>".
#include <algorithm>
#include <atomic>
#include <chrono>
#include <condition_variable>
#include <cstdlib>
#include <filesystem>
#include <fstream>
#include <future>
#include <iostream>
#include <map>
#include <memory>
#include <mutex>
#include <numeric>
#include <regex>
#include <sstream>
#include <stdexcept>
#include <string>
#include <thread>
#include <unordered_map>
#include <vector>

namespace fs = std::filesystem;
static int failures = 0;

static void check(const std::string &name, bool ok) {
    std::cout << "CHECK " << name << " " << (ok ? "ok" : "FAIL") << "\n";
    if (!ok) ++failures;
}

struct Shape {
    virtual ~Shape() = default;
    virtual double area() const = 0;
};
struct Rect : Shape {
    double w, h;
    Rect(double w, double h) : w(w), h(h) {}
    double area() const override { return w * h; }
};
struct Circle : Shape {
    double r;
    explicit Circle(double r) : r(r) {}
    double area() const override { return 3.14159265358979 * r * r; }
};

int main() {
    std::cout << "02-cpp-cli __cplusplus=" << __cplusplus << "\n";

    // filesystem
    const char *t = std::getenv("TMPDIR");
    fs::path dir = fs::path(t && *t ? t : "/tmp") / "realapps-cpp";
    std::error_code ec;
    fs::remove_all(dir, ec);
    check("fs-create_directories", fs::create_directories(dir / "a" / "b"));
    for (int i = 0; i < 5; ++i) {
        std::ofstream(dir / "a" / ("f" + std::to_string(i) + ".txt")) << "value=" << i * i << "\n";
    }
    int count = 0;
    for (auto &e : fs::recursive_directory_iterator(dir)) if (e.is_regular_file()) ++count;
    check("fs-recursive_iterator", count == 5);
    std::ifstream in(dir / "a" / "f3.txt");
    std::string line;
    std::getline(in, line);
    check("ifstream-getline", line == "value=9");

    // regex
    std::regex re(R"(value=(\d+))");
    std::smatch m;
    check("regex", std::regex_match(line, m, re) && m[1] == "9");

    // threads + async + atomics
    std::atomic<long> counter{0};
    std::vector<std::thread> ts;
    for (int i = 0; i < 8; ++i) ts.emplace_back([&] { for (int k = 0; k < 10000; ++k) counter++; });
    for (auto &th : ts) th.join();
    check("std::thread-atomic", counter == 80000);
    auto fut = std::async(std::launch::async, [] {
        std::vector<int> v(1000);
        std::iota(v.begin(), v.end(), 1);
        return std::accumulate(v.begin(), v.end(), 0L);
    });
    check("std::async", fut.get() == 500500);
    std::mutex mu;
    std::condition_variable cv;
    bool ready = false;
    std::thread waiter([&] { std::unique_lock<std::mutex> lk(mu); cv.wait(lk, [&] { return ready; }); });
    { std::lock_guard<std::mutex> lk(mu); ready = true; }
    cv.notify_one();
    waiter.join();
    check("condition_variable", ready);

    // containers / algorithms / polymorphism
    std::map<std::string, int> wc;
    std::istringstream words("the quick brown fox jumps over the lazy dog the end");
    for (std::string w; words >> w;) wc[w]++;
    check("std::map-wordcount", wc["the"] == 3 && wc.size() == 9);
    std::unordered_map<int, std::string> um{{1, "one"}, {2, "two"}};
    check("unordered_map", um.at(2) == "two");
    std::vector<std::shared_ptr<Shape>> shapes{std::make_shared<Rect>(2, 3), std::make_shared<Circle>(1)};
    double total = 0;
    for (auto &s : shapes) total += s->area();
    check("virtual+shared_ptr", total > 9.14 && total < 9.15);
    std::vector<int> v{5, 3, 9, 1, 7};
    std::sort(v.begin(), v.end());
    check("std::sort", std::is_sorted(v.begin(), v.end()) && v.front() == 1);

    // exceptions
    bool caught = false;
    try { (void)um.at(42); } catch (const std::out_of_range &) { caught = true; }
    check("exceptions", caught);

    // chrono
    auto t0 = std::chrono::steady_clock::now();
    std::this_thread::sleep_for(std::chrono::milliseconds(20));
    auto ms = std::chrono::duration_cast<std::chrono::milliseconds>(std::chrono::steady_clock::now() - t0).count();
    check("chrono-sleep", ms >= 15);

    fs::remove_all(dir, ec);
    if (failures) std::cout << "RESULT FAIL " << failures << "\n"; else std::cout << "RESULT PASS\n";
    return failures ? 1 : 0;
}
