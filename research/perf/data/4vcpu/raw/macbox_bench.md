# macbox bench: `darling`

Started 2026-12-10T14:44:14.130Z · finished 2026-12-10T14:46:21.922Z · total 128 s · warmup 2 · runs 20 · schema v1

## Environment

| | |
|---|---|
| backend | `darling` |
| host | linux / x86_64 |
| cpu | Intel(R) Xeon(R) Processor @ 2.60GHz (4 logical CPUs) |
| memory | 5940 MiB |
| kernel | 6.1.190+ |
| macbox | 0.1.0 (git unknown) |
| qemu | n/a |

## Results

| scenario | status | n | median | p95 | mean ± sd | min – max | outliers | unit |
|---|---|---|---|---|---|---|---|---|
| status | ok | 20/20 | 0.0327 | 0.0696 | 0.0419 ± 0.0159 | 0.0299 – 0.0839 | 3 | ms |
| screenshot | ok | 20/20 | 68.8 | 87.5 | 72.6 ± 8.24 | 63.9 – 92.1 | 0 | ms |
| screenshot_fps_5s | ok | 20/20 | 14.5 | 15.0 | 14.4 ± 0.458 | 13.3 – 15.2 | 0 | fps |
| ui_tree | skipped | 0/20 | — | — | — | — | — | ms |
| install | ok | 20/20 | 0.580 | 0.648 | 0.561 ± 0.0816 | 0.410 – 0.688 | 0 | ms |
| launch | ok | 20/20 | 155 | 155 | 155 ± 0.538 | 154 – 156 | 0 | ms |
| tap_to_pixel_change | ok | 20/20 | 170 | 193 | 173 ± 8.08 | 168 – 198 | 2 | ms |

p95 is shown only when n ≥ 20. Times are ms (lower is better); fps is captures/s (higher is better).

## Skipped

- **ui_tree**: unsupported by backend 'darling': ui_tree: no accessibility bridge from Darling's AppKit to the host is known (no AT-SPI export, and macOS AX APIs are not wired up); use screenshot + tap by pixel

## Warnings

- **status**: 3 of 20 runs are outliers (> 10%): interference or caching effects likely
- **status**: high variance: stddev/mean = 0.38 (> 0.2)
- **launch**: terminate before launch failed (not found: app 'dev.macbox.demo' is not running (not launched in session /tmp/macbox-darling-1001)); the launch may have been warm
- **tap_to_pixel_change**: home before tap failed (unsupported by backend 'darling': press_button('home'): a Mac has no home/power/volume buttons; use a key name (return, escape, tab, backspace, delete, space, up/down/left/right) or an X keysym chord like 'ctrl+a'); taps start from whatever screen is showing
- **tap_to_pixel_change**: median 170.249 ms is < 3 × poll resolution 94.355 ms: result is quantization-limited

## Method

hyperfine-style: per scenario 2 warmup run(s) (discarded), then 20 measured run(s), each preceded by its prepare step. Timer: monotonic clock, raw samples in ns in the JSON. Reported: median, mean ± sample sd (n−1), min–max, p95 (nearest rank, only n ≥ 20), outliers = |modified Z| = |x − median| / MAD > 14.8 (hyperfine's rule; flagged, never dropped). Failed runs are listed under Errors and excluded from the statistics.

| scenario | measured span |
|---|---|
| status | timed: status() returns |
| screenshot | timed: one screenshot() returns |
| screenshot_fps_5s | back-to-back screenshot() for the window; value = captures / elapsed s |
| ui_tree | timed: ui_tree() returns |
| install | timed: install(artifact) returns (re-install after run 1) |
| launch | prepare: terminate(bundle_id); timed: launch(bundle_id) returns |
| tap_to_pixel_change | prepare: home + settle (2 identical screenshots); timed: tap() sent → end of first screenshot whose bytes differ (≤ 10 s) (resolution ≤ 94.4 ms) |

Tap-to-pixel-change compares the encoded screenshot bytes (FNV-1a hash), not decoded pixels: any byte change counts, so encoder noise, a blinking cursor or a clock tick can trigger early detection, and the value is an upper bound within one screenshot duration of the true change.
