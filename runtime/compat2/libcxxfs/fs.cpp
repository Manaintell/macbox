// fs.cpp - std::filesystem operations for Darling's libc++ (macbox compat2).
// SPDX-License-Identifier: Apache-2.0 WITH LLVM-exception
//
// Darling v0.1.20260608 ships a libc++.1.dylib that predates std::filesystem: binaries built with
// a current SDK import std::__1::__fs::filesystem::* from /usr/lib/libc++.1.dylib and fail to load.
// This file implements the out-of-line part of std::filesystem on POSIX calls. It is compiled
// against the libc++ headers of the SDK the apps are built with (they define the classes and the
// ABI; libc++ is Apache-2.0 WITH LLVM-exception), and the implementation is macbox's own, written
// to the C++17 specification and libc++'s documented behaviour. It is linked into a shim
// libc++.1.dylib that re-exports Darling's original library (see build-mac.sh, install.sh).
//
// Provided (the 8 imported by research/real-apps app 02 are marked *):
//   path: __filename*, __root_directory*, __compare, __root_name, __root_path_raw, __relative_path,
//         __parent_path, __stem, __extension
//   __status*, __symlink_status, __file_size, __create_directory, __create_directories*,
//   __remove, __remove_all*, __current_path (get), __temp_directory_path
//   directory_entry::__do_refresh; filesystem_error (key function, __create_what)
//   directory_iterator (ctor, __increment, __dereference)
//   recursive_directory_iterator (ctor*, __increment*, __dereference*, __pop, __advance, __try_recursion)
#include <filesystem>
#include <memory>
#include <string>
#include <system_error>
#include <vector>
#include <dirent.h>
#include <errno.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>

_LIBCPP_BEGIN_NAMESPACE_FILESYSTEM

namespace {

error_code errno_code(int e) { return error_code(e, generic_category()); }

file_type type_from_mode(mode_t m) {
    switch (m & S_IFMT) {
    case S_IFREG: return file_type::regular;
    case S_IFDIR: return file_type::directory;
    case S_IFLNK: return file_type::symlink;
    case S_IFBLK: return file_type::block;
    case S_IFCHR: return file_type::character;
    case S_IFIFO: return file_type::fifo;
    case S_IFSOCK: return file_type::socket;
    default: return file_type::unknown;
    }
}

file_status status_from_stat(const struct stat& st) {
    return file_status(type_from_mode(st.st_mode), static_cast<perms>(st.st_mode) & perms::mask);
}

// stat or lstat with libc++'s error conventions: a missing file is file_type::not_found (and the
// error is still reported through ec); other errors give file_type::none and throw without ec.
file_status stat_impl(const path& p, error_code* ec, bool follow, const char* what, struct stat* out = nullptr) {
    struct stat st;
    int rc = follow ? ::stat(p.c_str(), &st) : ::lstat(p.c_str(), &st);
    if (rc == -1) {
        int e = errno;
        if (ec) *ec = errno_code(e);
        if (e == ENOENT || e == ENOTDIR) return file_status(file_type::not_found);
        if (!ec) __throw_filesystem_error(what, p, errno_code(e));
        return file_status(file_type::none);
    }
    if (ec) ec->clear();
    if (out) *out = st;
    return status_from_stat(st);
}

// Reports an error: sets ec, or throws filesystem_error when ec is null.
template <class T>
T fail(error_code* ec, const char* what, const path& p, error_code err, T value) {
    if (ec) {
        *ec = err;
        return value;
    }
    __throw_filesystem_error(what, p, err);
}

// --- POSIX path decomposition. Elements: [root-directory] filename* [empty if trailing '/'].
struct Elem { size_t pos, len; bool root; };

std::vector<Elem> split(const std::string& s) {
    std::vector<Elem> out;
    size_t i = 0, n = s.size();
    if (n && s[0] == '/') {
        out.push_back({0, 1, true});
        while (i < n && s[i] == '/') i++;
    }
    while (i < n) {
        size_t j = i;
        while (j < n && s[j] != '/') j++;
        out.push_back({i, j - i, false});
        if (j == n) break;
        while (j < n && s[j] == '/') j++;
        if (j == n) out.push_back({n, 0, false}); // trailing separator: empty filename
        i = j;
    }
    return out;
}

} // namespace

