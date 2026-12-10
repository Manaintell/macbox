# Embed the live sandbox screen in any web page

`macbox view` serves a minimal full-bleed viewer at `/embed`. Put it in an `<iframe>` and the
page shows the sandbox's screen live (a Mac app under Darling, a simulator, an Electron app).
With `interactive=1`, the default, people can click, drag, scroll and type into it.

```html
<iframe src="https://VIEW-HOST/embed?token=TOKEN" style="border:0;width:100%;aspect-ratio:16/10" title="Live app"></iframe>
```

![A live Darling app (macbox Notes) inside an iframe on a local test page](img/embed-demo.png)

## Serving it

```bash
TOKEN=$(openssl rand -hex 24)
macbox --backend darling view --listen 0.0.0.0:7701 --token "$TOKEN" \
  --embed-origins https://docs.example.com,https://app.example.com \
  --install NotesApp.app --launch dev.macbox.notes
# viewing darling at http://0.0.0.0:7701/ (Ctrl-C to stop)
# embed: <iframe src="http://0.0.0.0:7701/embed?token=<TOKEN>" ...></iframe>
```

| Flag | Meaning |
|---|---|
| `--listen ADDR` | Address to serve on. The default is `127.0.0.1:7701`. A non-loopback address needs `--token` (or `--allow-remote` behind your own authenticating proxy). |
| `--token TOKEN` (env `MACBOX_VIEW_TOKEN`) | Every request needs this token: `?token=` or `Authorization: Bearer`. It must be 16 to 256 URL-safe characters (`A-Z a-z 0-9 - _ . ~`). |
| `--view-token TOKEN` (env `MACBOX_VIEW_ONLY_TOKEN`) | A second token that can watch but not control. The server refuses its input events. |
| `--embed-origins LIST` | The sites that may frame `/embed`, as comma-separated `https://host[:port]` entries, or `*` for any site. `*` requires `--token`. |

The token is never printed (the URL shows `<TOKEN>`) and never logged. Refused requests are logged
with their path only. `--json` prints `{"url", "embed_url", "backend", "listen", "token_required"}`.

## `/embed` query parameters

| Param | Default | Meaning |
|---|---|---|
| `token` | none | Required when the server has a token. It is passed on to `/ws`. |
| `interactive` | `1` | `1` forwards input. `0` is view-only in the page: no input is sent and parent taps are ignored. To enforce view-only on the server, hand out a `--view-token`. |
| `fps` | none | Frame cap. The server sends at most this many frames per second (1 to 60) on this connection. |
| `fit` | `contain` | `contain` letterboxes the whole screen into the iframe, keeping its aspect ratio. `cover` fills the iframe and crops. |
| `scale` | `1` | Screenshot pixels per device point: `1` for Darling, Electron and Mac, `3` for most iPhone screenshots. |

### Input mapping (`interactive=1`)

- **Click** sends a `tap`. **Drag** sends a `swipe` with the drag's duration. Coordinates are mapped from the
  scaled canvas to device points, letterbox and crop offsets included. Clicks on the letterbox bars are ignored.
- **Scroll wheel** sends a `swipe` with touch semantics (the content follows the finger). The stream has no
  scroll event, so on Darling a wheel scroll is a mouse drag.
- **Keyboard:** click the screen first to focus it. Printable keys are batched into `text` events
  (every 60 ms). Enter, Backspace, Tab, Escape, Delete, the arrow keys and Page Up/Down become
  `button` events (`return`, `backspace`, and so on). Shortcuts with Ctrl, Cmd or Alt stay with the browser.
  Paste sends the clipboard text.
- **Rate limit:** each connection gets 20 events per second, with bursts up to 40. The server
  answers events over the limit with `{"ok":false,"error":"rate limited..."}` and does not forward them.

### Talking to the parent page

The iframe posts to its parent:

- `{type: 'macbox:ready', width, height, interactive}`: sent on the first frame and whenever the
  screen size changes, in device points.
- `{type: 'macbox:disconnected'}`: sent when the stream drops. The page reconnects by itself and shows a small
  "reconnecting..." badge.

The parent can tap at a point given in the same device-point units. Only the direct parent is
accepted, and only with `interactive=1`.

```js
const frame = document.querySelector('iframe');
addEventListener('message', (e) => {
  if (e.source === frame.contentWindow && e.data.type === 'macbox:ready') console.log(e.data.width, e.data.height);
});
frame.contentWindow.postMessage({ type: 'macbox:tap', x: 270, y: 216 }, 'https://VIEW-HOST');
```

## Security model

- **Tokens.** With `--token`, `/`, `/embed`, `/frame`, `/mjpeg` and `/ws` all return 401 without a valid
  token. The comparison runs in constant time. A token in the iframe URL is visible to anyone
  who can read your page's HTML, so treat an embedded token as "anyone who sees this page can use the
  sandbox". Use a per-viewer or per-session token, a short-lived sandbox, and
  `--view-token` for read-only audiences. Both HTML pages send `Referrer-Policy: no-referrer`, so the
  token does not leak through `Referer`. Rotate a token by restarting `macbox view`.
- **Framing.** `/embed` sends `Content-Security-Policy: ... frame-ancestors 'self' <origins>` (or
  `frame-ancestors *` with `--embed-origins '*'`) and no `X-Frame-Options`. Without
  `--embed-origins`, only the server's own origin can frame it. The full viewer `/` is never
  frameable (`frame-ancestors 'none'`, `X-Frame-Options: DENY`). Browsers then refuse to render
  `/embed` inside pages from other origins, which blocks clickjacking.
