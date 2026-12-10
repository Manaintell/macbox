# darling-notes: build a Mac app on Linux and use it in a sandbox

A small AppKit app (`NotesApp.m`) compiled **on Linux** with `runtime/scripts/mac-cc`
(clang + ld64.lld + macbox's clean-room headers, linked against Darling's libraries;
no Apple SDK, no Mac), bundled with `runtime/scripts/mac-bundle`, run under Darling on a
headless X display in an E2B sandbox (template `macbox-darling`, 2 vCPU / 4 GB), and driven
with clicks and typing.

```bash
cd <e2b-sdk-dir>   # a directory with the `e2b` npm package installed
REPO=/path/to/macbox OUT=./out SRC=/path/to/macbox/examples/darling-notes/NotesApp.m \
  node /path/to/macbox/examples/darling-notes/run-in-e2b.mjs
```

Measured (2026-12-10): compile 0.47 s, whole flow ~49 s, ~410 MB RAM used of 4 GB.

| Launched | After typing a note and clicking "Add note" |
|---|---|
| ![](screenshots/notes-1-launched.png) | ![](screenshots/notes-2-after-adding.png) |

Known issues found by this demo:
- Only the first note is added: Darling's AppKit leaves the NSTextField itself as first responder
  after `setStringValue:` ends editing, so the next click does not restart editing (X focus is not
  the cause; see docs/DARLING.md). Being fixed in Darling's AppKit; app-side workaround:
  `[[self.input window] makeFirstResponder:nil]` after `setStringValue:@""`.
- The clean-room headers lack `+[NSTextField labelWithString:]` and
  `+[NSButton buttonWithTitle:target:action:]`; this example uses plain initializers instead.
