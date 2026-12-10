# macbox compat2: NSURLSession, view-based tables, Foundation fixes and std::filesystem for Darling

This note is for the owners of `runtime/sdk` and `crates/macbox-darling`. It covers what compat2 adds, how to
load it, what was measured before and after, its limits, and its provenance.

Target: Darling v0.1.20260608 (E2B template `macbox-darling-6g`). Date: 2026-12-10.

`runtime/compat2` holds two products:

- **`libMacboxCompat2.dylib`** (`src/`, `build.sh`): Objective-C, built with `runtime/scripts/mac-cc` on the
  Linux host. It covers NSURLSession, NSURLComponents/NSURLQueryItem, view-based NSTableView, NSTableCellView,
  NSDocument async save, and 7 Foundation bug fixes.
- **The libc++ shim** (`libcxxfs/`): a `libc++.1.dylib` that adds `std::filesystem` and re-exports Darling's
  libc++. It is built on a Mac (see "libcxxfs" below).

## 1. Results (E2B, fresh sandbox, `tests/run-e2b.sh`)

"Before" means without compat2. Corpus apps are `research/real-apps/apps`, built with Apple's SDK on the Mac by
`tests/mac-build.sh`. research/real-apps Fix 2 is installed and Fix 3 is injected in both columns (as in
`research/real-apps/REPORT.md`). All other tests are our own code built with `mac-cc`, except `cxxfs_test`,
which is built with the SDK.

| Test | Before | After |
|---|---|---|
| **App 14** (ObjC NSURLSession CLI) | FAIL: `-[NSURLSessionDataTask initWithRequest:completionHandler:]` unrecognized | **PASS 7/7** (GET+JSON, content type, POST echo, 404, download task, NSURLComponents) |
| `urlsession_test` (41 checks, 56 output lines) | crash: `+[NSURLSessionConfiguration ephemeralSessionConfiguration]` | **PASS 41/41; output identical to macOS 26.7.1** (event order of every delegate path, error codes, HTTPS to https://example.com) |
| **App 02** (C++17, std::filesystem) | FAIL: `Symbol not found: ...recursive_directory_iterator13__dereferenceEv` | **PASS 13/13** |
| `cxxfs_test` (SDK build: path decomposition, status, create/remove, iterators, filesystem_error) | FAIL: symbol not found | **output identical to macOS** |
| **App 04** (ObjC AppKit, view-based table) | table rows empty; 14× "data source does not respond to tableView:objectValueForTableColumn:row:"; text pixels in rows area: 0 | **rows render** (Milk/Eggs/Bread/Coffee + lengths), 0 warnings, text pixels: 321; clicking a row selects it (`select row=0 value="Milk"`). Screenshots: `tests/screenshots/04-before.png`, `04-after.png` |
| `appkit_test` (NSTableCellView with textField+imageView, reuse, rowForView, NSDocument, NSURLSession delivering to the main queue under the AppKit run loop) | exception: `-[NSTableView viewAtColumn:row:makeIfNecessary:]` unrecognized | **PASS 15/15**, a click selects row 1 (`tests/screenshots/appkit_test-after.png`) |
| **App 16** (NSDocument, async save) | windows, typing edits; clicking "Save to tmp" gives **no event** | **`saved ok=1 path=/private/tmp/Untitled-1.txt bytes=9`** |
| `foundation_fixes_test` (44 lines compared with macOS) | 76 diff lines (`<` and `>` counted) | **2 diff lines = 1 changed line**: Darling's `@(UINT64_MAX)` is stored as int -1 (see §6) |
| `urlcomponents_test` (61 lines: parsing, encoding sets, validity, `percentEncoded*`, `rangeOf*`, query items, IPv6, empty port) | crash (63 diff lines) | **output identical to macOS** |
| runtime/sdk `run_tests.sh` with compat2 injected into every process | 17/17 | 17/17 (no regressions) |
| Load order `compat2:Fix 3` instead of `Fix 3:compat2` | - | app 14 PASS 7/7; app 04 rows render, 0 warnings |
| libcxxfs **prefix** install (no environment variable) | app 02 FAIL | app 02 PASS 13/13, `cxxfs_test` identical to macOS, runtime/sdk `run_tests.sh` 17/17 with the shim in the prefix; `install.sh uninstall` restores the original failure |

How "identical to macOS" was measured: the same test source was built natively on this Mac with the real SDK
and frameworks, and its stdout was saved in `tests/expected/*.macos.txt`. The Darling run's stdout was
compared with `diff`. Diff lines are counted in both directions, so missing output (a crash) also counts.

Notes on the corpus driver (`research/real-apps/e2b/run-corpus.sh`, not changed):

- **App 04.** The driver clicks the table once, right after typing in the text field. Cocotron swallows that
  first click (it ends field editing). The driver's second click at the same point selects row 0. With
  compat2 the app's verdict depends only on that; the rows themselves now draw.
- **App 16.** The driver waits for a window titled `Untitled`, but Darling leaves the document windows' X
  titles empty, so it reports "no window". `run-e2b.sh` finds the window by geometry instead.
- **Driver verdicts.** Under the unmodified `run-corpus.sh`, app 04 still reports LAUNCHES and app 16 "no
  window", both before and after compat2. What changed is what the app does: the rows render (text pixels
  0 → 321), and the save event fires.