// ------------------------------------------------------------------------------------------------
// path

path::__string_view path::__root_name() const { return __string_view(); } // POSIX has no root-name

path::__string_view path::__root_directory() const {
    if (!__pn_.empty() && __pn_[0] == '/') return __string_view(__pn_.data(), 1);
    return __string_view();
}

path::__string_view path::__root_path_raw() const { return __root_directory(); }

path::__string_view path::__relative_path() const {
    size_t i = 0;
    while (i < __pn_.size() && __pn_[i] == '/') i++;
    return __string_view(__pn_.data() + i, __pn_.size() - i);
}

path::__string_view path::__filename() const {
    std::vector<Elem> e = split(__pn_);
    if (e.empty() || e.back().root) return __string_view();
    return __string_view(__pn_.data() + e.back().pos, e.back().len);
}

path::__string_view path::__parent_path() const {
    if (__pn_.empty()) return __string_view();
    std::vector<Elem> e = split(__pn_);
    bool hasRelative = false;
    for (const Elem& x : e) if (!x.root) hasRelative = true;
    if (!hasRelative) return __string_view(__pn_); // root only
    if (e.size() == 1) return __string_view();     // a single relative element
    const Elem& prev = e[e.size() - 2];
    return __string_view(__pn_.data(), prev.pos + prev.len);
}

int path::__compare(__string_view other) const {
    // element-wise comparison (C++17 [fs.path.compare]): root directory first, then each element
    std::string a(__pn_), b(other);
    std::vector<Elem> ea = split(a), eb = split(b);
    size_t i = 0;
    for (; i < ea.size() && i < eb.size(); i++) {
        if (ea[i].root != eb[i].root) return ea[i].root ? 1 : -1;
        int c = a.compare(ea[i].pos, ea[i].len, b, eb[i].pos, eb[i].len);
        if (c) return c < 0 ? -1 : 1;
    }
    if (i < ea.size()) return 1;
    if (i < eb.size()) return -1;
    return 0;
}

path::__string_view path::__stem() const {
    __string_view f = __filename();
    if (f == "." || f == "..") return f;
    size_t dot = f.rfind('.');
    if (dot == __string_view::npos || dot == 0) return f;
    return f.substr(0, dot);
}

path::__string_view path::__extension() const {
    __string_view f = __filename();
    if (f == "." || f == "..") return __string_view();
    size_t dot = f.rfind('.');
    if (dot == __string_view::npos || dot == 0) return __string_view();
    return f.substr(dot);
}

// ------------------------------------------------------------------------------------------------
// filesystem_error

filesystem_error::~filesystem_error() {}

void filesystem_error::__create_what(int num_paths) {
    std::string w = "filesystem error: ";
    w += system_error::what();
    if (num_paths >= 1) w += " [" + __storage_->__p1_.native() + "]";
    if (num_paths >= 2) w += " [" + __storage_->__p2_.native() + "]";
    __storage_->__what_ = w;
}

// ------------------------------------------------------------------------------------------------
// operations

file_status __status(const path& p, error_code* ec) {
    return stat_impl(p, ec, true, "in status: failed to determine attributes for the specified path");
}

file_status __symlink_status(const path& p, error_code* ec) {
    return stat_impl(p, ec, false, "in symlink_status: failed to determine attributes for the specified path");
}

