/* macbox clean-room SDK. SPDX-License-Identifier: MIT OR Apache-2.0
 * NSException, NSAssertionHandler and the assertion macros. */
#ifndef _MACBOX_FOUNDATION_NSEXCEPTION_H
#define _MACBOX_FOUNDATION_NSEXCEPTION_H
#include <Foundation/NSObject.h>
@class NSString, NSDictionary<KeyType, ObjectType>, NSArray<ObjectType>;
typedef NSString *NSExceptionName;
__BEGIN_DECLS
FOUNDATION_EXPORT NSExceptionName const NSGenericException;
FOUNDATION_EXPORT NSExceptionName const NSRangeException;
FOUNDATION_EXPORT NSExceptionName const NSInvalidArgumentException;
FOUNDATION_EXPORT NSExceptionName const NSInternalInconsistencyException;
__END_DECLS

@interface NSException : NSObject <NSCopying, NSSecureCoding>
+ (NSException *)exceptionWithName:(NSExceptionName)name reason:(NSString *)reason userInfo:(NSDictionary *)userInfo;
- (instancetype)initWithName:(NSExceptionName)aName reason:(NSString *)aReason userInfo:(NSDictionary *)aUserInfo;
+ (void)raise:(NSExceptionName)name format:(NSString *)format, ... NS_FORMAT_FUNCTION(2, 3);
@property (readonly, copy) NSExceptionName name;
@property (readonly, copy) NSString *reason;
@property (readonly, copy) NSDictionary *userInfo;
@property (readonly, copy) NSArray<NSString *> *callStackSymbols;
- (void)raise __attribute__((noreturn));
@end

@interface NSAssertionHandler : NSObject
@property (class, readonly, strong) NSAssertionHandler *currentHandler;
- (void)handleFailureInMethod:(SEL)selector object:(id)object file:(NSString *)fileName lineNumber:(NSInteger)line description:(NSString *)format, ... NS_FORMAT_FUNCTION(5, 6);
- (void)handleFailureInFunction:(NSString *)functionName file:(NSString *)fileName lineNumber:(NSInteger)line description:(NSString *)format, ... NS_FORMAT_FUNCTION(4, 5);
@end

#if defined(NS_BLOCK_ASSERTIONS)
#define NSAssert(condition, desc, ...) do {} while (0)
#define NSCAssert(condition, desc, ...) do {} while (0)
#else
#define NSAssert(condition, desc, ...) do { if (__builtin_expect(!(condition), 0)) { \
    [[NSAssertionHandler currentHandler] handleFailureInMethod:_cmd object:self \
        file:[NSString stringWithUTF8String:__FILE__] lineNumber:__LINE__ description:(desc), ##__VA_ARGS__]; } } while (0)
#define NSCAssert(condition, desc, ...) do { if (__builtin_expect(!(condition), 0)) { \
    [[NSAssertionHandler currentHandler] handleFailureInFunction:[NSString stringWithUTF8String:__func__] \
        file:[NSString stringWithUTF8String:__FILE__] lineNumber:__LINE__ description:(desc), ##__VA_ARGS__]; } } while (0)
#endif
#define NSParameterAssert(condition) NSAssert((condition), @"Invalid parameter not satisfying: %s", #condition)
#define NSCParameterAssert(condition) NSCAssert((condition), @"Invalid parameter not satisfying: %s", #condition)
#endif
