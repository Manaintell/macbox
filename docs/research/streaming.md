# streaming

Live screen streaming for macbox. The best MVP is a "latest JPEG frame over WebSocket" stream with back-pressure: the server sends a frame only after the client acks the previous one, and old frames are dropped rather than queued. The bigger open question is not the transport but which frame source to use, so measuring capture latency on the target host is step 0.

There are three candidate sources:
1. vphoned `screen.screenshot`, which returns a base64 JPEG and is already in macbox-vphone.
2. QMP `screendump` as PPM, encoded to JPEG on the host with turbojpeg or jpeg-encoder.
3. WDA's built-in MJPEG server on port 9100.

Sources 1 and 3 encode inside the TCG guest, where the vCPUs are already about 95% busy. Source 2 moves the encode to the host but runs under QEMU's global lock.

The only vphoned screenshot timing found is 58–73 s on a 4-thread laptop, against the 60 s SCREENSHOT_TIMEOUT. No fps figure for a vphoned-based stream is known.

WDA MJPEG is not reachable today. The runner forwards only port 8100, macbox-wda has no MJPEG client, and it has not been tested under TCG/lavapipe.

For production, the three write-ups found all ended up on H.264 decoded in the browser with WebCodecs, carried over WebSocket or WebTransport, not WebRTC: Devin (WebTransport, drops frames older than 400 ms, requests a fresh keyframe), Helix (WebSocket H.264 plus a JPEG-polling fallback) and tapflow (WebSocket H.264 for iOS simulators). WebRTC from Rust is possible: str0m is Sans-IO with a request_keyframe API, webrtc-rs 0.21.x is still pre-1.0, and both are MIT/Apache.

The H.264 encoder choice in GPU-less sandboxes is the hard part:
- **openh264 crate:** BSD-2 copyright, but no patent cover when built from source (the default). Cisco covers fees only for its separately downloaded binary.
- **x264:** GPL, and the crate was last published in 2022. Ruled out.
- **VideoToolbox:** available on macOS hosts through objc2-video-toolbox.

**VNC/noVNC** (MPL-2.0) is the weakest fit. The vphone-linux launcher uses `-display none` and has no VNC option, and Devin moved away from VNC.

## Facts

- **existing frame source: vphoned**: vphoned `screen.screenshot {}` returns result.data as a base64 JPEG. macbox already implements it with a 60 s timeout (SCREENSHOT_TIMEOUT).  
  _source: /Users/krishnabenna/mac-template/crates/macbox-vphone/src/vphoned.rs:44,509-518; docs/research/vphone-linux.md:45_
- **vphoned screenshot latency**: vphone-ios-runner measured 'Laptop (4 threads): /v1/health 44 s, screenshot 58–73 s'. No timing for the c4d-standard-16 host was found. The JPEG resolution, quality and params are unknown.  
  _source: sarut0bi_vphone-ios-runner/docs/04-measurements.md:79; docs/research/critic.md:36_
- **guest CPU budget**: During a test, vCPU threads take about 95% of QEMU CPU and lavapipe about 4%. Any capture or encode done inside the guest (vphoned, WDA MJPEG) competes with the app under test.  
  _source: sarut0bi_vphone-ios-runner/docs/04-measurements.md:100_
- **QMP screendump as frame source**: QMP screendump runs under QEMU's global lock. PNG compression there throttles every vCPU, so use PPM. tap-latency.py polls PPM screendumps for screen-change detection. macbox already has QmpClient::screendump(path, format).  
  _source: YahiaAngelo_vphone-linux/docs/PERFORMANCE.md:357; tools/tap-latency.py:34-36; /Users/krishnabenna/mac-template/crates/macbox-vphone/src/qmp.rs:185_
- **WDA MJPEG server**: WDA serves raw MJPEG (multipart/x-mixed-replace, boundary --BoundaryString) on port 9100. Defaults are 10 fps, quality 25 and 100% scale; MAX_FPS is 60 and at most 4 frames can be pending per client before frames are dropped. Settings: mjpegServerFramerate, mjpegServerScreenshotQuality, mjpegScalingFactor.  
  _source: appium_WebDriverAgent/WebDriverAgentLib/Utilities/FBMjpegServer.m:24,28,37,151-216; docs/research/webdriveragent.md:89-94_
- **WDA MJPEG reachability**: The runner's QEMU forwards only hostfwd tcp:127.0.0.1:${WDA_PORT}-:8100, not 9100. macbox-wda has only GET /screenshot (base64 PNG) and no MJPEG client. A 9100 hostfwd is needed, and MJPEG under TCG/lavapipe is untested.  
  _source: sarut0bi_vphone-ios-runner/ci/vphone-ci-run.sh:147; /Users/krishnabenna/mac-template/crates/macbox-wda/src/lib.rs:192-206_
- **VNC availability**: The vphone-linux launcher always uses `-display none` and has no VNC/SPICE option. trollvnc appears only as an optional guest daemon with unknown config.  
  _source: YahiaAngelo_vphone-linux/run-vphone.sh:186; docs/research/vphone-linux.md:19,85_
