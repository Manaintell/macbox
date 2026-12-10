# macbox MCP server: the observe → act loop

`macbox-mcp` exposes macbox to AI agents over MCP (stdio). Besides the single-action
tools (`screenshot`, `ui_tree`, `tap`, `tap_element`, `swipe`, `type_text`,
`press_button`, `launch`, `terminate`, `logs`, ...), it has three tools built to cut
round trips and tokens in the agent's observe → act loop:

| Tool | Replaces | What it does |
|------|----------|--------------|
| `observe` | `screenshot` + `ui_tree` | Screenshot (point-scaled) + compact UI tree in one call, with change detection |
| `act` | 2-10 single-action calls | Runs a list of steps in order, stops at the first failure, can return the next `observe` |
| `wait_for` | `sleep` + `ui_tree` loops | Polls with backoff until an element appears (or disappears) |

All existing tools behave as before; `screenshot` only gained optional arguments.

Recommended loop:

```
observe {only_interactive: true}
act {steps: [...], observe: {only_interactive: true}}   # repeat
```

## `observe`

Arguments (all optional):

| Arg | Default | Meaning |
|-----|---------|---------|
| `include_screenshot` | `true` | Include the image |
| `include_tree` | `true` | Include the compact UI tree |
| `only_interactive` | `false` | List only buttons, fields, cells, switches, links, tabs, ... as a flat list |
| `max_depth` | `25` | Deeper subtrees are summarized as `+N` |
| `max_nodes` | `300` | Lines beyond this are counted, not shown |
| `max_width` | screen width in points | Image width in px; `0` = full device resolution |
| `quality` | `80` | JPEG quality |
| `image_format` | `auto` | `auto` (smaller of PNG/JPEG), `jpeg`, `png` |
| `since` | none | A `state` token, or `"last"`; unchanged parts are omitted |

Reply: one text block, then the image (if any).

```
state: t41ad9f100688f5c6.s4f61f97f86885cdb (pass as `since` to skip unchanged parts next time)
Screenshot 390x844 px image/jpeg, 50629 bytes (device original 1170x2532 px). 1 image px = 1 device point (screen 390x844 pt, scale 3.00x): image coordinates can be passed to `tap` as-is.
UI (21 of 141 nodes, interactive only, device points; line = Role "label" id=identifier val=value @center_x,center_y widthxheight [off=disabled] [hidden] [+N=nodes below max_depth]): [omitted: 62 non-interactive hidden by only_interactive; 50 invisible; 8 unlabeled wrappers collapsed]
Button "Back" @38,69 60x44
Button "Edit" @355,69 50x44
SearchField "Search" val=Search @195,113 358x36
Cell id=settings.row.0 @195,172 390x44
...
```

### Compact tree

One line per node: `Role "label" id=identifier val=value @x,y wxh`, then flags
(`off` = disabled, `hidden` = reports invisible, `+N` = N nodes cut by `max_depth`).
`@x,y` is the element center in device points (pass it to `tap`). Center and size together
give the same frame as `ui_tree`'s JSON. The full tree is indented two spaces per level;
`only_interactive` gives a flat list. The tree goes through the same pruning as `ui_tree`:
invisible subtrees are dropped and unlabeled single-child wrappers are collapsed. The
header counts every node left out (`only_interactive`, `max_depth`, `max_nodes`, invisible,
collapsed wrappers; the counts add up to the total), so nothing is dropped silently.

Interactive roles are matched case-insensitively after removing an `XCUIElementType` or
`AX` prefix. The list covers WDA (`Button`, `TextField`, `Cell`, ...), macOS AX, and Chrome
DevTools roles on the electron backend (`button`, `textbox`, `link`, `option`, ...).

### Screenshot scale

By default the image is resized so **1 image pixel = 1 device point**: positions read off
the image are tap coordinates. The scale comes from the UI tree's root frame (this call's
tree, or else the last tree seen). Either is trusted only when its aspect ratio matches the
image within 2%, so a window-sized root or a rotation never gives a wrong scale. If no
usable point size is available, the image is sent at full resolution and the reply says the
point scale is unknown. When the image is
not in points (`max_width` given, or `0`), the reply gives the factor, e.g.
`1 image px = 0.3333 device points ... tap x = image x × 0.3333`. Images are never
upscaled. If a screenshot cannot be decoded, the original bytes are sent with a note.

### Change detection (`since`)

Every reply carries `state: t<hash>.s<hash>`. Each hash covers the raw device data (the
full UI tree / the original image bytes) **and** the rendering options, so:

- a change anywhere in the tree counts as a change, even in nodes `only_interactive` hides;
- asking for a different rendering (e.g. full tree after `only_interactive`) is never
  reported as unchanged.

With `since` set, a part whose hash matches is replaced by `... unchanged since \`since\``.
If every requested part matches, the reply is a single short line (~170 bytes on the wire)
with no image. `since: "last"` uses the most recent state this server returned. A token
that does not parse just means "send everything". Note that a status-bar clock tick
changes the screenshot hash; the tree hash is usually the more stable of the two.

## `act`

```json
{
  "steps": [
    {"tap_element": {"text": "Email"}},
    {"type": {"text": "a@b.c"}},
    {"tap_element": {"text": "Log In"}},
    {"wait_for_element": {"text": "Welcome", "timeout_ms": 5000}}
  ],
  "observe": {"only_interactive": true}
}
```

