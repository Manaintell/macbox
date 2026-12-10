# rmcp

The repo is the official MCP Rust SDK. The current workspace version is rmcp 3.13.0 on edition 2024 with MSRV 1.88, and the repo pins its own toolchain to 1.96. It ships a macro-based stdio server API: you mark tool methods with #[tool] inside a #[tool_router] impl. You then either add #[tool_handler] on `impl ServerHandler`, or write #[tool_router(server_handler)] for a tools-only server. You serve it with `Svc.serve(rmcp::transport::stdio()).await?.waiting().await?`. Tool inputs use `Parameters<T>` where T is serde::Deserialize + schemars::JsonSchema (schemars 1.x). Results are `CallToolResult::success/error(Vec<ContentBlock>)`. In 3.x the content type is `ContentBlock`, and its image constructor is `ContentBlock::image(base64, mime)`. There is no `Content` type. `get_info` returns `ServerConfig`, which is an alias of InitializeResult; the old `ServerInfo` alias is deprecated. Nothing was compiled during this research; everything was read from source.

## Facts

- **crate version**: Workspace deps: rmcp = { version = "3.13.0", path = "./crates/rmcp" }, rmcp-macros = { version = "3.13.0" }; [workspace.package] version = "3.13.0"  
  _source: modelcontextprotocol_rust-sdk/Cargo.toml:8-17_
- **edition/MSRV**: edition = "2024", rust-version = "1.88" (workspace.package; rmcp inherits via edition/rust-version = { workspace = true })  
  _source: modelcontextprotocol_rust-sdk/Cargo.toml:14-15; crates/rmcp/Cargo.toml:6-7_
