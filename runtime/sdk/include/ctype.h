/* macbox clean-room SDK. SPDX-License-Identifier: MIT OR Apache-2.0
 * Declared as plain functions (libsystem_c exports them); no inline tables. */
#ifndef _MACBOX_CTYPE_H
#define _MACBOX_CTYPE_H
#include <_macbox_cdefs.h>
__BEGIN_DECLS
int isalnum(int c); int isalpha(int c); int isdigit(int c); int isspace(int c);
int isupper(int c); int islower(int c); int isxdigit(int c); int ispunct(int c);
int isprint(int c); int iscntrl(int c); int isgraph(int c);
int toupper(int c); int tolower(int c);
__END_DECLS
#endif
