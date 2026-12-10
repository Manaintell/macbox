/* macbox compat2 - the subset of the libcurl C API that MBXURLSession.m calls.
 * SPDX-License-Identifier: MIT OR Apache-2.0
 * Written by macbox from libcurl's public API documentation (https://curl.se/libcurl/c/).
 * Option, info and error numbers are interface facts of libcurl (curl licence, MIT-style).
 * No curl header text is copied. libcurl itself is not linked: it is opened at run time
 * from Darling's prefix (/usr/lib/libcurl.4.dylib: curl 7.64.1 with LibreSSL 2.8.3,
 * zlib and nghttp2), so a Darling without libcurl still loads compat2. */
#ifndef MBX_CURL_H
#define MBX_CURL_H
#include <stddef.h>
#include <stdint.h>

typedef void CURL;
typedef void CURLSH;
typedef int CURLcode;
typedef long long curl_off_t;
struct curl_slist { char *data; struct curl_slist *next; };

#define MBX_CURLOPTTYPE_LONG 0
#define MBX_CURLOPTTYPE_OBJECTPOINT 10000
#define MBX_CURLOPTTYPE_FUNCTIONPOINT 20000
#define MBX_CURLOPTTYPE_OFF_T 30000
enum {
    MBX_CURLOPT_WRITEDATA = 10001,
    MBX_CURLOPT_URL = 10002,
    MBX_CURLOPT_READDATA = 10009,
    MBX_CURLOPT_ERRORBUFFER = 10010,
    MBX_CURLOPT_WRITEFUNCTION = 20011,
    MBX_CURLOPT_READFUNCTION = 20012,
    MBX_CURLOPT_POSTFIELDS = 10015,
    MBX_CURLOPT_USERAGENT = 10018,
    MBX_CURLOPT_LOW_SPEED_LIMIT = 19,
    MBX_CURLOPT_LOW_SPEED_TIME = 20,
    MBX_CURLOPT_HTTPHEADER = 10023,
    MBX_CURLOPT_HEADERDATA = 10029,
    MBX_CURLOPT_COOKIEFILE = 10031,
    MBX_CURLOPT_CUSTOMREQUEST = 10036,
    MBX_CURLOPT_NOPROGRESS = 43,
    MBX_CURLOPT_NOBODY = 44,
    MBX_CURLOPT_UPLOAD = 46,
    MBX_CURLOPT_POST = 47,
    MBX_CURLOPT_FOLLOWLOCATION = 52,
    MBX_CURLOPT_XFERINFODATA = 10057,
    MBX_CURLOPT_SSL_VERIFYPEER = 64,
    MBX_CURLOPT_CAINFO = 10065,
    MBX_CURLOPT_HEADERFUNCTION = 20079,
    MBX_CURLOPT_HTTPGET = 80,
    MBX_CURLOPT_SSL_VERIFYHOST = 81,
    MBX_CURLOPT_HTTP_VERSION = 84,
    MBX_CURLOPT_NOSIGNAL = 99,
    MBX_CURLOPT_SHARE = 10100,
    MBX_CURLOPT_ACCEPT_ENCODING = 10102,
    MBX_CURLOPT_INFILESIZE_LARGE = 30115,
    MBX_CURLOPT_POSTFIELDSIZE_LARGE = 30120,
    MBX_CURLOPT_TIMEOUT_MS = 155,
    MBX_CURLOPT_CONNECTTIMEOUT_MS = 156,
    MBX_CURLOPT_PROTOCOLS = 181,
    MBX_CURLOPT_XFERINFOFUNCTION = 20219,
};
#define MBX_CURLPROTO_HTTP (1 << 0)
#define MBX_CURLPROTO_HTTPS (1 << 1)
#define MBX_CURLPROTO_FILE (1 << 10)

