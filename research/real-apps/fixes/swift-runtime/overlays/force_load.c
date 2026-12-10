/* Clean-room part of the minimal Darwin overlay (macbox research/real-apps).
 * On current macOS the Swift "Darwin" overlay dylib also carries the small Swift modules that
 * the SDK splits out of it (_Builtin_float, _errno, _math, _signal, _stdio, _time, sys_time,
 * unistd, _DarwinFoundation1-3). Swift code that imports them references a
 * "__swift_FORCE_LOAD_$_<module>" marker symbol in that dylib (weakly, from the runtime's
 * libswift_Concurrency / libswiftObservation). Defining the markers lets those references
 * bind; the marker values are never read. */
#define MARKER(name) __attribute__((used, visibility("default"))) char name##_marker __asm__("__swift_FORCE_LOAD_$_" #name) = 0
MARKER(swiftDarwin);
MARKER(swift_Builtin_float);
MARKER(swift_errno);
MARKER(swift_math);
MARKER(swift_signal);
MARKER(swift_stdio);
MARKER(swift_time);
MARKER(swiftsys_time);
MARKER(swiftunistd);
MARKER(swift_DarwinFoundation1);
MARKER(swift_DarwinFoundation2);
MARKER(swift_DarwinFoundation3);
