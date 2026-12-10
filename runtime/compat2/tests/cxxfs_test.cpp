// cxxfs_test.cpp - std::filesystem test for the compat2 libc++ shim (runtime/compat2/libcxxfs).
// Built on a Mac with the SDK (like an ordinary app); run natively for the expected output and under
// Darling with the shim. Deterministic output (sorted listings, relative names).
// SPDX-License-Identifier: MIT OR Apache-2.0
#include <algorithm>
#include <cstdlib>
#include <filesystem>
#include <fstream>
#include <iostream>
#include <string>
#include <vector>
#include <unistd.h>

namespace fs = std::filesystem;

static void show(const char* label, const fs::path& p) {
    std::cout << "path " << label << " '" << p.native() << "': filename='" << p.filename().native() << "' stem='"
              << p.stem().native() << "' ext='" << p.extension().native() << "' parent='" << p.parent_path().native()
              << "' rootdir='" << p.root_directory().native() << "' relative='" << p.relative_path().native()
              << "' abs=" << p.is_absolute() << "\n";
}

int main() {
    for (const char* s : {"/", "/a/b.txt", "a/b/", "rel", ".", "..", "/x/.profile", "dir/archive.tar.gz", "//double//slash", ""})
        show("", s);

    const char* t = std::getenv("TMPDIR");
    fs::path root = fs::path(t && *t ? t : "/tmp") / ("cxxfs-" + std::to_string(getpid()));
    std::error_code ec;
    fs::remove_all(root, ec);
    std::cout << "create_directories " << fs::create_directories(root / "a" / "b" / "c") << "\n";
    std::cout << "create_directories again " << fs::create_directories(root / "a" / "b" / "c") << "\n";
    std::cout << "create_directory new " << fs::create_directory(root / "d") << " existing " << fs::create_directory(root / "d") << "\n";
    std::ofstream(root / "a" / "one.txt") << "1234567";
    std::ofstream(root / "a" / "b" / "two.txt") << "22";
    std::ofstream(root / "top.txt") << "x";
    std::cout << "exists " << fs::exists(root / "a") << fs::exists(root / "nope") << " is_dir " << fs::is_directory(root / "a")
              << " is_file " << fs::is_regular_file(root / "top.txt") << " size " << fs::file_size(root / "a" / "one.txt") << "\n";
    fs::file_status st = fs::status(root / "nope", ec);
    std::cout << "status missing type=" << int(st.type()) << " ec=" << (ec ? ec.value() : 0) << "\n";

    std::vector<std::string> rec;
    for (auto& e : fs::recursive_directory_iterator(root))
        rec.push_back(fs::path(e.path().native().substr(root.native().size())).native() + (e.is_directory() ? "/" : "") +
                      (e.is_regular_file() ? "(f)" : ""));
    std::sort(rec.begin(), rec.end());
    std::cout << "recursive:";
    for (auto& s : rec) std::cout << " " << s;
    std::cout << "\n";

    std::vector<std::string> flat;
    for (auto& e : fs::directory_iterator(root)) flat.push_back(e.path().filename().native());
    std::sort(flat.begin(), flat.end());
    std::cout << "directory_iterator:";
    for (auto& s : flat) std::cout << " " << s;
    std::cout << "\n";

    int depthMax = 0;
    for (auto it = fs::recursive_directory_iterator(root); it != fs::recursive_directory_iterator(); ++it)
        depthMax = std::max(depthMax, it.depth());
    std::cout << "max depth " << depthMax << "\n";

    std::cout << "remove file " << fs::remove(root / "top.txt") << " again " << fs::remove(root / "top.txt") << "\n";
    try {
        fs::directory_iterator bad(root / "missing");
        std::cout << "no exception\n";
    } catch (const fs::filesystem_error& e) {
        std::cout << "filesystem_error code=" << e.code().value() << " path1=" << e.path1().filename().native() << "\n";
    }
    std::cout << "remove_all " << fs::remove_all(root) << " exists " << fs::exists(root) << "\n";
    std::cout << "remove_all missing " << fs::remove_all(root) << "\n";
    std::cout << "temp_directory_path nonempty " << !fs::temp_directory_path().empty() << " current_path abs "
              << fs::current_path().is_absolute() << "\n";
    return 0;
}