Step kinds (exactly one key per step): `tap {x,y}`, `tap_element {text}`,
`swipe {from_x,from_y,to_x,to_y,duration?}`, `type {text, element?}`, `button {name}`, `wait {ms}`
(max 60000), `wait_for_element {text,timeout_ms?,gone?}`, `launch {bundle_id}`,
`terminate {bundle_id}`. Each step runs the same code, with the same validation and errors,
as the matching single-action tool.

Semantics:

- Steps run in order. The first failure stops the batch. Later steps are listed as
  `skipped` and never reach the device. The result is `isError: true`.
- One line per step: `N. ok <step>: <message> (<ms> ms)`, `N. FAILED <step>: <error + Hint>`,
  or `N. skipped <step>`. The summary says that steps before the failure took effect, so the
  agent resends only the failing and skipped steps.
- `observe` runs after the steps **even if a step failed**, so the reply already shows the
  screen to recover from. If only that final observe fails, the result is not an error and
  says not to re-run the steps.
- Limits: 50 steps per call. Wall-clock budget is 10 minutes; once it is spent, the
  remaining steps fail or are skipped. Unknown step kinds or bad fields are rejected by
  schema validation before anything runs.

## Direct element actions (`DeviceBackend::element_actions`)

Backends can offer an optional capability, `macbox_core::ElementActions`: press a control or
set a field's text by naming it, without pointer or key events. Today only the darling backend
with the macbox inspector (`libmacbox_inspector.dylib`, docs/DARLING.md) has it. When it is
present:

- `tap_element` (and the `act` step) resolves the element with its usual matching, then, for
  an enabled `Button` / `PopUpButton` (and other button-like roles), calls `press_element`
  with that node's exact label (or identifier / value) and role. Text fields and other roles
  are still tapped, so they get keyboard focus. The reply says `Pressed ... directly`.
- `type_text` has an optional `element`: with the capability, the field's contents are
  **replaced** with `set_text` (`-setStringValue:`; no focus, the field's action is not sent).
  Without it, the field's centre is tapped and the text typed (appends). The `act` step
  `type {text, element}` does the same.
- Exact targets: `type_text` `element` and `tap_element` `text` also accept `path:<path>`,
  `id:<identifier>`, `value:<value>` and `label:<label>`, sent straight to the element action
  (no fuzzy matching). `ui_tree` with `raw: true` returns the inspector's tree per app with a
  `path` per node, so a field without a label (Notes' text field: `path:0/0/2`) can be filled.
  Without the capability these return Unsupported and send nothing.
- The pixel path is used only when the element action failed in a way that proves nothing
  happened (`NotFound`, `Unsupported`, no inspector socket). Timeouts and protocol errors are
  reported, never retried as a tap, so a press is never sent twice.

The CLI has the same actions: `macbox press <target> [--role R]`, `macbox set-text <target>
<text> [--role R]` and `macbox ui-tree --raw` (inspector tree with `path`s). A target is a
label, `id:<identifier>`, `value:<value>`, `label:<label>` or `path:<p>`.

## `wait_for`

`{text, timeout_ms? (default 10000, max 120000), gone? (default false)}`. Matching is the
same as `tap_element`: exact label, identifier or value first, then a case-insensitive
substring. Only visible elements count. Polls the UI tree with a 100 ms delay that grows
1.5x per poll up to 1 s. Each poll's backend call is bounded by the time left, with a
minimum of 1 s so a short timeout still makes one real check. It returns as soon as the
condition holds, with the element's tap point and the number of checks.

- Transient errors are retried until the deadline. The last one is reported on timeout.
- `Unsupported` (no UI tree on this backend) fails immediately instead of polling.
- On timeout the error lists the labels that were on screen.

## `screenshot` options

`max_width` (downscale, aspect kept, never upscaled) and `quality` (re-encode as JPEG).
With neither, the device's original bytes are returned unchanged. When used, the reply
states the device original size and the pixel → point mapping. The mapping is exact if a UI
tree has been seen for the current orientation; otherwise the reply says it is unknown.

## Measured savings

From `measure_observe_vs_screenshot_plus_ui_tree` in `crates/macbox-mcp/src/tests_batch.rs`
(run with `cargo test -p macbox-mcp measure -- --nocapture`). The screen is an iOS
settings-style tree as WDA reports it: nav bar, search field, 24 cells (icon, title,
detail, chevron; the rows below the tab bar reported invisible), a 4-tab bar and wrapper
chains: 141 nodes in all. The image is a
**synthetic** UI-like 1170x2532 PNG, so real screenshots compress differently. Token
counts are estimates: text ≈ bytes / 4; images ≈ w·h / 750 after fitting in 1568 px.

| | Before | After | Change |
|---|---|---|---|
| Tree text, same nodes | `ui_tree` JSON 7,988 B (~1,997 tok) | `observe` compact 3,790 B (~947 tok) | -53% |
| Tree text, interactive only | | 1,152 B (~288 tok) | -86% |
| Image | 1170x2532 PNG 1,715,494 B (~1,515 tok) | 390x844 JPEG 50,629 B (~439 tok) | -71% tokens |
| Wire bytes, screen + tree | 2,296,686 B in 2 calls | 71,855 B in 1 call | -97% |
| Unchanged screen (`since`) | (full payload again) | 173 B | |

`act` also folds a typical "tap field, type, tap button, wait, look" sequence of 5-6
calls into one call.
