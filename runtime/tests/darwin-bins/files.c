/* macbox darwin-bins test: open/read/write/stat/errno with Darwin flag values.
 * Usage: files <writable-dir>      SPDX-License-Identifier: MIT OR Apache-2.0 */
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <errno.h>
#include <fcntl.h>
#include <unistd.h>
#include <dirent.h>
#include <sys/stat.h>

static int fails = 0;
#define CHECK(cond, ...) do { if (cond) { printf("ok   "); } else { printf("FAIL "); fails++; } printf(__VA_ARGS__); printf("\n"); } while (0)

int main(int argc, char **argv) {
    if (argc < 2) { fprintf(stderr, "usage: files <dir>\n"); return 2; }
    char dir[1024], path[1100], path2[1100];
    snprintf(dir, sizeof dir, "%s/files-test", argv[1]);
    snprintf(path, sizeof path, "%s/a.txt", dir);
    snprintf(path2, sizeof path2, "%s/missing.txt", dir);
    umask(022);

    printf("O_CREAT=0x%x O_EXCL=0x%x O_TRUNC=0x%x O_APPEND=0x%x sizeof(struct stat)=%zu\n",
           O_CREAT, O_EXCL, O_TRUNC, O_APPEND, sizeof(struct stat));

    CHECK(mkdir(dir, 0755) == 0 || errno == EEXIST, "mkdir");
    unlink(path);
    int fd = open(path, O_CREAT | O_EXCL | O_WRONLY, 0644);
    CHECK(fd >= 0, "open(O_CREAT|O_EXCL)");
    const char msg[] = "hello darwin\n";
    CHECK(write(fd, msg, 13) == 13, "write 13 bytes");
    CHECK(close(fd) == 0, "close");

    errno = 0;
    int fd2 = open(path, O_CREAT | O_EXCL | O_WRONLY, 0644);
    CHECK(fd2 == -1 && errno == EEXIST, "second O_EXCL open fails with EEXIST (errno=%d)", errno);

    struct stat st;
    memset(&st, 0xAB, sizeof st);
    CHECK(stat(path, &st) == 0, "stat");
    CHECK(st.st_size == 13, "st_size == 13 (got %lld)", (long long)st.st_size);
    CHECK(S_ISREG(st.st_mode), "S_ISREG");
    CHECK((st.st_mode & 0777) == 0644, "mode 0644 (got 0%o)", st.st_mode & 0777);
    CHECK(st.st_nlink == 1, "st_nlink == 1 (got %u)", (unsigned)st.st_nlink);
    CHECK(st.st_mtimespec.tv_sec > 1600000000, "mtime is recent");

    fd = open(path, O_RDONLY);
    char buf[64] = {0};
    ssize_t n = read(fd, buf, sizeof buf - 1);
    CHECK(n == 13 && strcmp(buf, msg) == 0, "read back content");
    struct stat fst;
    CHECK(fstat(fd, &fst) == 0 && fst.st_ino == st.st_ino && fst.st_size == 13, "fstat matches stat");
    CHECK(lseek(fd, 6, SEEK_SET) == 6 && read(fd, buf, 6) == 6 && memcmp(buf, "darwin", 6) == 0, "lseek+read");
    close(fd);

    fd = open(path, O_WRONLY | O_APPEND);
    CHECK(write(fd, "append\n", 7) == 7, "O_APPEND write");
    close(fd);
    stat(path, &st);
    CHECK(st.st_size == 20, "size after append == 20 (got %lld)", (long long)st.st_size);

    fd = open(path, O_WRONLY | O_TRUNC);
    close(fd);
    stat(path, &st);
    CHECK(st.st_size == 0, "O_TRUNC empties file");

    errno = 0;
    CHECK(open(path2, O_RDONLY) == -1 && errno == ENOENT, "missing file -> ENOENT (errno=%d: %s)", errno, strerror(errno));
    CHECK(stat(dir, &st) == 0 && S_ISDIR(st.st_mode), "S_ISDIR on directory");
    CHECK(access(path, R_OK | W_OK) == 0, "access R_OK|W_OK");

    int found = 0;
    DIR *d = opendir(dir);
    CHECK(d != NULL, "opendir");
    if (d) {
        struct dirent *e;
        while ((e = readdir(d)) != NULL)
            if (strcmp(e->d_name, "a.txt") == 0) found = (e->d_type == DT_REG) ? 2 : 1;
        closedir(d);
    }
    CHECK(found == 2, "readdir finds a.txt as DT_REG (found=%d)", found);

    CHECK(unlink(path) == 0, "unlink");
    errno = 0;
    CHECK(stat(path, &st) == -1 && errno == ENOENT, "stat after unlink -> ENOENT");
    CHECK(rmdir(dir) == 0, "rmdir");
    errno = 0;
    CHECK(rmdir(dir) == -1 && errno == ENOENT, "rmdir again -> ENOENT");

    printf("%s (%d failures)\n", fails ? "FILES FAILED" : "FILES OK", fails);
    return fails ? 1 : 0;
}