- **noVNC**: noVNC is 'Licensed mainly under the MPL 2.0'. It requires WebSockets (websockify proxy for plain-TCP servers). Encodings include raw, copyrect, hextile, tight, ZRLE, JPEG and H.264.  
  _source: https://github.com/novnc/noVNC_
- **Devin streaming (stale frames)**: Verbatim: 'The gateway also checks each frame's age: a frame more than 400 ms old is dropped rather than sent late, and the viewer asks for a fresh keyframe.' They moved from WebSocket (TCP head-of-line: 'one lost packet can freeze the picture for a moment and then dump a burst of stale frames') to WebTransport over QUIC/UDP. A Moonlight-style jitter buffer 'holds each frame only as long as recent network delays require, between 15 and 250 ms, and skips the rare frame that arrives too late.'  
  _source: https://devin.ai/blog/devin-gets-a-gpu_
- **Devin streaming (VNC to H.264, CPU)**: Devin's desktop originally used VNC (changed rectangles over TCP), which struggles with fast-changing content. It is now H.264, decoded in the browser by WebCodecs on the hardware decoder. The low CPU (more than one core down to a few percent) comes from NvFBC capture plus NVENC on a T4 GPU, which does not carry over to GPU-less sandboxes. First frame was about 0.7 s on the GPU path vs 0.1 s on the CPU path.  
  _source: https://devin.ai/blog/devin-gets-a-gpu_
- **Helix JPEG fallback**: Helix ran H.264 over WebSocket with WebCodecs. Under congestion, frames queued in TCP and latency built up. Their fallback polls GET .../screenshot?format=jpeg&quality=70, about 100–150 KB per 1080p frame, capped at 10 fps with a 100 ms setTimeout. Adaptive quality: -10% if a frame takes over 500 ms, +5% if under 300 ms, minimum 2 fps. They avoid flapping by staying on JPEG until the user clicks retry. WebRTC was abandoned because it failed on enterprise networks.  
  _source: https://blog.helix.ml/p/we-mass-deployed-15-year-old-screen_
- **tapflow iOS simulator streaming**: tapflow sent IOSurface frames JPEG-encoded at about 30 fps over WebSocket (about 590 KB per scrolling frame). VideoToolbox H.264 (baseline, no B-frames) first added 267 ms p50 decode latency in WebCodecs because the SPS lacked max_num_reorder_frames=0. Rewriting the SPS brought it to 2.5 ms. Under backpressure, the relay drops the whole GOP until the next keyframe, because a dropped P-frame breaks every later frame that references it.  
  _source: https://dev.to/joduchan/we-switched-simulator-streaming-to-h264-and-it-felt-worse-heres-how-we-fixed-the-latency-pk9_
- **webrtc-rs**: webrtc crate 0.21.3, updated 2026-12-07, MIT/Apache-2.0, about 10.9M downloads. The README calls v0.21.x 'the pre-1.0 line, working towards a stable public API', where 'a minor bump may carry breaking changes'. It has a Sans-I/O `rtc` core.  
  _source: https://crates.io/crates/webrtc ; https://github.com/webrtc-rs/webrtc_
- **str0m**: str0m 0.26.0, updated 2026-11-22, MIT OR Apache-2.0. 'Sans I/O ... no internal threads or async tasks.' It does not include encode, decode or capture, and its README marks TURN unsupported. It has frame-level Writer::write(pt, wallclock, media_time, data), codec-specific RTP payloaders (h264, vp8, vp9, opus) and Writer::request_keyframe. The default crypto is aws-lc-rs. It is used in production as an SFU.  
  _source: https://crates.io/crates/str0m ; https://github.com/algesten/str0m ; https://docs.rs/str0m/latest/str0m/_
- **openh264 crate license/patents**: openh264 0.9.10, BSD-2-Clause, default feature `source` (bundled Cisco source). The `libloading` feature needs Cisco's prebuilt library. The README does not mention patents. Cisco's FAQ: 'Cisco is only covering the licensing fees for its own binary module.' Source users are 'responsible for paying all applicable license fees.' The binary licence requires a separate download to the end user's device, user enable/disable control, and the text 'OpenH264 Video Codec provided by Cisco Systems, Inc.'  
  _source: https://crates.io/crates/openh264 ; https://github.com/ralfbiedert/openh264-rs ; https://www.openh264.org/faq.html ; https://www.openh264.org/BINARY_LICENSE.txt_
- **openh264 performance**: Having nasm on PATH gives 'an up to 3x speed boost for encoding / decoding'. target-cpu=native speeds up YUV-to-RGB about 3x. Published benchmarks are single-threaded on a Ryzen 9 7950X3D. No numbers for a sandboxed or TCG-loaded host.  
  _source: https://github.com/ralfbiedert/openh264-rs_
- **x264**: x264 crate 0.5.0, last updated 2022-12-04, MIT wrapper. libx264 itself 'is released under the terms of the GNU GPL', with a commercial licence via x264licensing@videolan.org.  
  _source: https://crates.io/crates/x264 ; https://www.videolan.org/developers/x264.html_