- **Which run-gui-app.sh.** These runs used the working-tree copy of `runtime/gui/run-gui-app.sh`, which
  another workstream has modified (uncommitted). REPORT.md's "16 launches" was measured with an earlier
  copy.

## 2. Loading compat2

```sh
runtime/compat2/build.sh OUT                     # Linux host with Darling; ~2 s
DYLD_INSERT_LIBRARIES=/Volumes/SystemRoot/OUT/libMacboxCompat2.dylib darling shell /Volumes/SystemRoot/path/app
# with research/real-apps Fix 3:  DYLD_INSERT_LIBRARIES=<Fix 3 dylib>:<compat2 dylib>  (either order)
```

**Scope the variable to the app.** `darling shell` runs bash, and bash inherits `DYLD_INSERT_LIBRARIES`, so
compat2 (and Foundation) also load into the shell. That is harmless but costs a few ms. To load it only into
the app:

```sh
darling shell env DYLD_INSERT_LIBRARIES=... /path/app
```

**Linking instead.** `mac-cc ... -L OUT -lMacboxCompat2` also works. compat2 links Foundation and CFNetwork
only. The AppKit parts install themselves from a dyld add-image callback once `NSApplication` exists, so a
command-line tool never pulls in AppKit/X11.

**Environment variables:**

- `MACBOX_COMPAT2_VERBOSE=1` logs every installed method and probe decision to stderr.
- `MACBOX_COMPAT2_DISABLE=` takes a comma list of `urlsession`, `components`, `table`, `document`,
  `foundation`, `indexset`, `strings`, `json`, `calendar`, `filemanager`, or `all`.
- `MACBOX_COMPAT2_FORCE=1` installs everything even when a probe says Darling is already correct.
- `MACBOX_LIBCURL` overrides the libcurl path.
- `MACBOX_CA_BUNDLE` overrides the CA file.

**Probes.** Every module first checks that the Darling bug or gap is really present. A newer Darling that
fixes an item therefore keeps its own code:

- NSURLSession: `+sessionWithConfiguration:` and a working `+defaultSessionConfiguration`.
- NSURLComponents: `-queryItems`.
- Tables: `-[NSTableView _delegateMakesCellViews]`, which current darling-cocotron master has.
- Foundation: a small behavioural test per bug.

The file-manager probe creates and removes one directory in `NSTemporaryDirectory()` at load time. The
NSDocument fix has no probe: the method is an `NSUnimplementedMethod()` stub, which cannot be detected
without calling it.

**Fix 3 and load order.** compat2 always uses `class_replaceMethod`, so load order with Fix 3 does not
matter. Fix 3's `-makeViewWithIdentifier:owner:` (which returns nil) and its no-op
`-finishTasksAndInvalidate` are superseded.

## 3. What each part does

### NSURLSession (`src/MBXURLSession.m`)

**Darling's state.** CFNetwork exports `NSURLSession`, `NSURLSessionConfiguration` and the task classes as
plain data holders. `+defaultSessionConfiguration` throws, and nothing creates or resumes a task.

**Mechanism.** compat2 replaces the factory methods:

- `+sharedSession`
- `+sessionWithConfiguration:` and `+sessionWithConfiguration:delegate:delegateQueue:`
- `+default`/`+ephemeral`/`+backgroundSessionConfigurationWithIdentifier:`

They return private subclasses (`MBXURLSession`, `MBXURLSessionConfiguration`, `MBXDataTask`,
`MBXUploadTask`, `MBXDownloadTask`), so `isKindOfClass:` checks against the public classes still hold.

