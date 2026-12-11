// Minimal PID 1 for the TCG measurements in research/real-iphone (arm64 Linux guest, no Apple
// files). Kernel command line selects the mode:
//   mode=bench   CoreMark once, then N parallel copies (par=N), then power off
//   mode=vsock   AF_VSOCK server on port 1339 answering a vphoned-style GET /v1/health
//   mode=idle    print CLOCK_MONOTONIC/REALTIME every 5 s forever (pause/resume test)
#define _GNU_SOURCE
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>
#include <time.h>
#include <fcntl.h>
#include <sys/mount.h>
#include <sys/wait.h>
#include <sys/reboot.h>
#include <sys/socket.h>
#include <linux/vm_sockets.h>

static double now(clockid_t c) { struct timespec t; clock_gettime(c, &t); return t.tv_sec + t.tv_nsec / 1e9; }
static char cmdline[4096];
static const char *arg(const char *k, const char *def) {
  static char v[128]; char *p = strstr(cmdline, k);
  if (!p) return def; p += strlen(k);
  size_t i = 0; while (p[i] && p[i] != ' ' && p[i] != '\n' && i < sizeof v - 1) { v[i] = p[i]; i++; } v[i] = 0; return v;
}
static void run_coremark(int n, const char *iters) {
  double t0 = now(CLOCK_MONOTONIC);
  for (int i = 0; i < n; i++) {
    if (fork() == 0) {
      char path[32]; snprintf(path, sizeof path, "/tmp/cm%d.txt", i);
      int fd = open(path, O_CREAT | O_WRONLY | O_TRUNC, 0644); dup2(fd, 1); dup2(fd, 2);
      execl("/coremark", "coremark", "0x0", "0x0", "0x66", iters, "7", "1", "2000", (char *)0); _exit(127);
    }
  }
  while (wait(NULL) > 0) {}
  printf("PAR=%d wall=%.2f\n", n, now(CLOCK_MONOTONIC) - t0);
  for (int i = 0; i < n; i++) {
    char path[32], line[256]; snprintf(path, sizeof path, "/tmp/cm%d.txt", i);
    FILE *f = fopen(path, "r"); if (!f) continue;
    while (fgets(line, sizeof line, f)) if (strstr(line, "Iterations/Sec") || strstr(line, "Total time") || strstr(line, "CoreMark 1.0") || strstr(line, "ERROR")) printf("[%d] %s", i, line);
    fclose(f);
  }
  fflush(stdout);
}
int main(void) {
  mount("proc", "/proc", "proc", 0, 0); mount("sysfs", "/sys", "sysfs", 0, 0);
  mount("devtmpfs", "/dev", "devtmpfs", 0, 0); mount("tmpfs", "/tmp", "tmpfs", 0, 0);
  int fd = open("/proc/cmdline", O_RDONLY); if (fd >= 0) { read(fd, cmdline, sizeof cmdline - 1); close(fd); }
  setvbuf(stdout, NULL, _IONBF, 0);
  printf("INIT_START uptime_monotonic=%.3f\n", now(CLOCK_MONOTONIC));
  const char *mode = arg("mode=", "bench");
  if (!strcmp(mode, "bench")) {
    const char *iters = arg("iters=", "0");
    run_coremark(1, iters);
    run_coremark(atoi(arg("par=", "8")), iters);
    printf("BENCH_DONE uptime=%.3f\n", now(CLOCK_MONOTONIC));
    sync(); reboot(RB_POWER_OFF);
  } else if (!strcmp(mode, "vsock")) {
    int s = socket(AF_VSOCK, SOCK_STREAM, 0);
    struct sockaddr_vm a = { .svm_family = AF_VSOCK, .svm_port = 1339, .svm_cid = VMADDR_CID_ANY };
    if (s < 0 || bind(s, (struct sockaddr *)&a, sizeof a) || listen(s, 4)) { perror("vsock"); }
    else printf("VSOCK_LISTEN 1339\n");
    for (;;) {
      int c = accept(s, NULL, NULL); if (c < 0) { perror("accept"); sleep(1); continue; }
      char buf[1024]; ssize_t r = read(c, buf, sizeof buf - 1); if (r < 0) r = 0; buf[r] = 0;
      const char *body = "{\"status\":\"ok\",\"guest\":\"arm64-linux-test\"}";
      char out[512]; int n = snprintf(out, sizeof out, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: %zu\r\nConnection: close\r\n\r\n%s", strlen(body), body);
      write(c, out, n); close(c);
      printf("VSOCK_SERVED %.40s\n", buf);
    }
  } else {
    for (;;) { printf("TICK mono=%.3f real=%.3f\n", now(CLOCK_MONOTONIC), now(CLOCK_REALTIME)); sleep(5); }
  }
  return 0;
}
