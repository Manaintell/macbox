# webdriveragent

appium/WebDriverAgent (WDA) is an XCTest UI-test bundle. Its never-ending test, testRunner, starts an in-process HTTP server (default port 8100) that serves a WebDriver/W3C-style JSON API with WDA-specific /wda/* extensions, plus a raw MJPEG screen stream (default port 9100). Every JSON reply uses the same envelope: {"sessionId": <id or null>, "value": ...}. Errors set a non-200 HTTP status and put {"error","message","traceback"} inside "value". Routes need a session unless they are registered with .withoutSession. A session route is served at /session/:sessionID/<path>; a .withoutSession route is served at /<path>. Many routes are registered both ways. WDA has no route that installs an app: it can only launch, activate, terminate and query apps that are already installed (by bundleId), plus launchUnattached through LSApplicationWorkspace. For macbox this means installing has to happen elsewhere (for example in the vphone-linux or device-side tooling), while WDA covers screenshot, tap, swipe, type, UI tree and app lifecycle.

## Facts

- **server/port**: HTTP API default port range starts at 8100 and covers 100 ports (DefaultStartingPort=8100, DefaultPortRange=100). WDA tries each port in turn until one binds.  
  _source: appium_WebDriverAgent/WebDriverAgentLib/Utilities/FBConfiguration.m:26-28, WebDriverAgentLib/Routing/FBWebServer.m:93-111_
- **server/port**: Port override order: the process argument `--port <n>` is checked first, then the environment variable USE_PORT. Either one fixes a single port. The environment variable USE_IP picks the interface to bind to.  
  _source: appium_WebDriverAgent/WebDriverAgentLib/Utilities/FBConfiguration.m:123-146,465-474_
- **server/port**: At startup WDA logs its URL as `ServerURLHere->http://<ip>:<port><-ServerURLHere`, which can be parsed to discover the URL. The host is USE_IP, else the wifi IP, else 127.0.0.1.  
  _source: appium_WebDriverAgent/WebDriverAgentLib/Routing/FBWebServer.m:29-30,125-126_
- **server/extra routes**: GET /health (standalone) returns HTML `<!DOCTYPE html><html><title>Health Check</title><body><p>I-AM-ALIVE</p></body></html>`. GET /wda/shutdown returns the plain string "Shutting down" and then stops the server. GET /calibrate is deprecated.  
  _source: appium_WebDriverAgent/WebDriverAgentLib/Routing/FBWebServer.m:269-303_
- **runner**: The server is started from the XCTest method -[UITestingUITests testRunner], which runs `[[FBWebServer alloc] init]` and then `startServing`. WDA therefore has to be run as an XCUITest (XCTest runtime / testmanagerd), not as a plain app. setUp reads the environment variables ENABLE_AUTOMATIC_SCREEN_RECORDINGS and ENABLE_AUTOMATIC_SCREENSHOTS.  
  _source: appium_WebDriverAgent/WebDriverAgentRunner/UITestingUITests.m:1-80_
- **routing/session prefix**: FBRoute GET/POST/DELETE default to requiresSession=YES, and their path is prefixed with `/session/:sessionID`. `.withoutSession` sets requiresSession=NO and drops the prefix. The empty path "" maps to `/session/:sessionID` (GET returns session info; DELETE deletes the session).  
  _source: appium_WebDriverAgent/WebDriverAgentLib/Routing/FBRoute.m:29,86-121,124-128_
- **routing/invalid session**: A session route called with an unknown sessionID raises FBSessionDoesNotExistException, which maps to noSuchDriver: HTTP 404, error "invalid session id".  
  _source: appium_WebDriverAgent/WebDriverAgentLib/Routing/FBRoute.m:153-172; WebDriverAgentLib/Routing/FBExceptionHandler.m:22-24; WebDriverAgentLib/Routing/FBCommandStatus.m:76,75-76(msg list)_
- **request parsing**: The request body is parsed as JSON into `request.arguments`; invalid or empty JSON becomes {}. Query string items and path params (for example sessionID, uuid, and query `format`) go into `request.parameters`.  
  _source: appium_WebDriverAgent/WebDriverAgentLib/Routing/FBWebServer.m:244-249; WebDriverAgentLib/Routing/FBHTTPServer.m:669-682_
- **response envelope**: Every JSON response is {"sessionId": activeSession.identifier or null, "value": <value or null>}. On error, value = {"error": <string>, "message": <string or "">, "traceback": <string or "">}. Headers: Content-Type `application/json;charset=UTF-8`, pretty-printed JSON. The HTTP status comes from the command status.  
  _source: appium_WebDriverAgent/WebDriverAgentLib/Routing/FBResponsePayload.m:107-122; WebDriverAgentLib/Routing/FBResponseJSONPayload.m:39-55_
- **error codes**: error string -> HTTP status: "unknown error" 500; "unable to capture screen" 500; "no such element" 404; "invalid element state" 400; "invalid argument" 400; "stale element reference" 404; "invalid selector" 400; "no such alert" 404; "unexpected alert open" 500; "unknown method" 405; "session not created" 500; "invalid coordinates" 400; "unsupported operation" 500; "unknown command" 404; "timeout" 408; "element not visible" 400; "invalid session id" 404.  
  _source: appium_WebDriverAgent/WebDriverAgentLib/Routing/FBCommandStatus.m:11-78_
- **unknown routes**: Unmatched GET/POST/DELETE /* (no session needed) returns the "unknown command" error with HTTP 404.  
  _source: appium_WebDriverAgent/WebDriverAgentLib/Commands/FBUnknownCommands.m:26-29; WebDriverAgentLib/Routing/FBCommandStatus.m:64-65_
- **GET /status**: Registered as GET /status, withoutSession and standalone. value = {"ready":true, "message":"WebDriverAgent is ready to accept commands", "state":"success", "os":{"name","version","sdkVersion","testmanagerdVersion"}, "ios":{"simulatorVersion" (simulator only), "ip": wifiIP or null}, "build":{"time","productBundleIdentifier" (default com.facebook.WebDriverAgentRunner, or env WDA_PRODUCT_BUNDLE_IDENTIFIER), optional "upgradedAt", optional "version"}, "device": "iphone"|"ipad"|"apple tv"|"Unknown"}. The top-level sessionId is the active session or null.  
  _source: appium_WebDriverAgent/WebDriverAgentLib/Commands/FBSessionCommands.m:52,173-229,459-470_
- **GET /wda/healthcheck**: Session not required. Returns value null on OK, or "unknown error" "Health check failed".  
  _source: appium_WebDriverAgent/WebDriverAgentLib/Commands/FBSessionCommands.m:55,231-237_
- **POST /session**: Session not required. The body must contain a "capabilities" dictionary, otherwise HTTP 500 "session not created" with message "'capabilities' is mandatory to create a new session". Capabilities are W3C {"alwaysMatch":{...},"firstMatch":[{...}]}, and the `appium:` prefix is stripped. Example: {"capabilities":{"alwaysMatch":{"bundleId":"com.x.y","arguments":[],"environment":{},"shouldWaitForQuiescence":true,"forceAppLaunch":true}}}. Creating a session kills any existing one first.  
  _source: appium_WebDriverAgent/WebDriverAgentLib/Commands/FBSessionCommands.m:44,91-127,247-260; WebDriverAgentLib/Utilities/FBProtocolHelpers.m:16-19,119-145_
- **POST /session response**: value = {"sessionId": <id>, "capabilities": {"device": "iphone"|..., "sdkVersion": <iOS version>}}. The id also appears in the top-level envelope "sessionId", so read value.sessionId (or the top-level sessionId).  
  _source: appium_WebDriverAgent/WebDriverAgentLib/Commands/FBSessionCommands.m:126,446-453,474-489; WebDriverAgentLib/Routing/FBResponsePayload.m:109_
- **session capabilities**: Capability keys: bundleId, initialUrl, forceAppLaunch (default true), shouldWaitForQuiescence (default true), arguments, environment, appLaunchStateTimeoutSec, maxTypingFrequency, shouldUseSingletonTestManager, disableAutomaticScreenshots, shouldTerminateApp, eventloopIdleDelaySec, useNativeCachingStrategy, forceSimulatorSoftwareKeyboardPresence, plus settings such as shouldUseCompactResponses, elementResponseAttributes, waitForIdleTimeout, accessibilityDeadline and defaultAlertAction. Omitting bundleId creates a session with no app under test.  
  _source: appium_WebDriverAgent/WebDriverAgentLib/Utilities/FBCapabilities.m:11-24; WebDriverAgentLib/Commands/FBSessionCommands.m:262-358_
- **session lifecycle**: GET /session/:id returns the session info. DELETE /session/:id (standalone) kills the session and returns value null.  
  _source: appium_WebDriverAgent/WebDriverAgentLib/Commands/FBSessionCommands.m:50-51,162-171_
- **screenshot**: GET /screenshot (no session) and GET /session/:id/screenshot are both standalone. value = base64 string (NSDataBase64EncodingOptions 0, no line breaks) of a PNG image. The capture is re-encoded to PNG through FBImageProcessor with uti UTTypePNG. Failure returns HTTP 500 "unable to capture screen".  
  _source: appium_WebDriverAgent/WebDriverAgentLib/Commands/FBScreenshotCommands.m:21-22,29-38; WebDriverAgentLib/Categories/XCUIDevice+FBHelpers.m:196-200; WebDriverAgentLib/Utilities/FBScreenshot.m:48-95_
- **screenshot quality**: Setting screenshotQuality: 1 or 2 = JPEG source, 3 = HEIC source, other values = PNG. The default is 3. The final output is still re-encoded as PNG.  
  _source: appium_WebDriverAgent/WebDriverAgentLib/Utilities/FBScreenshot.m:48-59,90; WebDriverAgentLib/Utilities/FBConfiguration.m:346_
- **tap**: POST /session/:id/wda/tap (session required; there is NO /wda/tap/0 route and no session-less variant). Body {"x":<num>,"y":<num>} in screen points relative to the active app. If both are omitted it taps the app or element itself. Sending only one of x/y gives HTTP 400 "invalid argument" "Both x and y coordinates must be provided". The element variant is POST /session/:id/wda/element/:uuid/tap. Success value is null.  
  _source: appium_WebDriverAgent/WebDriverAgentLib/Commands/FBElementCommands.m:118-119,502-512,699-772_
- **doubleTap/touchAndHold**: POST /session/:id/wda/doubleTap takes {"x","y"}. POST /session/:id/wda/touchAndHold takes {"x","y","duration": seconds}.  
  _source: appium_WebDriverAgent/WebDriverAgentLib/Commands/FBElementCommands.m:90-102,302-343_
- **drag/swipe**: POST /session/:id/wda/dragfromtoforduration takes body {"fromX","fromY","toX","toY","duration"}. duration is in SECONDS and is the press duration before the drag. Coordinates are relative to the active app (the element variant uses /wda/element/:uuid/dragfromtoforduration). Errors return HTTP 400 "invalid element state".  
  _source: appium_WebDriverAgent/WebDriverAgentLib/Commands/FBElementCommands.m:109-110,449-478_
- **swipe by direction**: POST /session/:id/wda/swipe takes {"direction":"up"|"down"|"left"|"right", optional "velocity", optional "x","y"}. A missing direction gives HTTP 400 "Missing 'direction' parameter".  
  _source: appium_WebDriverAgent/WebDriverAgentLib/Commands/FBElementCommands.m:81-82,480-500_
- **W3C actions**: POST /session/:id/actions (session required) takes body {"actions":[{"type":"pointer","id":"finger1","parameters":{"pointerType":"touch"},"actions":[{"type":"pointerMove","duration":0,"x":100,"y":200},{"type":"pointerDown","button":0},{"type":"pause","duration":100},{"type":"pointerMove","duration":500,"x":100,"y":600},{"type":"pointerUp","button":0}]}]}. Source types: pointer, key, none. Pointer item types: pointerMove, pointerDown, pointerUp, pointerCancel, pause. Key item types: keyDown, keyUp. pointerType is mouse, pen or touch. origin defaults to "viewport"; "pointer" or an element dict are also accepted. Durations are in milliseconds. Failure returns HTTP 500 "unknown error".  
  _source: appium_WebDriverAgent/WebDriverAgentLib/Commands/FBTouchActionCommands.m:24,30-39; WebDriverAgentLib/Utilities/FBW3CActionsSynthesizer.m:35-65,295,359; WebDriverAgentLib/Utilities/FBW3CActionsHelpers.m:16,32-45_
- **typing**: POST /session/:id/wda/keys (session required) takes {"value":["h","ello"], optional "frequency": int}. The array is joined with "" and typed into the focused element through FBTypeText. Errors return HTTP 400 "invalid element state". Element-specific typing is POST /session/:id/element/:uuid/value.  
  _source: appium_WebDriverAgent/WebDriverAgentLib/Commands/FBElementCommands.m:67,123,554-564_
- **pressButton**: POST /session/:id/wda/pressButton (session required) takes {"name":<string, case-insensitive>, optional "duration" (used on tvOS only)}. iOS names: "home" always. "volumeup" and "volumedown" on real devices only (not simulator). "action" and "camera" only where the hardware has them. An unsupported name returns HTTP 500 "unknown error" listing the supported buttons.  
  _source: appium_WebDriverAgent/WebDriverAgentLib/Commands/FBCustomCommands.m:69,344-353; WebDriverAgentLib/Categories/XCUIDevice+FBHelpers.m:61-86,313-356_
- **homescreen**: POST /wda/homescreen has NO session variant registered (withoutSession only), so call it with no /session prefix. Body {}. It switches to the system app (SpringBoard). Success value is null; failure returns HTTP 500 "unknown error".  
  _source: appium_WebDriverAgent/WebDriverAgentLib/Commands/FBCustomCommands.m:47,119-127; WebDriverAgentLib/Categories/XCUIDevice+FBHelpers.m:137-140_
- **lock/unlock**: POST /wda/lock and POST /wda/unlock, and GET /wda/locked, exist both with and without a session.  
  _source: appium_WebDriverAgent/WebDriverAgentLib/Commands/FBCustomCommands.m:50-55_
- **apps launch**: POST /session/:id/wda/apps/launch takes {"bundleId":<str>, optional "shouldWaitForQuiescence":bool, optional "arguments":[str], optional "environment":{str:str}, optional "asAppUnderTest":bool}. Success value is null.  
  _source: appium_WebDriverAgent/WebDriverAgentLib/Commands/FBSessionCommands.m:45,129-137_
- **apps activate/terminate/state/list**: POST /session/:id/wda/apps/activate takes {"bundleId"} and returns value null. POST /session/:id/wda/apps/terminate takes {"bundleId"} and returns value true if the app was running and was terminated, else false. POST /session/:id/wda/apps/state takes {"bundleId"} and returns an integer XCUIApplicationState (the source compares states >= RunningBackground/RunningForeground). GET /session/:id/wda/apps/list returns the active apps info.  
  _source: appium_WebDriverAgent/WebDriverAgentLib/Commands/FBSessionCommands.m:46-49,139-160; WebDriverAgentLib/Routing/FBSession.m:475-498_
- **launchUnattached**: POST /wda/apps/launchUnattached (session not required) takes {"bundleId"} and launches through LSApplicationWorkspace. Failure returns HTTP 500 "LSApplicationWorkspace failed to launch app".  
  _source: appium_WebDriverAgent/WebDriverAgentLib/Commands/FBCustomCommands.m:78,412-419_
- **open URL**: POST /session/:id/url takes {"url":<str>, optional "bundleId", optional "idleTimeoutMs"}. A missing url gives HTTP 400 "URL is required".  
  _source: appium_WebDriverAgent/WebDriverAgentLib/Commands/FBSessionCommands.m:43,66-89_
- **activeAppInfo**: GET /wda/activeAppInfo (with or without a session) returns value {"pid":int, "bundleId":str, "name":str or "unknown", "processArguments":{...}}.  
  _source: appium_WebDriverAgent/WebDriverAgentLib/Commands/FBCustomCommands.m:60-61,255-267_
- **page source**: GET /source?format=json (with or without a session). format may be xml (the default), json or description, case-insensitive; any other value gives HTTP 400. Optional query parameter excluded_attributes is a comma-separated list. scope applies to xml only. Uses session.activeApplication, falling back to XCUIApplication.fb_activeApplication.  
  _source: appium_WebDriverAgent/WebDriverAgentLib/Commands/FBDebugCommands.m:26-27,36-72_
- **page source JSON node**: Each node has: "type" (element type with the XCUIElementType prefix removed, for example "Button", "Application"), "rawIdentifier" (str or null), "name" (str or null), "value" (str or null), "label" (str or null), "rect" {"x","y","width","height"} (numbers), "customActions" (str or null). It also has these STRING-valued attributes: "frame" (NSStringFromCGRect, for example "{{0, 0}, {390, 844}}"), "nativeFrame", "traits", "isEnabled", "isVisible", "isAccessible", "isNativeAccessibilityElement", "isFocused" (the booleans are serialised as the strings "0"/"1"), "placeholderValue" (text inputs only), and "minValue"/"maxValue" (slider-like elements only). "children" is an array present only when the node has children. The keys passed to excluded_attributes are the unprefixed names (enabled, visible, accessible, nativeAccessibilityElement, focused, frame, nativeFrame, traits, placeholderValue, minValue, maxValue).  
  _source: appium_WebDriverAgent/WebDriverAgentLib/Categories/XCUIApplication+FBHelpers.m:44-61,190-312; WebDriverAgentLib/Categories/XCUIElement+FBWebDriverAttributes.m:283-291; WebDriverAgentLib/Utilities/FBElementTypeTransformer.m:18,144-147_
- **accessible source**: GET /wda/accessibleSource (with or without a session) returns a reduced tree from accessibilityInfoForElement with keys value, label, type, rawIdentifier, name and children.  
  _source: appium_WebDriverAgent/WebDriverAgentLib/Commands/FBDebugCommands.m:28-29,74-79; WebDriverAgentLib/Categories/XCUIApplication+FBHelpers.m:314-345_
- **window size**: GET /window/size (no session) and GET /session/:id/window/size return value {"width","height"} in points, adjusted for orientation. GET /session/:id/window/rect (session only) returns {"x","y","width","height"}.  
  _source: appium_WebDriverAgent/WebDriverAgentLib/Commands/FBElementCommands.m:57-59,566-599_
- **screen info**: GET /wda/screen (with or without a session) returns value {"screenSize":{"width","height"}, "statusBarSize":{"width","height"}, "displayId":int, "scale":float}. Multiply by scale to convert points to the screenshot's pixels.  
  _source: appium_WebDriverAgent/WebDriverAgentLib/Commands/FBCustomCommands.m:56-57,164-219_
- **device info**: GET /wda/device/info (with or without a session) returns {currentLocale, timeZone, name, model, uuid, userInterfaceIdiom, userInterfaceStyle, isSimulator, thermalState}.  
  _source: appium_WebDriverAgent/WebDriverAgentLib/Commands/FBCustomCommands.m:83,85,526-559_
- **find elements**: POST /session/:id/element and POST /session/:id/elements, plus element sub-routes /element/:uuid/{click,value,clear,rect,text,attribute/:name,...}. Element references are {"element-6066-11e4-a52e-4f735466cecf":uuid, "ELEMENT":uuid}.  
  _source: appium_WebDriverAgent/WebDriverAgentLib/Commands/FBFindElementCommands.m:41-49; WebDriverAgentLib/Commands/FBElementCommands.m:60-73; WebDriverAgentLib/Utilities/FBProtocolHelpers.m:13-26_
- **settings**: GET /session/:id/appium/settings and POST /session/:id/appium/settings with {"settings":{...}}. The POST returns the current settings. Keys include mjpegServerScreenshotQuality, mjpegServerFramerate, mjpegScalingFactor, mjpegFixOrientation, screenshotQuality, snapshotMaxDepth, defaultActiveApplication, waitForIdleTimeout, animationCoolOffTimeout, maxTypingFrequency, respectSystemAlerts and others.  
  _source: appium_WebDriverAgent/WebDriverAgentLib/Commands/FBSessionCommands.m:58-59,239-255; WebDriverAgentLib/Utilities/FBSettings.m:11-45_
- **MJPEG stream**: A separate raw TCP server on port 9100 by default. Override with the argument `--mjpeg-server-port <n>`, else the environment variable MJPEG_SERVER_PORT. It binds to USE_IP when that is set, otherwise to all interfaces. Environment MJPEG_SCALING_FACTOR (percent) and MJPEG_SERVER_SCREENSHOT_QUALITY are read at init.  
  _source: appium_WebDriverAgent/WebDriverAgentLib/Utilities/FBConfiguration.m:27,148-161,454-463; WebDriverAgentLib/Routing/FBWebServer.m:130-148,167-178_
- **MJPEG protocol**: After the client sends any bytes (any HTTP GET), the server writes `HTTP/1.0 200 OK\r\nServer: WDA MJPEG Server\r\nConnection: close\r\nMax-Age: 0\r\nExpires: 0\r\nCache-Control: no-cache, private\r\nPragma: no-cache\r\nContent-Type: multipart/x-mixed-replace; boundary=--BoundaryString\r\n\r\n`. Then each frame is `--BoundaryString\r\nContent-type: image/jpeg\r\nContent-Length: <n>\r\n\r\n<jpeg bytes>\r\n\r\n`.  
  _source: appium_WebDriverAgent/WebDriverAgentLib/Utilities/FBMjpegServer.m:32,151-154,198-216_
- **MJPEG defaults**: mjpegScalingFactor=100 (percent), mjpegServerScreenshotQuality=25, mjpegServerFramerate=10. The frame rate is capped at MAX_FPS=60, and 0 means 60. At most 4 pending frames per client, after which frames are dropped. Failed captures back off for 1 to 10 seconds.  
  _source: appium_WebDriverAgent/WebDriverAgentLib/Utilities/FBConfiguration.m:64-66; WebDriverAgentLib/Utilities/FBMjpegServer.m:24-38,105-106,136_
- **app install**: There is no install route. A case-insensitive grep for install/installApp in WebDriverAgentLib/Commands, WebDriverAgentLib/Routing and WebDriverAgentRunner finds only a comment in FBExceptions.h about the application not being installed. WDA can only launch, activate and terminate already-installed bundle IDs.  
  _source: appium_WebDriverAgent/WebDriverAgentLib/Routing/FBExceptions.h:54; WebDriverAgentLib/Commands/FBSessionCommands.m:43-59_
- **video**: POST /wda/video/start, POST /wda/video/stop and GET /wda/video exist both with and without a session.  
  _source: appium_WebDriverAgent/WebDriverAgentLib/Commands/FBVideoCommands.m:27-33_
- **alerts**: GET /alert/text, POST /alert/accept and POST /alert/dismiss exist both with and without a session. POST /alert/text and GET /wda/alert/buttons need a session.  
  _source: appium_WebDriverAgent/WebDriverAgentLib/Commands/FBAlertViewCommands.m:24-31_

## Unknowns

- Whether WDA can run at all inside vphone-linux. It is an XCUITest bundle that needs the XCTest runtime and testmanagerd (it reports testmanagerdVersion), normally started with xcodebuild test or a tool like go-ios/tidevice. This repo does not show how to start it without Xcode or macOS.
- The exact numeric values of XCUIApplicationState returned by /wda/apps/state. They come from Apple's XCTest headers and are not defined in this repo.
- The exact shape of each element in GET /wda/apps/list (XCUIApplication fb_activeAppsInfo) was not read.
- How FBTypeText handles special keys (for example the Unicode WebDriver key codes such as  for Enter) inside the /wda/keys value array was not verified.
- No /wda/tap/0 route exists in this version. Older WDA forks had /wda/tap/:uuid; this repo uses /wda/tap and /wda/element/:uuid/tap.
- There is no documented or official way to install an IPA through WDA. Installing must use another channel (installd/AFC through usbmuxd, ideviceinstaller, or vphone-specific tooling).

## Recommendation

Build a small `wda` client module in Rust on reqwest (blocking or tokio) plus serde_json.

1. Envelope: `#[derive(Deserialize)] struct WdaResp<T> { #[serde(rename="sessionId")] session_id: Option<String>, value: T }`. On a non-2xx status, parse `value` as `struct WdaErr { error: String, message: String, traceback: String }` into `enum WdaError { InvalidSessionId, NoSuchElement, InvalidArgument(String), Unknown(String), Http(u16, String) }`. If the error is "invalid session id" (HTTP 404), recreate the session once and retry.

2. Client struct: `pub struct Wda { base: Url /* http://127.0.0.1:8100 */, mjpeg_port: u16 /* 9100 */, session: Mutex<Option<String>> }`.

3. Functions:
- `fn status(&self) -> Result<Value>` calls GET /status (no session). Also use it as the readiness poll.
- `fn ensure_session(&self, bundle_id: Option<&str>) -> Result<String>` POSTs /session with `{"capabilities":{"alwaysMatch":{"bundleId":..,"shouldWaitForQuiescence":false}}}` and reads `value.sessionId`.
- `fn screenshot_png(&self) -> Result<Vec<u8>>` calls GET /screenshot (no session needed) and base64-decodes `value`. The result is PNG, in pixels at device scale.
- `fn window_size(&self) -> Result<(f64,f64)>` calls GET /window/size.
- `fn screen(&self) -> Result<ScreenInfo{width,height,scale}>` calls GET /wda/screen. Use the scale to map screenshot pixels to tap points.
- `fn tap(&self, x: f64, y: f64)` POSTs /session/{sid}/wda/tap with `{"x","y"}` in POINTS.
- `fn swipe(&self, x1,y1,x2,y2, dur_s: f64)` POSTs /session/{sid}/wda/dragfromtoforduration with `{"fromX","fromY","toX","toY","duration"}`. dur_s is the press duration in seconds; 0.1 to 0.5 works well.
- `fn actions(&self, v: Value)` POSTs /session/{sid}/actions for precise W3C gestures (durations in ms).
- `fn type_text(&self, s: &str)` POSTs /session/{sid}/wda/keys with `{"value":[s]}`.
- `fn press_button(&self, name: &str)` POSTs /session/{sid}/wda/pressButton with `{"name":"home"}`. Note that volumeup/volumedown are not available on simulator.
- `fn home(&self)` POSTs /wda/homescreen with no session prefix and body `{}`.
- `fn launch(&self, bundle: &str, args: &[String], env: &HashMap<String,String>)` POSTs /session/{sid}/wda/apps/launch with `{"bundleId","arguments","environment"}`.
- `fn activate(&self, bundle)` POSTs /session/{sid}/wda/apps/activate.
- `fn terminate(&self, bundle) -> bool` POSTs /session/{sid}/wda/apps/terminate.
- `fn app_state(&self, bundle) -> u64` POSTs /session/{sid}/wda/apps/state.
- `fn active_app(&self)` calls GET /wda/activeAppInfo.
- `fn ui_tree(&self) -> Result<UiNode>` calls GET /source?format=json, with optional `&excluded_attributes=...`.

4. Tree type: `struct UiNode { #[serde(rename="type")] kind: String, name: Option<String>, label: Option<String>, value: Option<String>, #[serde(rename="rawIdentifier")] raw_identifier: Option<String>, rect: Rect{x,y,width,height: f64}, #[serde(rename="isEnabled")] is_enabled: Option<String>, #[serde(rename="isVisible")] is_visible: Option<String>, #[serde(default)] children: Vec<UiNode> }`. The is* flags are the STRINGS "0"/"1", not booleans; convert with `== "1"`.

5. MJPEG: `fn mjpeg_stream(&self) -> impl Stream<Item=Vec<u8>>`. Open TCP to port 9100, send `GET / HTTP/1.0\r\n\r\n`, skip the response headers, then repeatedly read `--BoundaryString\r\n` and the part headers, parse Content-Length, read that many JPEG bytes, and consume the trailing `\r\n\r\n`.

6. Install is NOT part of WDA. Implement `install_ipa` separately through the vphone/device channel (for example an AFC+installd implementation or vphone-linux tooling), and keep WDA for observe and control only.

7. Readiness: either poll GET /status until value.ready==true, or scrape the runner log for the `ServerURLHere->...<-ServerURLHere` marker to find the port when USE_PORT/--port is not set.