**Transport.** Darling's own `/usr/lib/libcurl.4.dylib` (curl 7.64.1, LibreSSL 2.8.3, zlib, nghttp2) is
opened with `dlopen` on first use. compat2 does not link it, so Darling builds without libcurl still load
compat2.

- **TLS backend.** `curl_global_sslset` picks LibreSSL, because Darling's Security framework cannot do
  SecureTransport.
- **CA bundle.** Taken from `MACBOX_CA_BUNDLE`, else the host's `/Volumes/SystemRoot/etc/ssl/certs/ca-certificates.crt`
  (Debian), or the Fedora or Alpine path. Verification stays on.

**Covered.**

- **Tasks.** Data, upload (data, file, request body stream) and download tasks, with completion handlers or
  delegates. `resume`, `cancel`, `state`, `taskIdentifier`, `original`/`currentRequest`, byte counters.
  `finishTasksAndInvalidate`, `invalidateAndCancel`, `get(All)TasksWithCompletionHandler:`.
- **Delegate callbacks.**
  - `didReceiveResponse:completionHandler:` (Allow and Cancel)
  - `didReceiveData:`, `didSendBodyData:`
  - `willPerformHTTPRedirection:` (accept, change or refuse)
  - `didWriteData:`, `didFinishDownloadingToURL:`, `didCompleteWithError:`, `didBecomeInvalidWithError:`
- **Threading and delivery.** Callbacks and completion handlers run on the delegate queue, a serial
  NSOperationQueue unless one is passed. As on macOS, completion-handler tasks get no data or completion
  delegate callbacks (checked against macOS).
- **HTTP behaviour.** Redirects are followed by compat2, not curl, so the delegate sees them. 301/302 POST
  and 303 become GET; the limit is 16 hops. Gzip and deflate are decoded. Chunked responses work. Cookies are
  kept per session (a curl share handle).
- **Headers and timeouts.** `HTTPAdditionalHeaders` apply, and request headers win over them. A
  form-urlencoded default content type is set, as on macOS. The request timeout is an idle timeout; the
  resource timeout is a total timeout.
- **Download files.** The temporary file exists during the handler and is deleted afterwards.
- **Responses.** An NSHTTPURLResponse subclass provides `MIMEType`, `textEncodingName`,
  `expectedContentLength` and `suggestedFilename` (with the MIME extension, as on macOS). `-[NSHTTPURLResponse
  valueForHTTPHeaderField:]` is added to Darling's class (case-insensitive).
- **Errors.** curl errors map to NSURLErrorDomain codes with `NSErrorFailingURLKey`:
  - refused connection → -1004
  - unknown host → -1003
  - timeout → -1001
  - TLS → -1200/-1202
  - cancel → -999
  - unsupported scheme → -1002

**Not covered.**

- Authentication challenges: the delegate method is never called, and URL credentials are ignored.
- `NSURLCache` and `NSHTTPCookieStorage` integration.
- `BecomeDownload`/`BecomeStream` dispositions, which are treated as Allow.
- Suspending a task that is already running.
- Resume data.
- WebSocket and stream tasks.
- Background sessions, which run in-process.
- Task metrics, `NSProgress`, and the Swift async API.

### NSURLComponents and NSURLQueryItem (`src/MBXURLComponents.m`)

**Darling's state.** The Darling classes have only `scheme`/`host`/`URL` (NSURLComponents) or nothing
(NSURLQueryItem).

**Mechanism.** compat2 replaces `+alloc`/`+allocWithZone:` on both classes so they hand out private
subclasses with their own storage. Parsing follows RFC 3986.

**Covered.**

- All component getters and setters, plain and `percentEncoded*`.
- `queryItems` and `percentEncodedQueryItems`.
- `string`, `URL`, `URLRelativeToURL:` and `rangeOf*`.
- macOS's encoding sets, as measured on macOS 26 (`tests/urlcomponents_test.m`):
  - `+`, `/` and `?` stay unencoded in query items; `&`, `=` and `#` are encoded.
  - `;` stays unencoded in paths.
  - `setUser:` leaves `:` alone, so `rangeOfUser` and `rangeOfPassword` then split it.
  - `setHost:` encodes `:` unless the host is a bracketed IP literal.
- macOS's validity rules: an authority with a relative path, a `//` path without an authority, or an
  unbracketed `:` in the host gives a nil `string`. `http://h:/` keeps its empty port.
- `rangeOf*` comes from parsing the resulting string, as macOS does. The host getter keeps IPv6 brackets.

### View-based NSTableView, NSTableCellView, NSTableRowView (`src/MBXTableView.m`)

