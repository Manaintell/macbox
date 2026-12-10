/* macbox darwin-bins test: stdio, malloc, pthread, exit code.
 * SPDX-License-Identifier: MIT OR Apache-2.0 */
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <pthread.h>
#include <unistd.h>

#define NTHREADS 4
#define PER_THREAD 100000

static pthread_mutex_t lock = PTHREAD_MUTEX_INITIALIZER;
static long counter = 0;

static void *worker(void *arg) {
    long id = (long)arg;
    for (int i = 0; i < PER_THREAD; i++) {
        pthread_mutex_lock(&lock);
        counter++;
        pthread_mutex_unlock(&lock);
    }
    return (void *)(id * 10);
}

int main(int argc, char **argv) {
    printf("hello from Mach-O on Darling (argc=%d)\n", argc);
    char *buf = malloc(64);
    if (!buf) return 99;
    snprintf(buf, 64, "%s-%d-%.2f", "fmt", 42, 3.14159);
    printf("snprintf: %s (len %zu)\n", buf, strlen(buf));
    buf = realloc(buf, 4096);
    memset(buf, 'x', 4095); buf[4095] = 0;
    printf("realloc ok: %zu\n", strlen(buf));
    free(buf);

    pthread_t th[NTHREADS];
    for (long i = 0; i < NTHREADS; i++)
        if (pthread_create(&th[i], NULL, worker, (void *)i) != 0) { printf("pthread_create failed\n"); return 98; }
    long retsum = 0;
    for (int i = 0; i < NTHREADS; i++) { void *r; pthread_join(th[i], &r); retsum += (long)r; }
    printf("threads: counter=%ld retsum=%ld\n", counter, retsum);
    printf("sizeof(pthread_mutex_t)=%zu sizeof(long)=%zu sizeof(void*)=%zu\n",
           sizeof(pthread_mutex_t), sizeof(long), sizeof(void *));
    printf("pid>0: %d\n", getpid() > 0);
    fflush(stdout);
    return 3; /* run_tests.sh checks that the exit status propagates */
}
