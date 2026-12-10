// 01-c-cli: a small C program of the kind a Mac developer writes: file I/O, pthreads,
// a mutex, qsort, time and environment. Prints one line per check and ends with
// "RESULT PASS" or "RESULT FAIL <n>".
#include <errno.h>
#include <pthread.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <time.h>
#include <unistd.h>

#define NTHREADS 4
#define N 100000

static long long g_total = 0;
static pthread_mutex_t g_lock = PTHREAD_MUTEX_INITIALIZER;
static int g_data[N];
static int failures = 0;

static void check(const char *name, int ok) {
    printf("CHECK %-22s %s\n", name, ok ? "ok" : "FAIL");
    if (!ok) failures++;
}

static void *worker(void *arg) {
    long idx = (long)arg;
    long long local = 0;
    for (int i = (int)idx; i < N; i += NTHREADS) local += g_data[i];
    pthread_mutex_lock(&g_lock);
    g_total += local;
    pthread_mutex_unlock(&g_lock);
    return NULL;
}

static int cmp_int(const void *a, const void *b) {
    int x = *(const int *)a, y = *(const int *)b;
    return (x > y) - (x < y);
}

int main(int argc, char **argv) {
    printf("01-c-cli pid=%d argc=%d\n", (int)getpid(), argc);

    // files
    const char *tmp = getenv("TMPDIR");
    char path[1024];
    snprintf(path, sizeof path, "%s/realapps-c-%d.txt", (tmp && *tmp) ? tmp : "/tmp", (int)getpid());
    FILE *f = fopen(path, "w");
    check("fopen-write", f != NULL);
    if (f) {
        for (int i = 0; i < 100; i++) fprintf(f, "line %d\n", i);
        fclose(f);
    }
    struct stat st;
    check("stat-size", stat(path, &st) == 0 && st.st_size == 790);
    f = fopen(path, "r");
    int lines = 0;
    char buf[64];
    while (f && fgets(buf, sizeof buf, f)) lines++;
    if (f) fclose(f);
    check("read-lines", lines == 100);
    check("unlink", unlink(path) == 0);

    // threads
    long long expect = 0;
    for (int i = 0; i < N; i++) { g_data[i] = (i * 7919) % 1000; expect += g_data[i]; }
    pthread_t th[NTHREADS];
    for (long i = 0; i < NTHREADS; i++) pthread_create(&th[i], NULL, worker, (void *)i);
    for (int i = 0; i < NTHREADS; i++) pthread_join(th[i], NULL);
    check("pthreads-sum", g_total == expect);

    // qsort
    qsort(g_data, N, sizeof(int), cmp_int);
    int sorted = 1;
    for (int i = 1; i < N; i++) if (g_data[i - 1] > g_data[i]) { sorted = 0; break; }
    check("qsort", sorted);

    // time
    struct timespec ts;
    check("clock_gettime", clock_gettime(CLOCK_MONOTONIC, &ts) == 0);
    time_t now = time(NULL);
    struct tm tmv;
    char tbuf[64];
    strftime(tbuf, sizeof tbuf, "%Y-%m-%d", gmtime_r(&now, &tmv));
    check("strftime", strlen(tbuf) == 10);

    // errno
    errno = 0;
    check("errno-ENOENT", fopen("/nonexistent/dir/x", "r") == NULL && errno == ENOENT);

    if (failures) printf("RESULT FAIL %d\n", failures); else printf("RESULT PASS\n");
    return failures ? 1 : 0;
}