**Darling's state.** Darling's Cocotron table (2023 code) draws only cells. `NSTableCellView` and
`NSTableRowView` are stubs that swallow every message.

**How the view-based mode works.** A table is view-based when its delegate implements
`tableView:viewForTableColumn:row:`. For such tables:

- **Drawing.** `-drawRow:clipRect:` asks the delegate for one view per visible cell, places it at
  `-frameOfCellAtColumn:row:`, and adds it as a subview. Cocotron still draws the background, grid and
  selection.
- **Reuse.** `-reloadData`, `-noteNumberOfRowsChanged` and scrolling move views into a reuse pool, which
  `-makeViewWithIdentifier:owner:` serves.
- **Clicks.** `-hitTest:` sends clicks on passive content (labels, image views, the cell view) to the table,
  so a click selects the row. Buttons and editable fields still get their clicks.
- **Editing.** Double-click cell editing is disabled.
- **Added API.** `-viewAtColumn:row:makeIfNecessary:`, `-rowForView:`, `-columnForView:`, and
  `-registerNib:forIdentifier:` (stored but unused).

**NSTableCellView.** `textField`, `imageView`, `objectValue` (set from the data source when it answers
`objectValueForTableColumn:`), `backgroundStyle` (forwarded to the subviews' cells) and `rowSizeStyle`.
Storage uses associated objects, so app subclasses work. The stub's swallowing `forwardInvocation:` is
replaced with NSView's, so unknown selectors raise again.

**Limits.**

- No row views: `rowViewAtRow:` returns nil, and `tableView:rowViewForRow:` is not called.
- No nibs or storyboards.
- No animations.
- Selected rows keep dark text on Cocotron's blue highlight (macOS uses white).
- Auto Layout constraints inside cell views are not solved for SDK-built apps. Frames and autoresizing work,
  and `mac-cc` apps get runtime/sdk's solver.

**Upgrade route.** Current darling-cocotron master implements view-based tables itself
(`_delegateMakesCellViews`). compat2 detects that and stands down. compat2's design is its own: the upstream
sources were read only to diagnose the old binary.

### NSDocument (`src/MBXTableView.m`, end)

**Darling's state.** `-saveToURL:ofType:forSaveOperation:completionHandler:` and
`-autosaveWithImplicitCancellability:completionHandler:` are `NSUnimplementedMethod()` stubs.

**Mechanism.** compat2 runs Darling's synchronous `-saveToURL:ofType:forSaveOperation:error:` and then calls
the handler on the main thread. Autosave reports success without writing.

### Foundation bug fixes (`src/MBXFoundationFixes.m`)

These are the bugs from runtime/sdk/README.md "Darling bugs in declared API". Each has a load-time probe.

| Bug | Fix |
|---|---|
| NSMutableIndexSet with several ranges: adding an index after a non-first range inserts it out of order (Apportable's insert puts it before the containing range) | Mutators (`add`/`remove` index(es)/range, `shiftIndexesStartingAtIndex:by:`) compute the normalised range list and rebuild the set through the only correct insertion path (prepending ranges in descending order). `indexesPassingTest:` and similar go through `addIndex:`, so they are covered. **Also found:** `-[NSIndexSet initWithCoder:]` reads every archived range from offset 0, so an unarchived multi-range set kept only its first range. compat2 decodes Darling's own format (NSUInteger pairs) itself. macOS-written archives use a different `NSRangeData` encoding and were not tested |
| `enumerateLinesUsingBlock:` calls the block per character; `enumerateSubstringsInRange:` ignores ByLines (value 0) | Lines, paragraphs and composed sequences are enumerated by compat2 (all terminators, enclosing ranges, Reverse, SubstringNotRequired, sub-ranges). Words and sentences still go to Darling |
| `commonPrefixWithString:options:` returns `@""` | Reimplemented on composed character sequences, honouring case-, diacritic- and literal options |
| NSJSONSerialization ignores `NSJSONWritingSortedKeys` (and escapes only `"` and `\`) | Writer replaced to match macOS output byte for byte: `\/` (unless WithoutEscapingSlashes), `\b\f\n\r\t`, `\u001f`, pretty layout (2 spaces, `" : "`, `[\n\n]` for empty), `%.17g` doubles, macOS key order (`"9" < "10" < "alpha" < "Beta"`), exceptions for invalid input, `isValidJSONObject:` |
| `NSCalendarIdentifierGregorian` holds `@"NSCalendarIdentifierGregorian"` | The 16 `NSCalendarIdentifier*` constants are rewritten in place to the CLDR identifiers. **New finding:** with a correct identifier, Darling's `-[__NSCFCalendar initWithCalendarIdentifier:]` crashes (for every identifier; the wrong constants had hidden this). compat2 replaces it with `CFCalendarCreateWithIdentifier`, which works (Buddhist year for 1970 = 2513, as on macOS). It also adds `+[NSCalendar calendarWithIdentifier:]` |
| `subpathsOfDirectoryAtPath:error:` returns bare names | `subpathsOfDirectoryAtPath:error:` and `subpathsAtPath:` reimplemented (relative paths, symlinked directories not followed, NSCocoaErrorDomain 260 for a missing directory) |
| A failed `removeItemAtPath:error:` reports NSPOSIXErrorDomain | `removeItemAtPath:error:` and `removeItemAtURL:error:` map POSIX errors to NSCocoaErrorDomain (ENOENT→4, EACCES/EPERM→513, EROFS→642, ENOSPC→640, else 512) with `NSFilePath`, `NSUnderlyingError` and `NSUserStringVariant` |

### libcxxfs: std::filesystem for Darling's libc++ (`libcxxfs/`)

**Darling's state.** Darling's `libc++.1.dylib` has no `std::__1::__fs::filesystem` symbols at all.

**What fs.cpp provides.** `fs.cpp` implements the out-of-line part on POSIX calls:

- **App 02's 8 symbols:** `path::__filename`, `path::__root_directory`, `__status`, `__create_directories`,
  `__remove_all`, and `recursive_directory_iterator`'s constructor, `__increment` and `__dereference`.
- **Path decomposition:** `__compare`, root name/path, relative path, parent path, stem, extension.
- **Operations:** `__symlink_status`, `__file_size`, `__create_directory`, `__remove`, `__current_path`,
  `__temp_directory_path`, `directory_entry::__do_refresh`.
- **Iterators:** `directory_iterator`, and the remaining `recursive_directory_iterator` members (`__pop`,
  `depth`, `options`).
- **Errors:** `filesystem_error`'s key function and `__create_what`, so exceptions carry the right typeinfo.

Copy, rename, permissions, `last_write_time`, canonical/absolute, `space`, and path iteration are not
implemented: an app that imports them still fails to load, with a clear dyld message.

- **Build (Mac, CLT).** `libcxxfs/build-mac.sh OUT` compiles `fs.cpp` against the SDK's libc++ headers
  (they define the ABI the apps use), names the result `/usr/lib/libc++.1.dylib`, and turns its libc++
  dependency into `LC_REEXPORT_DYLIB /usr/lib/libc++.D.dylib`. Every undefined symbol of the shim resolves in
  Darling's libc++ or libSystem (checked with `llvm-nm`; `memcpy` and friends through libSystem's
  re-exports).
- **Install (Linux), either way.**
  - `install.sh env SHIM DIR` (per process): run apps with
    `DYLD_LIBRARY_PATH=/Volumes/SystemRoot/DIR`, since dyld matches leaf names.
  - `install.sh prefix SHIM` (whole prefix, overlay upper layer, `darling shutdown`); `install.sh uninstall`
    reverts it.
- **How the original is installed.** Both routes install a copy of Darling's libc++ whose `LC_ID_DYLIB` is
  renamed in place to `/usr/lib/libc++.D.dylib`.

Two Darling dyld facts forced this design:

1. **@loader_path.** It is expanded from the *requested* path (`/usr/lib/...`), not from the directory
   where `DYLD_LIBRARY_PATH` found the shim. An absolute path is therefore needed.
2. **Duplicate install names.** dyld will not load a second image whose install name equals one already
   loaded. The renamed copy avoids that.

**Why not build with mac-cc.** mac-cc has no C++ headers. A Linux build would need LLVM libc++ headers
configured for Darwin, and their ABI must match the SDK headers the apps were built with. The "newer libc++"
alternative (replacing Darling's whole `libc++.1.dylib` with a current LLVM build) also fixes other new
symbols, but is a larger and riskier change for every Darling process.

## 4. For runtime/sdk owners

- **Headers.** `include/MacboxCompat2.h` and `include/MacboxCompat2AppKit.h` are clean-room declarations of
  the API compat2 makes work. Today `mac-cc` apps include them explicitly. To adopt them, move them into
  `runtime/sdk/include/Foundation/NSURLSession.h`, `NSURLComponents.h`, `AppKit/NSTableCellView.h`, and so on.
  Remove the "not declared" notes in `NSURLRequest.h`, `NSURL.h` and `AppKit/NSTableView.h`, and let
  `verify_symbols.py` count them as "compat" by scanning `libMacboxCompat2.dylib`.
- **mac-cc linking.** `mac-cc` could link the dylib by default (`-lMacboxCompat2`) or force-load its objects,
  as it does for the compat archives. Most of compat2 is method replacement on existing classes plus a few
  private subclasses, so it is safe to link into every Foundation app. The probes keep it inert where Darling
  is already right.
- **README updates.** The "Darling bugs" list in runtime/sdk/README.md can point here. Add the new findings
  in §6.

## 5. For crates/macbox-darling owners

- **Shipping.** Ship `libMacboxCompat2.dylib` with the runtime and add it to `DYLD_INSERT_LIBRARIES` for
  launched apps (scoped with `env`, see §2), next to or instead of research/real-apps Fix 3. Its overlap with
  Fix 3 is superseded, as described in §2.
- **std::filesystem.** Use `libcxxfs/install.sh prefix` once per prefix. It is the same overlay technique as
  research/real-apps Fix 2, and is reversible with `install.sh uninstall`. Alternatively set
  `DYLD_LIBRARY_PATH` per app.
- **NSURLSession needs.** It needs `/usr/lib/libcurl.4.dylib` in the prefix (stock Darling has it) and a CA
  file reachable from inside Darling (the host's, through `/Volumes/SystemRoot`).
- **Driver timeouts.** `darling shell` is setuid, so a hung app cannot be killed by `timeout`. `run-e2b.sh`
  relies on apps exiting; run-corpus.sh's `run_limited` pattern is the robust choice for a driver.

## 6. New Darling findings (not fixed, or fixed only in part)

- **Calendar init crash.** `-[__NSCFCalendar initWithCalendarIdentifier:]` crashes for valid identifiers.
  compat2 works around it, as described above.
- **Large unsigned NSNumbers.** `+[NSNumber numberWithUnsignedLongLong:]` with values above `INT64_MAX`
  stores `objCType` `i` and value -1. The JSON writer cannot recover it.
- **Request mutators.** `-[NSMutableURLRequest setValue:nil forHTTPHeaderField:]` and `-setHTTPBody:nil`
  crash. compat2 builds redirect requests from scratch to avoid them.
- **First click after editing.** Cocotron swallows the first click after a text field was being edited.
- **Window titles.** Document windows have empty X11 titles, as already listed in REPORT.md.
- **Index set archives.** `-[NSIndexSet initWithCoder:]` drops all but the first range (fixed for
  Darling-written archives, see §3).
- **NSTableCellView and NSTableRowView stubs.** They answer every unknown selector with a log line and 0,
  instead of raising.

## 7. Provenance and licences

- **compat2's code.** Everything in `runtime/compat2` was written from scratch for macbox from public API
  documentation, RFC 3986/9110, the C++17 standard and observed macOS behaviour. The licence is
  `MIT OR Apache-2.0`; `libcxxfs/fs.cpp` is `Apache-2.0 WITH LLVM-exception`, to match the libc++ headers it
  implements against.
- **Darling sources.** darling-cocotron and darling-foundation sources were read only to
  diagnose the shipped binaries. No code was copied.
- **Run-time dependencies.** These come from Darling's prefix and are not shipped by compat2: libcurl 7.64.1
  (curl licence, MIT-style), LibreSSL 2.8.3 (OpenSSL/ISC licences), zlib, nghttp2 (MIT).
- **Interface facts.** `src/mbx_curl.h` declares the curl API subset from curl's documentation (option and
  error numbers are interface facts).
- **libc++ headers.** The shim is compiled against the libc++ headers of the macOS SDK on the build Mac.
  Those are LLVM libc++ (Apache-2.0 WITH LLVM-exception). Only the compiled shim is used in Darling, and no
  SDK file is copied.
- **What was uploaded to E2B.** Only binaries compiled from macbox sources: the test apps, the corpus apps,
  and research/real-apps Fixes 2 and 3. The renamed `libc++.D.dylib` is a copy of Darling's own LLVM build,
  made inside the sandbox.

## 8. Reproduce

```sh
runtime/compat2/tests/mac-build.sh OUT          # on the Mac; outside restrictive sandboxes (see script)
# copy the repo's runtime/ and research/real-apps/{e2b,fixes/objc-literals} plus OUT to a macbox-darling-6g sandbox
runtime/compat2/tests/run-e2b.sh OUT            # prints results/summary.tsv (the table in §1)
```
