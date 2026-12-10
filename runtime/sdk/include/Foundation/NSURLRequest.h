/* macbox clean-room SDK. SPDX-License-Identifier: MIT OR Apache-2.0
 * NSURLRequest / NSURLResponse. Darling implements these in CFNetwork.framework;
 * Foundation re-exports the class symbols, so -framework Foundation links. */
#ifndef _MACBOX_FOUNDATION_NSURLREQUEST_H
#define _MACBOX_FOUNDATION_NSURLREQUEST_H
#include <Foundation/NSObject.h>
#include <Foundation/NSDate.h>
@class NSURL, NSString, NSData, NSDictionary<KeyType, ObjectType>, NSError;
/* Values cross-checked against the headers in darling-foundation include/Foundation. */
typedef NS_ENUM(NSUInteger, NSURLRequestCachePolicy) {
    NSURLRequestUseProtocolCachePolicy = 0, NSURLRequestReloadIgnoringLocalCacheData = 1,
    NSURLRequestReturnCacheDataElseLoad = 2, NSURLRequestReturnCacheDataDontLoad = 3
};

@interface NSURLRequest : NSObject <NSSecureCoding, NSCopying, NSMutableCopying>
+ (instancetype)requestWithURL:(NSURL *)URL;
+ (instancetype)requestWithURL:(NSURL *)URL cachePolicy:(NSURLRequestCachePolicy)cachePolicy timeoutInterval:(NSTimeInterval)timeoutInterval;
- (instancetype)initWithURL:(NSURL *)URL;
@property (readonly, copy) NSURL *URL;
@property (readonly, copy) NSString *HTTPMethod;
@property (readonly, copy) NSDictionary<NSString *, NSString *> *allHTTPHeaderFields;
- (NSString *)valueForHTTPHeaderField:(NSString *)field;
@property (readonly, copy) NSData *HTTPBody;
@property (readonly) NSTimeInterval timeoutInterval;
@end

@interface NSMutableURLRequest : NSURLRequest
@property (copy) NSURL *URL;
@property (copy) NSString *HTTPMethod;
@property (copy) NSData *HTTPBody;
@property NSTimeInterval timeoutInterval;
@property (copy) NSDictionary<NSString *, NSString *> *allHTTPHeaderFields;
- (void)setValue:(NSString *)value forHTTPHeaderField:(NSString *)field;
- (void)addValue:(NSString *)value forHTTPHeaderField:(NSString *)field;
@end

@interface NSURLResponse : NSObject <NSSecureCoding, NSCopying>
- (instancetype)initWithURL:(NSURL *)URL MIMEType:(NSString *)MIMEType expectedContentLength:(NSInteger)length textEncodingName:(NSString *)name;
@property (readonly, copy) NSURL *URL;
@property (readonly, copy) NSString *MIMEType;
@property (readonly) long long expectedContentLength;
@property (readonly, copy) NSString *textEncodingName;
@end

@interface NSHTTPURLResponse : NSURLResponse
- (instancetype)initWithURL:(NSURL *)url statusCode:(NSInteger)statusCode HTTPVersion:(NSString *)HTTPVersion headerFields:(NSDictionary<NSString *, NSString *> *)headerFields;
@property (readonly) NSInteger statusCode;
@property (readonly, copy) NSDictionary *allHeaderFields;
@end

/* NSURLSession is deliberately not declared: in Darling (CFNetwork 807)
 * +[NSURLSession sharedSession] throws ("+[__NSCFURLSessionConfiguration
 * defaultSessionConfiguration]: unrecognized selector") and no task class
 * implements -resume. Load data with +[NSData dataWithContentsOfURL:...] on a
 * background queue instead. */
#endif
