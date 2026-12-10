# Fix: Objective-C constant literals (`NSConstantArray` and related classes)

When the deployment target is macOS 11 or later, Apple clang (checked with clang 21, SDK 27, and
targets 11, 12, 13 and 14) compiles `@[...]`, `@{...}`, `@42` and `@1.5` into static objects in
the binary. Their `isa` is bound by name:

| Class | Bound from | Object layout (from the binary's `__objc_*obj` sections) |
|---|---|---|
| `NSConstantArray` | CoreFoundation | `{ isa; uint64 count; id *objects }` |
| `NSConstantDictionary` | CoreFoundation | `{ isa; uint64 options; uint64 count; id *keys; id *objects }` |
| `NSConstantIntegerNumber` | Foundation | `{ isa; const char *objCType; int64 value }` |
| `NSConstantDoubleNumber` | Foundation | `{ isa; double value }` |
| `NSConstantFloatNumber` | Foundation | `{ isa; float value }` |

Darling's frameworks do not define these classes. Any binary that uses literals is refused at load:
`dyld: Symbol not found: _OBJC_CLASS_$_NSConstantArray`. In the corpus, that is 3 of 7
Objective-C programs (03, 12, 14). A target of 10.15 or earlier does not emit them.

## Two remedies

1. **Build side (no Darling change).** Add
   `-fno-constant-nsarray-literals -fno-constant-nsdictionary-literals -fno-constant-nsnumber-literals`.
   The `*-nolit` rows of the corpus are built this way, and `03-objc-foundation-cli-nolit` passes
   22/22 checks unmodified otherwise. A macbox build step can add these flags on its own.
2. **Runtime side (unmodified binaries).** This directory adds the classes to Darling.
   - `ConstantLiterals.m` is macbox's own implementation. It reads the fields through raw
     offsets, so it does not depend on the superclass's ivar layout. The objects are immortal, so
     retain and release do nothing.
   - `build.sh` (run on a Mac) builds two shims. The `CoreFoundation` shim holds the array and
     dictionary classes. The `Foundation` shim holds the number classes. Each shim also
     re-exports (`LC_REEXPORT_DYLIB`) the original framework under a renamed install name.
     `CoreFoundatio0.tbd` and `Foundatio0.tbd` are macbox-written link-time stand-ins for those
     renamed originals.
   - `install-objc-literals.sh` (run in the sandbox) works in the prefix's overlay upper layer.
     It copies Darling's two frameworks, patches their `LC_ID_DYLIB` in place to the
     same-length names `…/CoreFoundatio0` and `…/Foundatio0`, then puts the shims at the
     original paths. `/usr/libexec/darling` is not modified, and `uninstall` removes the files.

Limits:
- The shims are x86_64-only, so i386 Darling processes can no longer load
  CoreFoundation/Foundation.
- Installing runs `darling shutdown`.
- Only the methods that the corpus and common code need are implemented: count, indexing,
  lookup, enumeration, mutable copies, the number accessors, `getValue:` and `description`.
  Methods that the abstract `NSArray`, `NSDictionary` and `NSNumber` build on top of these
  primitives are inherited.

Results are in `../../REPORT.md`.