- **Origins.** A browser request that carries `Origin` (every WebSocket handshake does) is
  accepted only from the server's own origin (`Origin` matches `Host`) or from a listed embed origin
  (any origin, with `*`). This blocks cross-site WebSocket hijacking even when someone has the
  token. Clients without `Origin`, such as curl and scripts, pass the origin check but still need the token.
- **View-only.** `interactive=0` is a page setting, and anyone with a full token can still send input.
  A `--view-token` is enforced by the server: its `/ws` connection gets frames, and every
  input event is answered `{"ok":false,"error":"view-only access..."}`.
- **Loopback without a token.** This works as before: only loopback `Host` names are accepted, which
  blocks DNS rebinding, and foreign origins are refused unless listed. With a token the loopback-Host rule
  is dropped, because an attacker cannot know the token, so a proxy or tunnel may serve it under any name.
- **TLS.** `macbox view` speaks plain HTTP. Put TLS in front of it with E2B's proxy or your own reverse proxy.
  Browsers block an `http://` iframe inside an `https://` page anyway.

## Exposing it from E2B

E2B gives every sandbox port a public `https://` host. Start the viewer on `0.0.0.0` inside
the sandbox and ask the SDK for the host:

```js
import { Sandbox } from 'e2b'
import crypto from 'crypto'

const sbx = await Sandbox.create('macbox-6g')
const token = crypto.randomBytes(24).toString('hex')
await sbx.files.write('/tmp/tok', token)
await sbx.commands.run(
  `TOK=$(cat /tmp/tok); rm /tmp/tok; MACBOX_VIEW_TOKEN=$TOK nohup macbox --backend darling view ` +
  `--listen 0.0.0.0:7701 --embed-origins https://docs.example.com ` +
  `--install ~/NotesApp.app --launch dev.macbox.notes >/tmp/view.log 2>&1 &`)
const src = `https://${sbx.getHost(7701)}/embed?token=${token}`
// -> <iframe src="${src}">
```

E2B's proxy passes the browser's `Host` through, so the viewer's own WebSocket passes the origin check,
and it terminates TLS, so `/ws` becomes `wss://`. Pass the token through a file or an environment
variable, not on the command line, where `ps` can see it. The URL works for as long as the sandbox lives.

## Exposing it from your own server

Keep `macbox view` on loopback and put a TLS reverse proxy in front of it. Forward `Host` and
WebSocket upgrades, and do not log query strings, because the token is in them:

```nginx
server {
  listen 443 ssl;
  server_name sandbox.example.com;
  # ssl_certificate ... ;
  access_log off;   # or a log_format that logs $uri (no query string) instead of $request
  location / {
    proxy_pass http://127.0.0.1:7701;
    proxy_http_version 1.1;
    proxy_set_header Host $host;
    proxy_set_header Upgrade $http_upgrade;
    proxy_set_header Connection "upgrade";
    proxy_read_timeout 1h;   # /ws and /mjpeg are long-lived
    proxy_buffering off;
  }
}
```

```bash
MACBOX_VIEW_TOKEN=$TOKEN macbox --backend darling view --listen 127.0.0.1:7701 --embed-origins https://docs.example.com
```

Caddy works the same way (`reverse_proxy 127.0.0.1:7701` forwards `Host` and upgrades by default).

## Verified end to end (2026-12-10, E2B template `macbox-6g`)

macbox was built from this tree inside the sandbox (`cargo build -p macbox-cli`, 46 s), and
`examples/darling-notes` ran under Darling (1280x800 screen). Three viewers ran on
`0.0.0.0:7701` (`--embed-origins '*'`), `:7702` (a list that left out the test page) and `:7703` (exactly
the test page's origin), each given the token through `MACBOX_VIEW_TOKEN`. Headless Chromium loaded a local page on
`http://127.0.0.1:8765` that frames `https://7701-<id>.e2b.app/embed?token=...` in a 960x560
iframe. All 16 checks passed:

- `macbox:ready` arrived with `{width:1280,height:800}`. The screen was letterboxed to 896x560
  CSS px at offset (56, 84).
- A click on the text field inside the iframe, typing "Typed through an iframe" and a click on
  "Add note" became 14 forwarded input events. The app logged `ADD Typed through an iframe` and
  shows "1. Typed through an iframe" (below). The canvas inside the iframe held keyboard focus.
- A parent `postMessage({type:'macbox:tap'})` became exactly one tap. With `interactive=0`
  (`fit=cover`, `fps=5`), clicks, keys and parent taps sent nothing.
- No token, a wrong `?token=` and a wrong `Bearer` returned 401, as did `/ws` with a wrong token. An iframe with a wrong token
  shows only the 401 JSON. The right token returned 200 `image/png`.
- `:7702` was refused by Chromium: *"Framing ... violates the following Content Security Policy
  directive: frame-ancestors 'self' https://not-the-test-page.example"*. `:7703` framed and
  streamed. This also shows that E2B's proxy keeps `Host`, so the same-origin `/ws` check passes.
- The token appeared in none of the server logs. Rejections log `path=/embed` and similar.

![After clicking and typing inside the iframe](img/embed-demo-typed.png)

## Library use

`macbox_stream::secured_router(hub, ViewerGuard { .. }, EmbedConfig { token, view_token, origins, .. })`
builds the same router for your own server. `router(hub)` (macboxd mounts it behind its own auth)
also serves `/embed`, with `frame-ancestors 'self'`.
