// 16-objc-document-gui: a document-based, multi-window AppKit app: an NSDocument subclass
// (plain-text documents, read/write via dataOfType:/readFromData:), NSDocumentController
// (File > New/Open/Save via the standard responder-chain actions), one window per document
// built in code (makeWindowControllers, no nib), and a shared floating NSPanel "Inspector"
// that tracks the main window. At launch it opens two untitled documents and the inspector.
// The Info.plist declares the document type (CFBundleDocumentTypes -> NSDocumentClass).
// Prints MACBOX_EVENT lines. Writes saved docs to $TMPDIR via -saveToURL (button "Save to tmp").
#import <Cocoa/Cocoa.h>

static void trace(const char *s) { if (getenv("REALAPPS_TRACE")) { fprintf(stderr, "MACBOX_TRACE %s\n", s); fflush(stderr); } }
static void emit(NSString *s) { printf("MACBOX_EVENT %s\n", s.UTF8String); fflush(stdout); }

@interface TextDocument : NSDocument <NSTextViewDelegate>
@property (copy) NSString *text;
@property (strong) NSTextView *textView;
@end

@implementation TextDocument
+ (BOOL)autosavesInPlace { return NO; }
- (instancetype)init { if ((self = [super init])) _text = @""; return self; }
- (void)makeWindowControllers {
    static NSInteger n = 0;
    n++;
    NSWindow *w = [[NSWindow alloc] initWithContentRect:NSMakeRect(80 + 380 * (n - 1), 200, 360, 300)
                                              styleMask:NSWindowStyleMaskTitled | NSWindowStyleMaskClosable | NSWindowStyleMaskResizable
                                                backing:NSBackingStoreBuffered defer:NO];
    NSScrollView *sv = [[NSScrollView alloc] initWithFrame:NSMakeRect(0, 50, 360, 250)];
    sv.hasVerticalScroller = YES;
    self.textView = [[NSTextView alloc] initWithFrame:sv.bounds];
    self.textView.string = self.text;
    self.textView.delegate = self;
    sv.documentView = self.textView;
    [w.contentView addSubview:sv];
    NSButton *save = [NSButton buttonWithTitle:@"Save to tmp" target:self action:@selector(saveToTmp:)];
    save.frame = NSMakeRect(10, 10, 130, 30);
    [w.contentView addSubview:save];
    trace("makeWindowControllers: views added");
    NSWindowController *wc = [[NSWindowController alloc] initWithWindow:w];
    [self addWindowController:wc];
    trace("window controller added");
    emit([NSString stringWithFormat:@"document-window n=%ld title=\"%@\"", (long)n, self.displayName]);
}
- (void)textDidChange:(NSNotification *)note {
    self.text = self.textView.string;
    [self updateChangeCount:NSChangeDone];
    emit([NSString stringWithFormat:@"edit doc=\"%@\" len=%lu dirty=%d", self.displayName, (unsigned long)self.text.length, self.isDocumentEdited]);
}
- (NSData *)dataOfType:(NSString *)type error:(NSError **)err { return [self.text dataUsingEncoding:NSUTF8StringEncoding]; }
- (BOOL)readFromData:(NSData *)data ofType:(NSString *)type error:(NSError **)err {
    self.text = [[NSString alloc] initWithData:data encoding:NSUTF8StringEncoding] ?: @"";
    return YES;
}
- (void)saveToTmp:(id)sender {
    NSString *name = [[self.displayName stringByReplacingOccurrencesOfString:@" " withString:@"-"] stringByAppendingPathExtension:@"txt"];
    NSURL *url = [NSURL fileURLWithPath:[NSTemporaryDirectory() stringByAppendingPathComponent:name]];
    [self saveToURL:url ofType:@"public.plain-text" forSaveOperation:NSSaveAsOperation completionHandler:^(NSError *e) {
        NSString *back = [NSString stringWithContentsOfURL:url encoding:NSUTF8StringEncoding error:nil];
        emit([NSString stringWithFormat:@"saved ok=%d path=%@ bytes=%lu title=\"%@\"", e == nil, url.path, (unsigned long)back.length, self.displayName]);
    }];
}
@end

