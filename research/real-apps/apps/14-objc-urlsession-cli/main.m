// 14-objc-urlsession-cli: NSURLSession against a local HTTP server (default
// http://127.0.0.1:8765, or argv[1]): GET + JSON decode, POST with a JSON body, a download
// task to a temp file, a 404 status, and NSURLComponents. The server is started by the test
// driver (python3 -m http.server style; see research/real-apps/e2b/httpserver.py).
// Ends with "RESULT PASS" or "RESULT FAIL n".
#import <Foundation/Foundation.h>

static int failures = 0;
static void check(NSString *name, BOOL ok) {
    printf("CHECK %-24s %s\n", name.UTF8String, ok ? "ok" : "FAIL");
    if (!ok) failures++;
}

static NSData *runTask(NSURLSession *s, NSURLRequest *req, NSHTTPURLResponse **respOut, NSError **errOut) {
    dispatch_semaphore_t sem = dispatch_semaphore_create(0);
    __block NSData *out = nil;
    [[s dataTaskWithRequest:req completionHandler:^(NSData *d, NSURLResponse *r, NSError *e) {
        out = d; if (respOut) *respOut = (NSHTTPURLResponse *)r; if (errOut) *errOut = e;
        dispatch_semaphore_signal(sem);
    }] resume];
    if (dispatch_semaphore_wait(sem, dispatch_time(DISPATCH_TIME_NOW, 15 * NSEC_PER_SEC))) printf("timeout %s\n", req.URL.absoluteString.UTF8String);
    return out;
}

int main(int argc, const char *argv[]) {
    @autoreleasepool {
        NSString *base = argc > 1 ? @(argv[1]) : @"http://127.0.0.1:8765";
        printf("14-objc-urlsession-cli base=%s\n", base.UTF8String);
        NSURLSessionConfiguration *cfg = [NSURLSessionConfiguration ephemeralSessionConfiguration];
        cfg.timeoutIntervalForRequest = 10;
        NSURLSession *s = [NSURLSession sessionWithConfiguration:cfg];
        NSHTTPURLResponse *resp = nil;
        NSError *err = nil;

        NSData *d = runTask(s, [NSURLRequest requestWithURL:[NSURL URLWithString:[base stringByAppendingString:@"/api/items"]]], &resp, &err);
        if (err) printf("GET error: %s\n", err.description.UTF8String);
        check(@"get-status", resp.statusCode == 200);
        check(@"get-content-type", [[resp valueForHTTPHeaderField:@"Content-Type"] hasPrefix:@"application/json"]);
        NSDictionary *j = d ? [NSJSONSerialization JSONObjectWithData:d options:0 error:nil] : nil;
        check(@"get-json", [j[@"items"] count] == 3);

        NSMutableURLRequest *post = [NSMutableURLRequest requestWithURL:[NSURL URLWithString:[base stringByAppendingString:@"/api/echo"]]];
        post.HTTPMethod = @"POST";
        [post setValue:@"application/json" forHTTPHeaderField:@"Content-Type"];
        post.HTTPBody = [NSJSONSerialization dataWithJSONObject:@{ @"hello" : @"darling", @"n" : @3 } options:0 error:nil];
        d = runTask(s, post, &resp, &err);
        NSDictionary *echo = d ? [NSJSONSerialization JSONObjectWithData:d options:0 error:nil] : nil;
        check(@"post-echo", resp.statusCode == 200 && [echo[@"received"][@"hello"] isEqualToString:@"darling"] && [echo[@"method"] isEqualToString:@"POST"]);

        runTask(s, [NSURLRequest requestWithURL:[NSURL URLWithString:[base stringByAppendingString:@"/missing"]]], &resp, &err);
        check(@"status-404", resp.statusCode == 404);

        dispatch_semaphore_t sem = dispatch_semaphore_create(0);
        __block NSUInteger dlSize = 0;
        [[s downloadTaskWithURL:[NSURL URLWithString:[base stringByAppendingString:@"/blob"]] completionHandler:^(NSURL *loc, NSURLResponse *r, NSError *e) {
            dlSize = [[[NSFileManager defaultManager] attributesOfItemAtPath:loc.path error:nil] fileSize];
            dispatch_semaphore_signal(sem);
        }] resume];
        dispatch_semaphore_wait(sem, dispatch_time(DISPATCH_TIME_NOW, 15 * NSEC_PER_SEC));
        check(@"download-task", dlSize == 65536);

        NSURLComponents *c = [NSURLComponents componentsWithString:base];
        c.path = @"/api/items"; c.queryItems = @[ [NSURLQueryItem queryItemWithName:@"q" value:@"a b"] ];
        check(@"urlcomponents", [c.URL.absoluteString hasSuffix:@"/api/items?q=a%20b"]);
        [s finishTasksAndInvalidate];
        if (failures) printf("RESULT FAIL %d\n", failures); else printf("RESULT PASS\n");
    }
    return failures ? 1 : 0;
}