- **VideoToolbox from Rust**: objc2-video-toolbox 0.3.2, Zlib OR Apache-2.0 OR MIT, bindings to VideoToolbox. Usable on macOS hosts (iOS simulator and macOS app targets) for hardware H.264 at low CPU.  
  _source: https://crates.io/crates/objc2-video-toolbox_
- **host-side JPEG encoders**: turbojpeg 1.5.1 (Unlicense OR MIT, links libjpeg-turbo). jpeg-encoder 0.7.1 ((MIT OR Apache-2.0) AND IJG, pure Rust, `simd` feature).  
  _source: https://crates.io/crates/turbojpeg ; https://crates.io/crates/jpeg-encoder_
- **WebTransport in Rust**: wtransport 0.7.2, MIT OR Apache-2.0, 'Implementation of the WebTransport (over HTTP3) protocol'.  
  _source: https://crates.io/crates/wtransport_

## Unknowns

- vphoned screen.screenshot latency on the production host (c4d-standard-16 or Apple Silicon KVM). The only figure is 58–73 s on a 4-thread laptop.
- vphoned screenshot JPEG resolution and quality, and whether it accepts quality, scale or format params (docs/research/critic.md:36).
- Cost of a QMP PPM screendump per frame (wall time and vCPU stall under the global lock) at 1290x2796, and whether screendump sees the reims-vgpu-rendered surface with `-display none`.
- Whether WDA's MJPEG server works under TCG/lavapipe, and its fps and guest CPU cost there. Port 9100 is not forwarded today.
- Whether QEMU `-vnc` would show the reims-vgpu surface; trollvnc port and config.
- Software H.264 encode CPU cost (openh264) at phone resolution on GPU-less sandbox hosts. No measurement found.
- The patent/royalty position for shipping openh264 built from source in a hosted SaaS (not legal advice; needs counsel). Whether the Cisco-binary conditions can be met server-side.
- Whether `xcrun simctl io` can stream video (vs per-call screenshot) for the macOS simulator backend in macbox-remote. Not researched.
- Devin's encoder settings (GOP, IDR policy, bitrate) are not disclosed.

## Recommendation

MVP (build now, no codec and no patent risk):
0. Measure first. Benchmark three frame sources on the target host: (a) vphoned screen.screenshot, (b) QMP screendump as PPM, encoded on the host with turbojpeg or jpeg-encoder at scale 0.5 and quality 60–70, and (c) WDA MJPEG on port 9100 after adding a hostfwd. For each, record ms per frame and how much it slows the vCPUs.
   - Default to (b) if a PPM dump is cheap, because the JPEG work then lands on host cores rather than the already-saturated TCG guest.
   - Keep (a) as the source that works without QMP.
   - (c) is opportunistic: it is cheap to wire because WDA already runs, but it is untested under TCG.
1. Add a per-device capture task that holds only the latest frame (a tokio::sync::watch-style slot). Capture runs only while at least one viewer is subscribed, at an adaptive interval: start at 2–5 fps, and use frame-diff or hash to skip unchanged frames. Never queue frames.
2. Serve the stream over WebSocket (axum or tokio-tungstenite) as binary JPEG messages with a small header (seq, capture timestamp, width, height, scale).
   - Use credit-based flow control: send the next frame only after the client acks the previous one, so frames never pile up in TCP (the Helix failure).
   - Drop any frame older than a threshold such as 400 ms (as Devin does).
   - Adapt quality as Helix does: -10% if a frame takes over 500 ms, +5% if under 300 ms.
   - Send input (tap/swipe) on the same socket through the existing vphoned or WDA input calls.
3. Also expose a plain multipart/x-mixed-replace MJPEG endpoint for zero-JS viewing and curl. Agents keep using the existing screenshot MCP tool; streaming is for humans watching.

Production path (only once measured need justifies it):
- Follow what Devin, Helix and tapflow converged on: H.264 baseline profile with no B-frames, max_num_reorder_frames=0, decoded with browser WebCodecs. Carry it over WebSocket first, then WebTransport via the wtransport crate (QUIC, no head-of-line blocking).
- Use a Moonlight-style 15–250 ms adaptive playout buffer.
- Drop stale frames older than 400 ms. Under backpressure, drop to the next keyframe and request an IDR on demand.
- Keep the JPEG path as a sticky fallback for bad networks, and stay on it until the user retries.
- Encoders:
  - On macOS hosts, use VideoToolbox through objc2-video-toolbox.
  - On Linux, use openh264 only after legal review: a source build is BSD-2 but carries no patent cover, and the Cisco-binary route has download and user-control conditions.
  - With a GPU, use NVENC/VA-API.
  - Do not use x264 (GPL, and the crate is stale).
- Consider WebRTC (str0m preferred: Sans-IO, MIT/Apache, request_keyframe, and you bring your own encoder; webrtc-rs is still pre-1.0) only if you need NAT traversal or peer-to-peer. It needs TURN and has enterprise-network problems (Helix).
- Do not build on VNC or noVNC: there is no host VNC in the vphone-linux launcher (`-display none`), noVNC is MPL-2.0, and Devin moved off VNC.