uintmax_t __file_size(const path& p, error_code* ec) {
    struct stat st;
    error_code m;
    file_status s = stat_impl(p, &m, true, "", &st);
    if (m) return fail<uintmax_t>(ec, "in file_size", p, m, uintmax_t(-1));
    if (!is_regular_file(s)) {
        error_code e = is_directory(s) ? make_error_code(errc::is_a_directory) : make_error_code(errc::not_supported);
        return fail<uintmax_t>(ec, "in file_size", p, e, uintmax_t(-1));
    }
    if (ec) ec->clear();
    return static_cast<uintmax_t>(st.st_size);
}

bool __create_directory(const path& p, error_code* ec) {
    if (::mkdir(p.c_str(), 0777) == 0) {
        if (ec) ec->clear();
        return true;
    }
    int e = errno;
    if (e == EEXIST) {
        error_code m;
        if (is_directory(stat_impl(p, &m, true, ""))) {
            if (ec) ec->clear();
            return false;
        }
    }
    return fail<bool>(ec, "in create_directory", p, errno_code(e), false);
}

bool __create_directories(const path& p, error_code* ec) {
    error_code m;
    file_status st = stat_impl(p, &m, true, "");
    if (is_directory(st)) {
        if (ec) ec->clear();
        return false;
    }
    if (exists(st)) return fail<bool>(ec, "in create_directories", p, make_error_code(errc::file_exists), false);
    path parent = p.parent_path();
    if (!parent.empty()) {
        file_status pst = stat_impl(parent, &m, true, "");
        if (!status_known(pst)) return fail<bool>(ec, "in create_directories", p, m, false);
        if (!exists(pst)) {
            if (parent == p) return fail<bool>(ec, "in create_directories", p, make_error_code(errc::invalid_argument), false);
            error_code pe;
            __create_directories(parent, &pe);
            if (pe) return fail<bool>(ec, "in create_directories", parent, pe, false);
        } else if (!is_directory(pst)) {
            return fail<bool>(ec, "in create_directories", p, make_error_code(errc::not_a_directory), false);
        }
    }
    return __create_directory(p, ec);
}

bool __remove(const path& p, error_code* ec) {
    if (::remove(p.c_str()) == -1) {
        int e = errno;
        if (e != ENOENT) return fail<bool>(ec, "in remove", p, errno_code(e), false);
        if (ec) ec->clear();
        return false;
    }
    if (ec) ec->clear();
    return true;
}

namespace {
uintmax_t remove_all_impl(const path& p, error_code& ec) {
    struct stat st;
    if (::lstat(p.c_str(), &st) == -1) {
        if (errno != ENOENT && errno != ENOTDIR) ec = errno_code(errno);
        return 0;
    }
    uintmax_t count = 0;
    if (S_ISDIR(st.st_mode)) {
        DIR* d = ::opendir(p.c_str());
        if (!d) {
            ec = errno_code(errno);
            return 0;
        }
        std::vector<std::string> names;
        while (struct dirent* de = ::readdir(d)) {
            if (!strcmp(de->d_name, ".") || !strcmp(de->d_name, "..")) continue;
            names.push_back(de->d_name);
        }
        ::closedir(d);
        for (const std::string& n : names) {
            count += remove_all_impl(p / n, ec);
            if (ec) return count;
        }
    }
    if (::remove(p.c_str()) == -1) {
        if (errno != ENOENT) ec = errno_code(errno);
        return count;
    }
    return count + 1;
}
} // namespace

uintmax_t __remove_all(const path& p, error_code* ec) {
    error_code m;
    uintmax_t n = remove_all_impl(p, m);
    if (m) return fail<uintmax_t>(ec, "in remove_all", p, m, uintmax_t(-1));
    if (ec) ec->clear();
    return n;
}

path __current_path(error_code* ec) {
    char buf[4096];
    if (!::getcwd(buf, sizeof buf)) return fail<path>(ec, "in current_path", path(), errno_code(errno), path());
    if (ec) ec->clear();
    return path(buf);
}

