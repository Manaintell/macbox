/* macbox clean-room SDK. SPDX-License-Identifier: MIT OR Apache-2.0
 * NSURL (toll-free bridged with CFURL in Darling's CoreFoundation).
 * NSURLComponents/NSURLQueryItem are not declared: Darling implements only
 * scheme/host/URL accessors of NSURLComponents and has no NSURLQueryItem API. */
#ifndef _MACBOX_FOUNDATION_NSURL_H
#define _MACBOX_FOUNDATION_NSURL_H
#include <Foundation/NSObject.h>
@class NSString, NSNumber, NSData, NSError, NSArray<ObjectType>;
typedef NSString *NSURLResourceKey;

@interface NSURL : NSObject <NSSecureCoding, NSCopying>
+ (instancetype)URLWithString:(NSString *)URLString;
+ (instancetype)URLWithString:(NSString *)URLString relativeToURL:(NSURL *)baseURL;
+ (NSURL *)fileURLWithPath:(NSString *)path;
+ (NSURL *)fileURLWithPath:(NSString *)path isDirectory:(BOOL)isDir;
- (instancetype)initWithString:(NSString *)URLString;
- (instancetype)initFileURLWithPath:(NSString *)path;
@property (readonly, copy) NSString *absoluteString;
@property (readonly, copy) NSString *relativeString;
@property (readonly, copy) NSURL *absoluteURL;
@property (readonly, copy) NSURL *baseURL;
@property (readonly, copy) NSString *scheme;
@property (readonly, copy) NSString *resourceSpecifier;
@property (readonly, copy) NSString *host;
@property (readonly, copy) NSNumber *port;
@property (readonly, copy) NSString *user;
@property (readonly, copy) NSString *password;
@property (readonly, copy) NSString *path;
@property (readonly, copy) NSString *relativePath;
@property (readonly, copy) NSString *query;
@property (readonly, copy) NSString *fragment;
@property (readonly) const char *fileSystemRepresentation NS_RETURNS_INNER_POINTER;
@property (readonly, getter=isFileURL) BOOL fileURL;
@property (readonly, copy) NSArray<NSString *> *pathComponents;
@property (readonly, copy) NSString *lastPathComponent;
@property (readonly, copy) NSString *pathExtension;
@property (readonly, copy) NSURL *URLByDeletingLastPathComponent;
@property (readonly, copy) NSURL *URLByDeletingPathExtension;
@property (readonly, copy) NSURL *standardizedURL;
- (NSURL *)URLByAppendingPathComponent:(NSString *)pathComponent;
- (NSURL *)URLByAppendingPathComponent:(NSString *)pathComponent isDirectory:(BOOL)isDirectory;
- (NSURL *)URLByAppendingPathExtension:(NSString *)pathExtension;
- (BOOL)checkResourceIsReachableAndReturnError:(NSError **)error;
- (BOOL)getResourceValue:(out id *)value forKey:(NSURLResourceKey)key error:(out NSError **)error;
@end
#endif