@interface AppDelegate : NSObject <NSApplicationDelegate>
@property (strong) NSPanel *inspector;
@property (strong) NSTextField *inspectorLabel;
@end

@implementation AppDelegate
- (void)buildMenu {
    NSMenu *main = [NSMenu new];
    NSMenuItem *appItem = [main addItemWithTitle:@"" action:nil keyEquivalent:@""];
    NSMenu *appMenu = [NSMenu new];
    [appMenu addItemWithTitle:@"Quit" action:@selector(terminate:) keyEquivalent:@"q"];
    appItem.submenu = appMenu;
    NSMenuItem *fileItem = [main addItemWithTitle:@"File" action:nil keyEquivalent:@""];
    NSMenu *file = [[NSMenu alloc] initWithTitle:@"File"];
    [file addItemWithTitle:@"New" action:@selector(newDocument:) keyEquivalent:@"n"];
    [file addItemWithTitle:@"Open…" action:@selector(openDocument:) keyEquivalent:@"o"];
    [file addItemWithTitle:@"Save" action:@selector(saveDocument:) keyEquivalent:@"s"];
    [file addItemWithTitle:@"Close" action:@selector(performClose:) keyEquivalent:@"w"];
    fileItem.submenu = file;
    NSApp.mainMenu = main;
}
- (void)applicationDidFinishLaunching:(NSNotification *)n {
    [self buildMenu];
    NSDocumentController *dc = [NSDocumentController sharedDocumentController];
    emit([NSString stringWithFormat:@"doc-types default=%@ class=%@", dc.defaultType ?: @"(nil)", NSStringFromClass([dc documentClassForType:dc.defaultType ?: @"public.plain-text"]) ?: @"(nil)"]);
    for (int i = 0; i < 2; i++) {
        trace("open untitled");
        NSError *err = nil;
        id doc = [dc openUntitledDocumentAndDisplay:YES error:&err];
        if (!doc) {
            // fallback when the Info.plist document types are not honoured: create directly
            TextDocument *d = [TextDocument new];
            [dc addDocument:d];
            [d makeWindowControllers];
            [d showWindows];
            emit([NSString stringWithFormat:@"untitled-fallback err=\"%@\"", err.localizedDescription ?: @""]);
        }
    }
    self.inspector = [[NSPanel alloc] initWithContentRect:NSMakeRect(840, 200, 240, 120)
                                                styleMask:NSWindowStyleMaskTitled | NSWindowStyleMaskUtilityWindow
                                                  backing:NSBackingStoreBuffered defer:NO];
    self.inspector.title = @"Inspector";
    self.inspector.floatingPanel = YES;
    self.inspectorLabel = [NSTextField labelWithString:@"no main window"];
    self.inspectorLabel.frame = NSMakeRect(10, 50, 220, 24);
    [self.inspector.contentView addSubview:self.inspectorLabel];
    [self.inspector orderFront:nil];
    [[NSNotificationCenter defaultCenter] addObserverForName:NSWindowDidBecomeMainNotification object:nil queue:nil usingBlock:^(NSNotification *note) {
        NSWindow *w = note.object;
        self.inspectorLabel.stringValue = [NSString stringWithFormat:@"main: %@", w.title];
        emit([NSString stringWithFormat:@"main-window title=\"%@\"", w.title]);
    }];
    emit([NSString stringWithFormat:@"window-shown documents=%lu windows=%lu", (unsigned long)dc.documents.count, (unsigned long)NSApp.windows.count]);
}
- (BOOL)applicationShouldOpenUntitledFile:(NSApplication *)s { return NO; }
@end

int main(int argc, const char *argv[]) {
    @autoreleasepool {
        NSApplication *app = [NSApplication sharedApplication];
        AppDelegate *d = [AppDelegate new];
        app.delegate = d;
        [app setActivationPolicy:NSApplicationActivationPolicyRegular];
        [app run];
    }
    return 0;
}
