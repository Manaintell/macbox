// Minimal Worker in front of the macbox Sandbox container.
//
// It exposes ONE fixed operation, so the template is safe to deploy as-is:
//   GET /doctor?id=<sandbox-id>   Authorization: Bearer <MACBOX_WORKER_TOKEN>
// which runs `macbox --json doctor` in that sandbox and returns its JSON report.
//
// Extend it with your own routes (build, sign, Electron tests). Do not add a generic "run any
// command" route without your own authorization model: the container has passwordless sudo.
//
// Set the token with `wrangler secret put MACBOX_WORKER_TOKEN` (>= 32 random characters).
// API used: getSandbox(namespace, id) and sandbox.exec(command) from @cloudflare/sandbox 0.12.x
// (stable line). Typecheck against the installed package version before deploying.

import { getSandbox, type Sandbox } from "@cloudflare/sandbox";

export { Sandbox } from "@cloudflare/sandbox";

interface Env {
  Sandbox: DurableObjectNamespace<Sandbox>;
  MACBOX_WORKER_TOKEN?: string;
}

const SANDBOX_ID = /^[A-Za-z0-9_-]{1,64}$/;

function json(status: number, body: unknown): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: { "content-type": "application/json" },
  });
}

/** Constant-time comparison of two strings (length leak only). */
function safeEqual(a: string, b: string): boolean {
  const ea = new TextEncoder().encode(a);
  const eb = new TextEncoder().encode(b);
  if (ea.length !== eb.length) return false;
  let diff = 0;
  for (let i = 0; i < ea.length; i++) diff |= ea[i] ^ eb[i];
  return diff === 0;
}

function authorized(request: Request, env: Env): boolean {
  const token = env.MACBOX_WORKER_TOKEN ?? "";
  if (token.length < 32) return false; // refuse to run without a strong token
  const header = request.headers.get("authorization") ?? "";
  const presented = header.startsWith("Bearer ") ? header.slice(7) : "";
  return safeEqual(presented, token);
}

export default {
  async fetch(request: Request, env: Env): Promise<Response> {
    const url = new URL(request.url);
    if (request.method !== "GET" || url.pathname !== "/doctor") {
      return json(404, { error: "not_found" });
    }
    if (!authorized(request, env)) {
      return json(401, { error: "unauthorized" });
    }
    const id = url.searchParams.get("id") ?? "default";
    if (!SANDBOX_ID.test(id)) {
      return json(400, { error: "invalid_sandbox_id" });
    }
    try {
      const sandbox = getSandbox(env.Sandbox, id);
      const result = await sandbox.exec("macbox --json doctor");
      // doctor exits non-zero when tools/SDKs are missing; that is a report, not a Worker error.
      return json(200, {
        sandbox: id,
        exitCode: result.exitCode,
        stdout: result.stdout,
        stderr: result.stderr,
      });
    } catch (err) {
      console.error("macbox doctor failed", err);
      return json(502, { error: "sandbox_unavailable" });
    }
  },
};
