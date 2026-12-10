/* macbox clean-room SDK. SPDX-License-Identifier: MIT OR Apache-2.0
 * FILE is opaque here; the std streams are libsystem_c's __stdinp/__stdoutp/
 * __stderrp data symbols (verified with llvm-nm on Darling's libsystem_c). */
#ifndef _MACBOX_STDIO_H
#define _MACBOX_STDIO_H
#include <sys/types.h>

typedef struct __sFILE FILE;
typedef int64_t fpos_t;

extern FILE *__stdinp;
extern FILE *__stdoutp;
extern FILE *__stderrp;
#define stdin  __stdinp
#define stdout __stdoutp
#define stderr __stderrp

#define EOF (-1)
#define BUFSIZ 1024
#define FILENAME_MAX 1024
#define _IOFBF 0
#define _IOLBF 1
#define _IONBF 2
#ifndef SEEK_SET
#define SEEK_SET 0
#define SEEK_CUR 1
#define SEEK_END 2
#endif

__BEGIN_DECLS
int printf(const char *__restrict fmt, ...) __printflike(1, 2);
int fprintf(FILE *__restrict f, const char *__restrict fmt, ...) __printflike(2, 3);
int sprintf(char *__restrict s, const char *__restrict fmt, ...) __printflike(2, 3);
int snprintf(char *__restrict s, size_t n, const char *__restrict fmt, ...) __printflike(3, 4);
int dprintf(int fd, const char *__restrict fmt, ...) __printflike(2, 3);
int asprintf(char **ret, const char *fmt, ...) __printflike(2, 3);
int vprintf(const char *__restrict fmt, va_list ap) __printflike(1, 0);
int vfprintf(FILE *__restrict f, const char *__restrict fmt, va_list ap) __printflike(2, 0);
int vsnprintf(char *__restrict s, size_t n, const char *__restrict fmt, va_list ap) __printflike(3, 0);
int vasprintf(char **ret, const char *fmt, va_list ap) __printflike(2, 0);
int scanf(const char *__restrict fmt, ...);
int sscanf(const char *__restrict s, const char *__restrict fmt, ...);
int fscanf(FILE *__restrict f, const char *__restrict fmt, ...);
int puts(const char *s);
int fputs(const char *__restrict s, FILE *__restrict f);
int putchar(int c);
int fputc(int c, FILE *f);
int putc(int c, FILE *f);
int getchar(void);
int fgetc(FILE *f);
int getc(FILE *f);
int ungetc(int c, FILE *f);
char *fgets(char *__restrict s, int n, FILE *__restrict f);
ssize_t getline(char **__restrict line, size_t *__restrict cap, FILE *__restrict f);
FILE *fopen(const char *__restrict path, const char *__restrict mode) __MACBOX_EXTSN(fopen);
FILE *fdopen(int fd, const char *mode) __MACBOX_EXTSN(fdopen);
FILE *freopen(const char *__restrict path, const char *__restrict mode, FILE *__restrict f);
FILE *popen(const char *cmd, const char *mode) __MACBOX_EXTSN(popen);
int pclose(FILE *f);
int fclose(FILE *f);
int fflush(FILE *f);
size_t fread(void *__restrict p, size_t sz, size_t n, FILE *__restrict f);
size_t fwrite(const void *__restrict p, size_t sz, size_t n, FILE *__restrict f);
int fseek(FILE *f, long off, int whence);
int fseeko(FILE *f, off_t off, int whence);
long ftell(FILE *f);
off_t ftello(FILE *f);
void rewind(FILE *f);
int feof(FILE *f);
int ferror(FILE *f);
void clearerr(FILE *f);
int fileno(FILE *f);
int setvbuf(FILE *__restrict f, char *__restrict buf, int mode, size_t size);
void setbuf(FILE *__restrict f, char *__restrict buf);
void perror(const char *s);
int remove(const char *path);
int rename(const char *from, const char *to);
FILE *tmpfile(void);
__END_DECLS
#endif
