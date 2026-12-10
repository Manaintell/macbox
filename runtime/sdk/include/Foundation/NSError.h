/* macbox clean-room SDK. SPDX-License-Identifier: MIT OR Apache-2.0 */
#ifndef _MACBOX_FOUNDATION_NSERROR_H
#define _MACBOX_FOUNDATION_NSERROR_H
#include <Foundation/NSObject.h>
@class NSString, NSDictionary<KeyType, ObjectType>;
typedef NSString *NSErrorDomain;
typedef NSString *NSErrorUserInfoKey;
__BEGIN_DECLS
FOUNDATION_EXPORT NSErrorDomain const NSCocoaErrorDomain;
FOUNDATION_EXPORT NSErrorDomain const NSPOSIXErrorDomain;
FOUNDATION_EXPORT NSErrorDomain const NSURLErrorDomain;
FOUNDATION_EXPORT NSErrorUserInfoKey const NSLocalizedDescriptionKey;
FOUNDATION_EXPORT NSErrorUserInfoKey const NSLocalizedFailureReasonErrorKey;
FOUNDATION_EXPORT NSErrorUserInfoKey const NSUnderlyingErrorKey;
FOUNDATION_EXPORT NSErrorUserInfoKey const NSFilePathErrorKey;
__END_DECLS
/* NSCocoaErrorDomain codes; cross-checked against darling-foundation include/Foundation. */
enum {
    NSFileNoSuchFileError = 4, NSFileReadUnknownError = 256, NSFileReadNoSuchFileError = 260,
    NSFileWriteUnknownError = 512, NSFileWriteFileExistsError = 516, NSPropertyListReadCorruptError = 3840
};
@interface NSError : NSObject <NSCopying, NSSecureCoding>
+ (instancetype)errorWithDomain:(NSErrorDomain)domain code:(NSInteger)code userInfo:(NSDictionary *)dict;
@property (readonly, copy) NSErrorDomain domain;
@property (readonly) NSInteger code;
@property (readonly, copy) NSDictionary *userInfo;
@property (readonly, copy) NSString *localizedDescription;
@property (readonly, copy) NSString *localizedFailureReason;
@property (readonly, copy) NSString *localizedRecoverySuggestion;
- (instancetype)initWithDomain:(NSErrorDomain)domain code:(NSInteger)code userInfo:(NSDictionary *)dict;
@end
#endif
