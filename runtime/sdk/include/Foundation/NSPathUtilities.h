/* macbox clean-room SDK. SPDX-License-Identifier: MIT OR Apache-2.0
 * Values cross-checked against darling-foundation include/Foundation/NSPathUtilities.h. */
#ifndef _MACBOX_FOUNDATION_NSPATHUTILITIES_H
#define _MACBOX_FOUNDATION_NSPATHUTILITIES_H
#include <Foundation/NSObject.h>
@class NSString, NSArray<ObjectType>;
typedef NS_ENUM(NSUInteger, NSSearchPathDirectory) {
    NSApplicationDirectory = 1, NSDemoApplicationDirectory = 2, NSDeveloperApplicationDirectory = 3,
    NSAdminApplicationDirectory = 4, NSLibraryDirectory = 5, NSDeveloperDirectory = 6,
    NSUserDirectory = 7, NSDocumentationDirectory = 8, NSDocumentDirectory = 9,
    NSCoreServiceDirectory = 10, NSAutosavedInformationDirectory = 11, NSDesktopDirectory = 12,
    NSCachesDirectory = 13, NSApplicationSupportDirectory = 14, NSDownloadsDirectory = 15,
    NSInputMethodsDirectory = 16, NSMoviesDirectory = 17, NSMusicDirectory = 18,
    NSPicturesDirectory = 19, NSPrinterDescriptionDirectory = 20, NSSharedPublicDirectory = 21,
    NSPreferencePanesDirectory = 22, NSItemReplacementDirectory = 99,
    NSAllApplicationsDirectory = 100, NSAllLibrariesDirectory = 101, NSTrashDirectory = 102
};
typedef NS_OPTIONS(NSUInteger, NSSearchPathDomainMask) {
    NSUserDomainMask = 1, NSLocalDomainMask = 2, NSNetworkDomainMask = 4,
    NSSystemDomainMask = 8, NSAllDomainsMask = 0x0ffff
};
__BEGIN_DECLS
FOUNDATION_EXPORT NSString *NSUserName(void);
FOUNDATION_EXPORT NSString *NSFullUserName(void);
FOUNDATION_EXPORT NSString *NSHomeDirectory(void);
FOUNDATION_EXPORT NSString *NSTemporaryDirectory(void);
FOUNDATION_EXPORT NSArray<NSString *> *NSSearchPathForDirectoriesInDomains(NSSearchPathDirectory directory, NSSearchPathDomainMask domainMask, BOOL expandTilde);
__END_DECLS
#endif
