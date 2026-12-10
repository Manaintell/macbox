/* macbox clean-room SDK. SPDX-License-Identifier: MIT OR Apache-2.0
 * 64-bit-inode struct dirent, cross-checked against darling-xnu bsd/sys/dirent.h
 * (__DARWIN_STRUCT_DIRENTRY, APSL-2.0). DT_* values from the same file. */
#ifndef _MACBOX_DIRENT_H
#define _MACBOX_DIRENT_H
#include <sys/types.h>
struct dirent {
    uint64_t d_ino;
    uint64_t d_seekoff;
    uint16_t d_reclen;
    uint16_t d_namlen;
    uint8_t  d_type;
    char     d_name[1024];
};
typedef struct __macbox_DIR DIR;
#define DT_UNKNOWN 0
#define DT_FIFO 1
#define DT_CHR 2
#define DT_DIR 4
#define DT_BLK 6
#define DT_REG 8
#define DT_LNK 10
#define DT_SOCK 12
__BEGIN_DECLS
DIR *opendir(const char *path) __MACBOX_INODE64(opendir);
DIR *fdopendir(int fd) __MACBOX_INODE64(fdopendir);
struct dirent *readdir(DIR *d) __MACBOX_INODE64(readdir);
void rewinddir(DIR *d) __MACBOX_INODE64(rewinddir);
int closedir(DIR *d);
int dirfd(DIR *d);
__END_DECLS
#endif
