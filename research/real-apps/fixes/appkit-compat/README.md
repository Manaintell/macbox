# Fix: missing modern AppKit and Foundation convenience methods (`libMacboxCompat.dylib`)

Darling's AppKit is based on Cocotron, and its Foundation covers roughly the macOS 10.9-era API.
Neither has several convenience methods that today's code uses everywhere. dyld cannot catch a
missing method, so the app loads and then fails with `unrecognized selector`. In a GUI app the
exception is often swallowed inside `applicationDidFinishLaunching:`, and the app keeps running
with no window. The corpus showed this for 04 and 16.

`../../e2b/check-selectors.py` lists, for each app, the selectors it sends (from
`tools/objc-selrefs.py`) that no Darling library implements. This dylib adds the following
methods from that list, using `class_addMethod`, and only when the class lacks the method:

- `+[NSButton buttonWithTitle:target:action:]`
- `+[NSTextField labelWithString:]`, `+[NSTextField wrappingLabelWithString:]`, `+[NSTextField textFieldWithString:]`
- `+[NSSlider sliderWithValue:minValue:maxValue:target:action:]`
- `-[NSGraphicsContext CGContext]`, which returns `graphicsPort`
- `-[NSTableView makeViewWithIdentifier:owner:]`, which returns nil so the delegate creates a new
  view. Cocotron's table is cell-based, so view-based rows may still not draw.
- `+[NSFont systemFontOfSize:weight:]` (the weight is ignored)
- `+[NSColor systemBlueColor]` and similar system and label colours, mapped to the classic colours
- `+[NSURLSessionConfiguration ephemeralSessionConfiguration]`, `-[NSURLSession finishTasksAndInvalidate]`
- `+[NSKeyedUnarchiver unarchivedObjectOfClasses:fromData:error:]`
- `-[NSDictionary writeToURL:error:]`, `-[NSArray writeToURL:error:]`

These are shims, not full implementations. They aim at "the app keeps going and behaves
sensibly", not at exact macOS behaviour.

Two larger gaps are **not** covered:
- Auto Layout anchors (`NSLayoutAnchor`, `activateConstraints:`)
- `-[NSViewController viewDidLoad]`, `+[NSWindow windowWithContentViewController:]` and `NSPersistentContainer`

Build it on a Mac with `build.sh`. Load it with
`DYLD_INSERT_LIBRARIES=/Volumes/SystemRoot/<linux path>/libMacboxCompat.dylib`, which Darling's dyld
honours and `darling shell` passes through. `../../e2b/run-corpus.sh` does this when `COMPAT=` is set.
A permanent install would put it into the prefix and add it the same way, or fold it into the
framework shims.

Results are in `../../REPORT.md`.