path __temp_directory_path(error_code* ec) {
    const char* vars[] = {"TMPDIR", "TMP", "TEMP", "TEMPDIR"};
    const char* dir = nullptr;
    for (const char* v : vars)
        if ((dir = ::getenv(v)) && *dir) break;
    path p(dir && *dir ? dir : "/tmp");
    error_code m;
    file_status st = stat_impl(p, &m, true, "");
    if (!is_directory(st)) return fail<path>(ec, "in temp_directory_path", p, m ? m : make_error_code(errc::not_a_directory), path());
    if (ec) ec->clear();
    return p;
}

// ------------------------------------------------------------------------------------------------
// directory_entry

error_code directory_entry::__do_refresh() noexcept {
    __data_.__reset();
    struct stat st;
    if (::lstat(__p_.c_str(), &st) == -1) {
        int e = errno;
        return errno_code(e); // __refresh treats "does not exist" as allowed
    }
    file_type t = type_from_mode(st.st_mode);
    perms pr = static_cast<perms>(st.st_mode) & perms::mask;
    if (t == file_type::symlink) {
        __data_.__sym_perms_ = pr;
        struct stat target;
        if (::stat(__p_.c_str(), &target) == 0) {
            __data_.__type_ = type_from_mode(target.st_mode);
            __data_.__non_sym_perms_ = static_cast<perms>(target.st_mode) & perms::mask;
            __data_.__cache_type_ = _RefreshSymlink;
        } else {
            __data_.__cache_type_ = _RefreshSymlinkUnresolved;
        }
    } else {
        __data_.__type_ = t;
        __data_.__non_sym_perms_ = pr;
        __data_.__cache_type_ = _RefreshNonSymlink;
    }
    if (__data_.__type_ == file_type::regular) __data_.__size_ = static_cast<uintmax_t>(st.st_size);
    __data_.__nlink_ = static_cast<uintmax_t>(st.st_nlink);
    return error_code();
}

// ------------------------------------------------------------------------------------------------
// directory streams

class __dir_stream {
public:
    DIR* dir = nullptr;
    path root;
    directory_entry entry;

    __dir_stream(const path& p, directory_options opts, error_code& ec) : root(p) {
        dir = ::opendir(p.c_str());
        if (!dir) {
            int e = errno;
            if (!(e == EACCES && (opts & directory_options::skip_permission_denied) != directory_options::none))
                ec = errno_code(e);
        }
    }
    ~__dir_stream() {
        if (dir) ::closedir(dir);
    }
    __dir_stream(const __dir_stream&) = delete;
    __dir_stream& operator=(const __dir_stream&) = delete;

    // Moves to the next entry; false at the end (or on error, with ec set).
    bool advance(error_code& ec) {
        if (!dir) return false;
        errno = 0;
        while (struct dirent* de = ::readdir(dir)) {
            if (!strcmp(de->d_name, ".") || !strcmp(de->d_name, "..")) continue;
            file_type t = file_type::none;
            switch (de->d_type) {
            case DT_REG: t = file_type::regular; break;
            case DT_DIR: t = file_type::directory; break;
            case DT_LNK: t = file_type::symlink; break;
            case DT_BLK: t = file_type::block; break;
            case DT_CHR: t = file_type::character; break;
            case DT_FIFO: t = file_type::fifo; break;
            case DT_SOCK: t = file_type::socket; break;
            default: {
                struct stat st;
                if (::lstat((root / de->d_name).c_str(), &st) == 0) t = type_from_mode(st.st_mode);
            }
            }
            entry.__assign_iter_entry(root / de->d_name, directory_entry::__create_iter_result(t));
            return true;
        }
        if (errno) ec = errno_code(errno);
        ::closedir(dir);
        dir = nullptr;
        return false;
    }
};

directory_iterator::directory_iterator(const path& p, error_code* ec, directory_options opts) {
    error_code m;
    auto s = std::make_shared<__dir_stream>(p, opts, m);
    if (m) {
        fail<int>(ec, "in directory_iterator::directory_iterator(...)", p, m, 0);
        return;
    }
    if (ec) ec->clear();
    if (s->dir && s->advance(m)) __imp_ = s;
    else if (m) fail<int>(ec, "in directory_iterator::directory_iterator(...)", p, m, 0);
}