#define MBX_CURLINFO_STRING 0x100000
#define MBX_CURLINFO_LONG 0x200000
#define MBX_CURLINFO_OFF_T 0x600000
enum {
    MBX_CURLINFO_EFFECTIVE_URL = MBX_CURLINFO_STRING + 1,
    MBX_CURLINFO_RESPONSE_CODE = MBX_CURLINFO_LONG + 2,
};

enum {
    MBX_CURLE_OK = 0,
    MBX_CURLE_UNSUPPORTED_PROTOCOL = 1,
    MBX_CURLE_URL_MALFORMAT = 3,
    MBX_CURLE_COULDNT_RESOLVE_PROXY = 5,
    MBX_CURLE_COULDNT_RESOLVE_HOST = 6,
    MBX_CURLE_COULDNT_CONNECT = 7,
    MBX_CURLE_WEIRD_SERVER_REPLY = 8,
    MBX_CURLE_HTTP2 = 16,
    MBX_CURLE_PARTIAL_FILE = 18,
    MBX_CURLE_WRITE_ERROR = 23,
    MBX_CURLE_READ_ERROR = 26,
    MBX_CURLE_OPERATION_TIMEDOUT = 28,
    MBX_CURLE_SSL_CONNECT_ERROR = 35,
    MBX_CURLE_FILE_COULDNT_READ_FILE = 37,
    MBX_CURLE_ABORTED_BY_CALLBACK = 42,
    MBX_CURLE_TOO_MANY_REDIRECTS = 47,
    MBX_CURLE_GOT_NOTHING = 52,
    MBX_CURLE_SEND_ERROR = 55,
    MBX_CURLE_RECV_ERROR = 56,
    MBX_CURLE_SSL_CERTPROBLEM = 58,
    MBX_CURLE_SSL_CIPHER = 59,
    MBX_CURLE_PEER_FAILED_VERIFICATION = 60,
    MBX_CURLE_BAD_CONTENT_ENCODING = 61,
    MBX_CURLE_SSL_CACERT_BADFILE = 77,
    MBX_CURLE_HTTP2_STREAM = 92,
};

#define MBX_CURL_GLOBAL_ALL 3L
#define MBX_CURLSSLBACKEND_OPENSSL 1
#define MBX_CURL_READFUNC_ABORT 0x10000000
/* share interface */
#define MBX_CURLSHOPT_SHARE 1
#define MBX_CURLSHOPT_LOCKFUNC 3
#define MBX_CURLSHOPT_UNLOCKFUNC 4
#define MBX_CURL_LOCK_DATA_COOKIE 2

typedef size_t (*mbx_curl_data_cb)(char *ptr, size_t size, size_t nmemb, void *userdata);
typedef int (*mbx_curl_xferinfo_cb)(void *clientp, curl_off_t dltotal, curl_off_t dlnow, curl_off_t ultotal, curl_off_t ulnow);
typedef void (*mbx_curl_lock_cb)(CURL *handle, int data, int access, void *userptr);
typedef void (*mbx_curl_unlock_cb)(CURL *handle, int data, void *userptr);

/* Function table filled from dlsym. */
typedef struct {
    int loaded;
    CURLcode (*global_init)(long flags);
    int (*global_sslset)(int id, const char *name, const void ***avail);
    CURL *(*easy_init)(void);
    CURLcode (*easy_setopt)(CURL *curl, int option, ...);
    CURLcode (*easy_perform)(CURL *curl);
    CURLcode (*easy_getinfo)(CURL *curl, int info, ...);
    void (*easy_cleanup)(CURL *curl);
    const char *(*easy_strerror)(CURLcode);
    struct curl_slist *(*slist_append)(struct curl_slist *list, const char *string);
    void (*slist_free_all)(struct curl_slist *list);
    CURLSH *(*share_init)(void);
    int (*share_setopt)(CURLSH *share, int option, ...);
    int (*share_cleanup)(CURLSH *share);
    char *(*version)(void);
} mbx_curl_api;

#endif
