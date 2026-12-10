# Pixel oracle: car-extract decoding vs macOS AppKit

Run on macOS 26.7.1, 2026-12-10, with `tests/oracle/oracle_run.py`. For each `/System/Applications`
catalog it takes up to 8 random **plain bitmap images**: layout 12 or 1003, not vector-based,
no appearance, glyph, localisation, direction, gamut or dimension attributes, universal or mac
idiom, part 181, and exactly one rendition per (name, scale). It renders each one with
`tests/oracle/oracle.m`, which uses public AppKit API only: `-[NSBundle imageForResource:]` and the
CGImage of the representation whose pixel size matches exactly, written as PNG. It then compares
that with the PNG `car-extract extract` wrote (`car-extract pngdiff`). Catalogs were read in place.

| result | images |
|---|---:|
| compared | 247 |
| within tolerance (alpha diff <= 1, colour diff <= 2 where both alphas >= 32) | **245** |
| of those, bit-exact (every RGBA byte equal) | **194** |
| ARGB (stored BGRA), all bit-exact | 139 (68 standalone deepmap2 bitmaps, 71 crops of packed atlases) |
| Gray (GA8): 55 bit-exact, 51 differ by <= 2 levels (AppKit's gray -> RGB conversion) | 106 (19 standalone deepmap2, 87 atlas crops) |
| not comparable: `golfball` (Contacts), a raw JPEG rendition that car-extract passes through as `.jpg` | 1 |
| size mismatch: `Player_Scrubber_Track` (TV), a 3-part sliced image whose 1x (9x7) and 2x (33x14) renditions differ in point size; AppKit answered the 1x request with the 2x rep. Our @2x PNG is bit-exact against it. | 1 |
| AppKit returned no image for the name (lookup, not decode): FindMy NotificationAuthIcon, SatelliteMap x2, ExploreMap; Journal multicolor_button; News ios_news_firstlaunch_button-solid; VoiceMemos VocalLayer_Onboarding | 7 |

What this shows:
- The deepmap2 decoder, ported from carfile-go, is correct. Its colour transform and channel order
  reproduce CoreUI's pixels exactly on every ARGB sample.
- The KCBC/LZFSE path is correct.
- The atlas crop (internal links, lower-left origin) is correct.
- Un-premultiplying is correct: output is straight-alpha PNG, compared with AppKit's straight-alpha PNG.

Writer check (same tool, on a bundle that contains our own `car-extract build` catalog): Logo @1x
and @2x and Badge light and dark (DarkAqua) come back bit-identical to the source PNGs.
`tests/oracle/colors.m` reads the named colours back through `+[NSColor colorNamed:bundle:]` in
Aqua and DarkAqua, and they match the spec.