directory_iterator& directory_iterator::__increment(error_code* ec) {
    error_code m;
    if (ec) ec->clear();
    if (!__imp_->advance(m)) {
        path root = __imp_->root;
        __imp_.reset();
        if (m) fail<int>(ec, "in directory_iterator::operator++()", root, m, 0);
    }
    return *this;
}

const directory_entry& directory_iterator::__dereference() const { return __imp_->entry; }

// ------------------------------------------------------------------------------------------------
// recursive_directory_iterator

struct recursive_directory_iterator::__shared_imp {
    std::vector<std::shared_ptr<__dir_stream>> stack;
    directory_options options;
};

recursive_directory_iterator::recursive_directory_iterator(const path& p, directory_options opt, error_code* ec)
    : __imp_(nullptr), __rec_(true) {
    if (ec) ec->clear();
    error_code m;
    auto s = std::make_shared<__dir_stream>(p, opt, m);
    if (m) {
        fail<int>(ec, "in recursive_directory_iterator::recursive_directory_iterator(...)", p, m, 0);
        return;
    }
    if (!s->dir || !s->advance(m)) {
        if (m) fail<int>(ec, "in recursive_directory_iterator::recursive_directory_iterator(...)", p, m, 0);
        return;
    }
    __imp_ = std::make_shared<__shared_imp>();
    __imp_->options = opt;
    __imp_->stack.push_back(s);
}

const directory_entry& recursive_directory_iterator::__dereference() const { return __imp_->stack.back()->entry; }

void recursive_directory_iterator::__advance(error_code* ec) {
    error_code m;
    while (!__imp_->stack.empty()) {
        if (__imp_->stack.back()->advance(m)) return;
        if (m) {
            path root = __imp_->stack.back()->root;
            __imp_.reset();
            fail<int>(ec, "in recursive_directory_iterator::operator++()", root, m, 0);
            return;
        }
        __imp_->stack.pop_back();
    }
    __imp_.reset(); // end
}

bool recursive_directory_iterator::__try_recursion(error_code* ec) {
    bool rec = __rec_;
    __rec_ = true;
    if (!rec) return false;
    const directory_entry& e = __imp_->stack.back()->entry;
    bool follow = (__imp_->options & directory_options::follow_directory_symlink) != directory_options::none;
    error_code m;
    bool isDir = follow ? e.is_directory(m) : (!e.is_symlink(m) && e.is_directory(m));
    if (!isDir) return false;
    error_code oe;
    auto s = std::make_shared<__dir_stream>(e.path(), __imp_->options, oe);
    if (oe) {
        path where = e.path();
        __imp_.reset();
        fail<int>(ec, "in recursive_directory_iterator::operator++()", where, oe, 0);
        return true;
    }
    if (!s->dir) return false; // skipped (permission denied with skip_permission_denied)
    if (s->advance(oe)) {
        __imp_->stack.push_back(s);
        return true;
    }
    if (oe) {
        path where = e.path();
        __imp_.reset();
        fail<int>(ec, "in recursive_directory_iterator::operator++()", where, oe, 0);
        return true;
    }
    return false; // empty directory: continue with the next sibling
}

recursive_directory_iterator& recursive_directory_iterator::__increment(error_code* ec) {
    if (ec) ec->clear();
    if (__try_recursion(ec)) return *this;
    if (__imp_) __advance(ec);
    return *this;
}

void recursive_directory_iterator::__pop(error_code* ec) {
    if (ec) ec->clear();
    __imp_->stack.pop_back();
    if (__imp_->stack.empty()) __imp_.reset();
    else __advance(ec);
}

int recursive_directory_iterator::depth() const { return static_cast<int>(__imp_->stack.size()) - 1; }

directory_options recursive_directory_iterator::options() const { return __imp_->options; }

_LIBCPP_END_NAMESPACE_FILESYSTEM
