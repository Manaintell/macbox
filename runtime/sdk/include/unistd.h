/* macbox clean-room SDK. SPDX-License-Identifier: MIT OR Apache-2.0
 * access() modes cross-checked against darling-xnu bsd/sys/unistd.h (APSL-2.0). */
#ifndef _MACBOX_UNISTD_H
#define _MACBOX_UNISTD_H
#include <sys/types.h>

#define STDIN_FILENO 0
#define STDOUT_FILENO 1
#define STDERR_FILENO 2
#define F_OK 0
#define X_OK (1 << 0)
#define W_OK (1 << 1)
#define R_OK (1 << 2)
#ifndef SEEK_SET
#define SEEK_SET 0
#define SEEK_CUR 1
#define SEEK_END 2
#endif

__BEGIN_DECLS
ssize_t read(int fd, void *buf, size_t n);
ssize_t write(int fd, const void *buf, size_t n);
ssize_t pread(int fd, void *buf, size_t n, off_t off);
ssize_t pwrite(int fd, const void *buf, size_t n, off_t off);
int close(int fd);
off_t lseek(int fd, off_t off, int whence);
int unlink(const char *path);
int rmdir(const char *path);
int access(const char *path, int mode);
int chdir(const char *path);
char *getcwd(char *buf, size_t size);
int dup(int fd);
int dup2(int fd, int fd2);
int pipe(int fds[2]);
int fsync(int fd);
int ftruncate(int fd, off_t len);
int truncate(const char *path, off_t len);
int link(const char *a, const char *b);
int symlink(const char *a, const char *b);
ssize_t readlink(const char *__restrict path, char *__restrict buf, size_t n);
int isatty(int fd);
pid_t getpid(void);
pid_t getppid(void);
uid_t getuid(void);
uid_t geteuid(void);
gid_t getgid(void);
pid_t fork(void);
int execv(const char *path, char *const argv[]);
int execvp(const char *file, char *const argv[]);
int execve(const char *path, char *const argv[], char *const envp[]);
void _exit(int status) __dead2;
unsigned int sleep(unsigned int secs);
int usleep(useconds_t usecs);
long sysconf(int name);
int gethostname(char *name, size_t len);
extern char **environ;
__END_DECLS
#endif