- **toolchain pin**: rust-toolchain.toml: channel = "1.96" (repo's dev toolchain; MSRV declared is 1.88). Macros use let-chains (if let ... && let ...) in rmcp-macros, which requires edition 2024  
  _source: modelcontextprotocol_rust-sdk/rust-toolchain.toml:2; crates/rmcp-macros/src/tool.rs:10-14_
- **default features**: default = ["base64", "chrono", "macros", "server"]  
  _source: crates/rmcp/Cargo.toml:139_
- **server feature**: server = ["transport-async-rw", "schemars", "dep:pastey", "uuid"] (server implies schemars)  
  _source: crates/rmcp/Cargo.toml:142_
- **macros feature**: macros = ["dep:rmcp-macros", "dep:pastey"]; macros are re-exported only with cfg(all(feature="macros", feature="server")): pub use rmcp_macros::*  
  _source: crates/rmcp/Cargo.toml:143; crates/rmcp/src/lib.rs:36-39_
- **transport-io feature**: transport-io = ["transport-async-rw", "tokio/io-std", "tokio/net"]; transport-async-rw = ["tokio/io-util", "tokio-util/codec"]. `rmcp::transport::{stdio, stdio_pipes, StdioReader, StdioWriter}` are gated on feature transport-io  
  _source: crates/rmcp/Cargo.toml:190-191; crates/rmcp/src/transport.rs:127-130_
- **recommended minimal dep line**: README: rmcp = { version = "3", default-features = false, features = ["base64", "macros", "server", "transport-io"] } (drops chrono, RUSTSEC-2026-0543)  
  _source: crates/rmcp/README.md:65_
- **examples deps**: examples use rmcp features [server, macros, client, transport-io, ...schemars...], tokio features [macros, rt, rt-multi-thread, io-std, signal], serde 1.0 derive, serde_json 1.0, anyhow 1.0, tracing 0.1, tracing-subscriber 0.3 [env-filter,std,fmt], schemars = "1.0", base64 = "0.23"  
  _source: examples/servers/Cargo.toml:8-44_
- **schemars version**: rmcp depends on schemars = { version = "1.0", optional = true }; dev-dep schemars = "1.1.0"; feature schemars = ["dep:schemars"]; chrono feature adds schemars?/chrono04. rmcp re-exports `pub use schemars;` under feature schemars, so `use rmcp::schemars;` works and derive path `schemars::JsonSchema` resolves  
  _source: crates/rmcp/Cargo.toml:71,225,227,231; crates/rmcp/src/lib.rs:40-41_
- **base64 dep**: rmcp optional base64 = "0.23" (not re-exported from lib.rs); add base64 = "0.23" yourself to encode PNG bytes  
  _source: crates/rmcp/Cargo.toml:74; examples/servers/Cargo.toml:44_
- **top-level exports**: rmcp exports ErrorData, RmcpError, ServerHandler, Json (wrapper), Peer, Service, ServiceError, ServiceExt, RoleServer, serve_server, schemars, serde, serde_json, and all rmcp_macros (tool, tool_router, tool_handler, prompt*)  
  _source: crates/rmcp/src/lib.rs:6-45_
- **#[tool_router] attribute**: ToolRouterAttribute { router: Ident (default `tool_router`), vis: Option<Visibility>, server_handler: bool (default false), allow_empty: bool }. Generates `#vis fn #router() -> rmcp::handler::server::router::tool::ToolRouter<Self>` chaining `.with_route((Self::<fn>_tool_attr(), Self::<fn>))`. Errors if no #[tool] fn unless allow_empty  
  _source: crates/rmcp-macros/src/tool_router.rs:14-91_
- **#[tool_router(server_handler)]**: With server_handler, also emits `#[::rmcp::tool_handler(router = Self::#router())] impl ::rmcp::ServerHandler for Self {}`; only valid on inherent impl blocks  
  _source: crates/rmcp-macros/src/tool_router.rs:93-112_
- **#[tool_handler] attribute**: ToolHandlerAttribute { router: Expr (default `Self::tool_router()`), meta: Option<Expr>, name: Option<String>, version: Option<String>, instructions: Option<String> }. Injects call_tool (ToolCallContext::new(self, request, context); #router.call(tcc).await), list_tools, get_tool, and get_info if not already defined  
  _source: crates/rmcp-macros/src/tool_handler.rs:10-111_
- **auto get_info**: Generated get_info: fn get_info(&self) -> rmcp::model::ServerConfig { ServerConfig::new(ServerCapabilities::builder().enable_tools()[.enable_prompts()].build()).with_server_info(<expr>)[.with_instructions(i.to_string())] } where expr = Implementation::new(name, version) | Implementation::new(name, env!("CARGO_PKG_VERSION")) | Implementation::from_build_env()  
  _source: crates/rmcp-macros/src/tool_handler.rs:125-170_
- **macro path hygiene**: Generated code uses bare `rmcp::...` paths (e.g. rmcp::model::CallToolRequestParams, rmcp::handler::server::tool::ToolCallContext), so the dependency must be named `rmcp` (no Cargo rename)  
  _source: crates/rmcp-macros/src/tool_handler.rs:45-53; crates/rmcp-macros/src/tool_router.rs:86-87_
- **from_build_env caveat**: Implementation::from_build_env() uses env!("CARGO_CRATE_NAME")/env!("CARGO_PKG_VERSION") inside the rmcp crate, so it will report rmcp's own name and version. ServerConfig::new also defaults server_info to from_build_env(). To advertise macbox, pass name/version or call .with_server_info(Implementation::new("macbox", env!("CARGO_PKG_VERSION")))  
  _source: crates/rmcp/src/model.rs:1355-1363,1768-1788_
- **#[tool] attribute**: ToolAttribute fields: name, title, description (else taken from doc comments), input_schema, output_schema (auto-derived from a Json<T> or Result<Json<T>,E> return), annotations(title, read_only_hint, destructive_hint, idempotent_hint, open_world_hint...), icons, meta, local (non-Send future)  
  _source: crates/rmcp-macros/src/tool.rs:61-82,148-170,260_
- **ServerConfig / ServerInfo**: pub type ServerConfig = InitializeResult; (what ServerHandler::get_info returns). #[deprecated(note = "use `ServerConfig` instead")] pub type ServerInfo = InitializeResult. Builders: ServerConfig::new(capabilities), .with_instructions(impl Into<String>), .with_server_info(Implementation), .with_protocol_version(ProtocolVersion)  
  _source: crates/rmcp/src/model.rs:1353-1400,1427-1428_
- **Implementation**: Implementation::new(name: impl Into<String>, version: impl Into<String>); with_title, with_description builders  
  _source: crates/rmcp/src/model.rs:1768-1800_
- **ServerHandler bounds**: pub trait ServerHandler: Sized + Send + Sync + 'static (without the `local` feature); with `local`: Sized + 'static  
  _source: crates/rmcp/src/handler/server.rs:798-806_
- **manual ServerHandler + get_info**: #[tool_handler(meta = ...)] impl ServerHandler for Counter { fn get_info(&self) -> ServerConfig { ServerConfig::new(ServerCapabilities::builder().enable_prompts().enable_resources().enable_tools().build()).with_server_info(Implementation::from_build_env()).with_protocol_version(ProtocolVersion::V_2024_11_05).with_instructions("...".to_string()) } }  
  _source: examples/servers/src/common/counter.rs:206-220_
- **router stored in struct**: Pattern: field `tool_router: ToolRouter<Self>` set via Self::tool_router() in new(), with #[tool_handler(router = self.tool_router)] and #[tool_router(router = tool_router)]  
  _source: examples/servers/src/structured_output.rs:46-62; examples/servers/src/common/counter.rs:59-75_
- **Parameters<T>**: rmcp::handler::server::wrapper::Parameters<P>(pub P), #[serde(transparent)], JsonSchema delegates to P. Usage: fn sum(&self, Parameters(SumRequest { a, b }): Parameters<SumRequest>) -> String, with #[derive(Debug, serde::Deserialize, schemars::JsonSchema)] and field #[schemars(description = "...")]. Field doc comments also become descriptions; the type name and type docs are ignored  
  _source: crates/rmcp/src/handler/server/wrapper/parameters.rs:46-56; examples/servers/src/common/calculator.rs:3-33; README.md:247_
- **untyped params**: Parameters<JsonObject> accepts arbitrary object: fn echo(&self, Parameters(object): Parameters<JsonObject>)  
  _source: examples/servers/src/common/counter.rs:120-125_
- **tool fn forms**: Tools can be sync or async, take &self, optional Parameters<T>, optional ctx: RequestContext<RoleServer>; return String, ContentBlock, (), CallToolResult, Result<T,E>, or Json<T>  
  _source: examples/servers/src/common/counter.rs:81-152; crates/rmcp/src/handler/server/tool.rs:91-135_
- **return-type conversion**: IntoCallToolResult impls: any T: IntoContents (ContentBlock, String, ()) -> CallToolResult::success; CallToolResult; InputRequiredResult; CallToolResponse; ErrorData -> Err (protocol error); Result<T,E> where Err(E) maps to a result with is_error = Some(true). Vec<ContentBlock> does NOT implement IntoContents, so wrap it in CallToolResult::success  
  _source: crates/rmcp/src/handler/server/tool.rs:91-135; crates/rmcp/src/model/content.rs:359-379_
- **ContentBlock**: enum ContentBlock { Text(TextContent), Image(ImageContent), Audio(AudioContent), Resource(EmbeddedResource), ResourceLink(Resource) }, serde tag="type" snake_case. Constructors: ContentBlock::text(impl Into<String>), ContentBlock::image(data: impl Into<String>, mime_type: impl Into<String>), ::audio(data, mime), ::resource(ResourceContents), ::embedded_text(uri, content), ::resource_link(Resource), ::json(S) -> Result<Self, ErrorData>  
  _source: crates/rmcp/src/model/content.rs:252-309_
- **ImageContent wire shape**: ImageContent { data: String /* base64 */, mime_type: String /* serialized as mimeType */, _meta?: MetaObject, annotations?: Annotations }, rename_all camelCase  
  _source: crates/rmcp/src/model/content.rs:57-83_
- **image usage**: CallToolResult::success(vec![ContentBlock::text("Here is your chart:"), ContentBlock::image(png_base64, "image/png")]). Conformance server: ContentBlock::image(TEST_IMAGE_DATA, "image/png")  
  _source: README.md:290-312; conformance/src/bin/server.rs:1221-1224_
- **CallToolResult constructors**: CallToolResult::success(Vec<ContentBlock>) sets is_error=Some(false); ::error(Vec<ContentBlock>) sets is_error=Some(true) (tool-level error the caller sees); ::structured(Value) / ::structured_error(Value) set structured_content plus a text copy; .with_meta(Option<MetaObject>). A protocol error is Err(ErrorData) (e.g. ErrorData::invalid_params(msg, None), ErrorData::internal_error(msg, data)), and clients render it opaquely  
  _source: crates/rmcp/src/model.rs:4343-4467_
- **ErrorData alias**: Examples import `ErrorData as McpError`; tool signature `async fn x(&self) -> Result<CallToolResult, McpError>`  
  _source: examples/servers/src/common/counter.rs:4-14,81-88_
- **stdio transport**: pub fn stdio() -> (tokio::io::Stdin, tokio::io::Stdout) (blocking thread pool). pub fn stdio_pipes() -> (StdioReader, StdioWriter) is a non-blocking variant on Linux when both are FIFOs (reopens /proc/self/fd), falls back elsewhere, and panics outside a Tokio runtime with IO on Linux  
  _source: crates/rmcp/src/transport/io.rs:9-60_
- **serve + waiting**: ServiceExt::serve(self, transport) -> impl Future<Output = Result<RunningService<R, Self>, R::InitializeError>>; RunningService::waiting(self) -> Result<QuitReason, tokio::task::JoinError>; QuitReason { Cancelled, Closed, JoinError(JoinError) }. Usage: let service = Counter::new().serve(stdio()).await.inspect_err(|e| tracing::error!(...))?; service.waiting().await?;  
  _source: crates/rmcp/src/service.rs:418-424,1521,1621-1625; examples/servers/src/counter_stdio.rs:24-29_
- **logging on stdio**: Logs must go to stderr because stdout carries MCP protocol messages: tracing_subscriber::fmt().with_env_filter(EnvFilter::from_default_env().add_directive(tracing::Level::DEBUG.into())).with_writer(std::io::stderr).with_ansi(false).init()  
  _source: examples/servers/src/counter_stdio.rs:13-18_
- **minimal example main**: use rmcp::{ServiceExt, transport::stdio}; #[tokio::main] async fn main() -> Result<()> { ...tracing to stderr...; let service = Calculator.serve(stdio()).await.inspect_err(|e| { tracing::error!("serving error: {:?}", e); })?; service.waiting().await?; Ok(()) }  
  _source: examples/servers/src/calculator_stdio.rs:1-26_
- **minimal example tools**: use rmcp::{handler::server::wrapper::Parameters, schemars, tool, tool_router}; #[derive(Debug, serde::Deserialize, schemars::JsonSchema)] pub struct SumRequest { #[schemars(description = "the left hand side number")] pub a: i32, pub b: i32 } #[derive(Debug, Clone)] pub struct Calculator; #[tool_router(server_handler)] impl Calculator { #[tool(description = "Calculate the sum of two numbers")] fn sum(&self, Parameters(SumRequest { a, b }): Parameters<SumRequest>) -> String { (a + b).to_string() } }  
  _source: examples/servers/src/common/calculator.rs:1-34_
- **explicit handler variant**: #[tool_router] impl Calculator { ... } then #[tool_handler(name = "calculator", version = "1.0.0", instructions = "A simple calculator")] impl ServerHandler for Calculator {}  
  _source: README.md:254-285_
- **structured output**: Returning Result<Json<T>, String> where T: Serialize + JsonSchema auto-generates outputSchema via rmcp::handler::server::tool::schema_for_output::<T>()  
  _source: examples/servers/src/structured_output.rs:71,91; crates/rmcp-macros/src/tool.rs:21-60; crates/rmcp/src/handler/server/wrapper/json.rs:23-37_
- **run/inspect example**: cargo build -p mcp-server-examples --example servers_counter_stdio; npx @modelcontextprotocol/inspector --cli ./target/debug/examples/servers_counter_stdio --method tools/list  
  _source: examples/servers/src/counter_stdio.rs:6-10_

## Unknowns

- Not compiled: this was a read-only task. The minimal example is assembled from the repo's own examples, but nobody ran cargo build to check that it compiles.
- Repo HEAD is 71c3b98 (2026-12-09). Whether rmcp 3.13.0 is actually published on crates.io with exactly this API was not checked.
- The default protocol version (ProtocolVersion::default()) was not read. The examples pin V_2024_11_05, and list_tools adds cache hints for V_2026_07_28 or later.
- The doc comment at crates/rmcp/src/model.rs:4380 imports `rmcp::model::Content`, but no `Content` type exists in the source (only ContentBlock). It is an ignored doctest, so treat it as stale.
- Not inspected: whether the #[tool] macro needs the struct to be Clone (all examples derive Clone), and the exact Send bounds on tool futures without the `local` feature.

## Recommendation

Cargo.toml for macbox:
  rmcp = { version = "3.13", default-features = false, features = ["base64", "macros", "server", "transport-io"] }
  tokio = { version = "1", features = ["macros", "rt-multi-thread", "io-std", "signal", "process"] }
  serde = { version = "1", features = ["derive"] }
  serde_json = "1"
  schemars = "1.0"
  base64 = "0.23"
  anyhow = "1"
  tracing = "0.1"
  tracing-subscriber = { version = "0.3", features = ["env-filter", "fmt"] }
Use edition = "2024" and rust-version >= 1.88. Keep the dependency named `rmcp` (no rename), because the macros emit bare `rmcp::` paths.

Server skeleton (derived from examples/servers/src/common/counter.rs and calculator.rs):

use rmcp::{ErrorData as McpError, ServerHandler, ServiceExt, handler::server::{router::tool::ToolRouter, wrapper::Parameters}, model::*, schemars, tool, tool_handler, tool_router, transport::stdio};

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
pub struct TapArgs { #[schemars(description = "x in device points")] pub x: f64, pub y: f64 }

#[derive(Clone)]
pub struct Macbox { tool_router: ToolRouter<Macbox>, /* Arc<state> */ }

#[tool_router]
impl Macbox {
  pub fn new() -> Self { Self { tool_router: Self::tool_router() } }

  #[tool(description = "Capture a PNG screenshot of the emulated iPhone")]
  async fn screenshot(&self) -> Result<CallToolResult, McpError> {
    let png: Vec<u8> = /* vphone capture */;
    let b64 = base64::engine::general_purpose::STANDARD.encode(png);
    Ok(CallToolResult::success(vec![ContentBlock::image(b64, "image/png")]))
  }

  #[tool(description = "Tap at a point")]
  async fn tap(&self, Parameters(TapArgs { x, y }): Parameters<TapArgs>) -> Result<CallToolResult, McpError> {
    match do_tap(x, y).await {
      Ok(()) => Ok(CallToolResult::success(vec![ContentBlock::text("ok")])),
      Err(e) => Ok(CallToolResult::error(vec![ContentBlock::text(e.to_string())])),
    }
  }
}

#[tool_handler]
impl ServerHandler for Macbox {
  fn get_info(&self) -> ServerConfig {
    ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
      .with_server_info(Implementation::new("macbox", env!("CARGO_PKG_VERSION")))
      .with_instructions("Build, install, run and drive iOS apps in vphone.")
  }
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
  tracing_subscriber::fmt().with_writer(std::io::stderr).with_ansi(false).init(); // never log to stdout
  let service = Macbox::new().serve(stdio()).await?;
  service.waiting().await?;
  Ok(())
}

Rules to follow:
1. Use ContentBlock (not Content) and ServerConfig (ServerInfo is deprecated).
2. Return Ok(CallToolResult::error(..)) for failures the agent should see, such as a failed build or no device. Use Err(McpError) only for protocol or infrastructure faults.
3. Always set server_info explicitly. from_build_env() would advertise "rmcp".
4. Never write to stdout from tool code or from child processes you spawn. Capture subprocess stdout yourself or send it to stderr.
5. On Linux you can swap stdio() for stdio_pipes() for non-blocking IO.
6. For tools that return typed JSON (the UI tree, for example), return Result<Json<T>, String> with T: Serialize + JsonSchema to get an outputSchema automatically.
7. If you don't need a custom get_info, use #[tool_router(server_handler)] (tools-only) or #[tool_handler(name = "macbox", version = "x", instructions = "...")].
