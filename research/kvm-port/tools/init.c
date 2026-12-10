// Minimal /init for a test initramfs: mounts devtmpfs and proc, runs the probes, powers off.
// aarch64-linux-gnu-gcc -O2 -static -o init init.c
#include <stdio.h>
#include <stdlib.h>
#include <sys/mount.h>
#include <sys/reboot.h>
#include <sys/stat.h>
#include <sys/wait.h>
#include <unistd.h>

static void runp(const char *path)
{
    printf("=== %s\n", path);
    fflush(stdout);
    pid_t p = fork();
    if (p == 0) {
        execl(path, path, (char *)NULL);
        perror("exec");
        _exit(127);
    }
    int st = 0;
    waitpid(p, &st, 0);
    printf("=== %s exit %d\n", path, WIFEXITED(st) ? WEXITSTATUS(st) : -1);
    fflush(stdout);
}

int main(void)
{
    mkdir("/dev", 0755);
    mkdir("/proc", 0755);
    mkdir("/sys", 0755);
    mount("devtmpfs", "/dev", "devtmpfs", 0, NULL);
    mount("proc", "/proc", "proc", 0, NULL);
    mount("sysfs", "/sys", "sysfs", 0, NULL);
    runp("/kvm-exits-test");
    runp("/kvm-port-probe");
    printf("=== INIT DONE\n");
    fflush(stdout);
    sync();
    reboot(RB_POWER_OFF);
    return 0;
}
