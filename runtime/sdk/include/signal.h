/* macbox clean-room SDK. SPDX-License-Identifier: MIT OR Apache-2.0
 * Darwin signal numbers (SIGUSR1=30, SIGCHLD=20 differ from Linux). */
#ifndef _MACBOX_SIGNAL_H
#define _MACBOX_SIGNAL_H
#include <sys/types.h>
#define SIGHUP 1
#define SIGINT 2
#define SIGQUIT 3
#define SIGILL 4
#define SIGTRAP 5
#define SIGABRT 6
#define SIGFPE 8
#define SIGKILL 9
#define SIGBUS 10
#define SIGSEGV 11
#define SIGPIPE 13
#define SIGALRM 14
#define SIGTERM 15
#define SIGCHLD 20
#define SIGUSR1 30
#define SIGUSR2 31
typedef void (*sig_t)(int);
#define SIG_DFL ((sig_t)0)
#define SIG_IGN ((sig_t)1)
#define SIG_ERR ((sig_t)-1)
__BEGIN_DECLS
sig_t signal(int sig, sig_t handler);
int raise(int sig);
int kill(pid_t pid, int sig);
__END_DECLS
#endif
