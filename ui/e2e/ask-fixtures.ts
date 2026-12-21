// Asks, trust items and capability data for the UI7d tests (vitest and Playwright share them). Hostile strings on
// purpose: every one must reach the page as text.
import type { AgentEvent, PermissionRequest, TrustEntry } from "../src/gen";
import type { MockWireOptions } from "./mock-wire";

export const bashAsk: PermissionRequest = {
  id: "perm-1",
  session_id: "ses_1",
  tool_call_id: "call-1",
  permission: "bash",
  patterns: ["cargo test --workspace <b>x</b>"],
  always: ["cargo test *"],
  metadata: { cwd: "/work/my-project" },
};

/** WE12: a `web_search` ask as the engine sends it: the query, and the hosts the plan contacts. */
export const webSearchAsk: PermissionRequest = {
  id: "perm-web",
  session_id: "ses_1",
  tool_call_id: "call-1",
  permission: "web_search",
  patterns: ["tokio semaphore acquire_many"],
  always: ["*"],
  metadata: { query: "tokio semaphore acquire_many", hosts: ["docs.rs", "crates.io", "evil\u001b[2J.test"] },
};

export const planAsk: PermissionRequest = {
  id: "plan-1",
  session_id: "ses_1",
  tool_call_id: "call-p",
  permission: "exit_plan",
  patterns: [],
  always: [],
  metadata: { plan: "1. Run the whole workspace tests\n2. Run clippy with warnings denied\n3. Fix only what fails <img src=x onerror=alert(1)>\n4. Run both again" },
};

export const questionAsk: PermissionRequest = {
  id: "q-1",
  session_id: "ses_1",
  tool_call_id: "call-q",
  permission: "ask_user",
  patterns: [],
  always: [],
  metadata: { question: "Which channel should the notes target?", options: ["Stable 0.3.0", "Alpha <i>2</i>", "Both"] },
};

/** A turn that waits on `ask` (its tool row shows "waiting for you"). */
export function waitingOn(ask: PermissionRequest, name = "bash"): AgentEvent[] {
  return [
    { type: "turn_started" },
    { type: "text_delta", text: "One moment." },
    { type: "tool_call_started", call: { id: ask.tool_call_id!, name, arguments: JSON.stringify({ command: ask.patterns[0] ?? "" }) } },
    { type: "permission_requested", request: ask },
  ];
}

const request = (id: string): PermissionRequest => ({ id: `trust:${id}`, session_id: "ses_1", tool_call_id: null, permission: "project_code", patterns: [], always: [], metadata: {} });

export const trustItems: TrustEntry[] = [
  {
    item: {
      kind: "mcp",
      id: "docs",
      sources: [".hae/config.jsonc"],
      env_reads: ["DOCS_TOKEN"],
      files: {},
      cwd_resolved: "/work/my-project",
      server: {
        type: "local",
        command: ["npx", "-y", "@acme/docs-mcp@latest"],
        cwd: null,
        environment: { DOCS_TOKEN: "{env:DOCS_TOKEN}", SECRET_LITERAL: "s3cr3t-value-never-shown" },
        timeout_ms: null,
        enabled: true,
        include: [],
        exclude: [],
        max_output_chars: null,
        required: false,
      },
    },
    hash: "3f9a0c21aa55bb66cc77dd88ee99ff0011223344556677889900aabbccddeeff",
    status: "pending",
    changed: [],
    content_not_bound: true,
    request: request("mcp:docs"),
  },
  {
    item: { kind: "hook", id: "fmt‮", sources: [".hae/hooks.jsonc"], env_reads: [], files: { "fmt.sh": "a".repeat(64) }, cwd_resolved: null, event: "post_tool", tools: null, command: "sh fmt.sh <script>", timeout_ms: 5000, enabled: true },
    hash: "b".repeat(64),
    status: "pending",
    changed: [],
    content_not_bound: false,
    request: request("hook:fmt"),
  },
  {
    item: { kind: "mcp", id: "github", sources: ["hae.jsonc"], env_reads: [], files: {}, cwd_resolved: null, server: { type: "remote", url: "https://api.example.com/mcp", header_names: ["Authorization"], headers_hash: "c".repeat(16), timeout_ms: null, enabled: true, include: [], exclude: [], max_output_chars: null, required: false } },
    hash: "d".repeat(64),
    status: "remembered",
    changed: [],
    content_not_bound: false,
    request: request("mcp:github"),
  },
  {
    item: { kind: "skill", id: "pdf-tools", sources: ["github:acme/skills"], env_reads: [], files: {}, cwd_resolved: null, source: "github:acme/skills#pdf-tools", content_hash: "e".repeat(64), trust_level: "community" },
    hash: "f".repeat(64),
    status: "pending",
    changed: [],
    content_not_bound: false,
    request: { ...request("skill:pdf-tools"), metadata: { skill_files: ["SKILL.md", "run.sh (executable)"], skill_findings: ["scan: review (a help, not a proof)", "run.sh:3 curl | sh <u>pipe</u>"], license: "MIT" } },
  },
];

export const capabilities: MockWireOptions = {
  snapshot: { trust: trustItems },
  mcpServers: [
    { server: "docs", type: "local", project: true, status: { type: "pending" }, tools: [] },
    { server: "github", type: "remote", project: false, status: { type: "connected", tool_count: 12 }, tools: ["search_issues", "create_pr"] },
    { server: "broken", type: "local", project: false, status: { type: "failed", error: "exited with 1", cause: "exited", stderr: ["Error: <b>boom</b>", "at main"] }, tools: [] },
    { server: "linear", type: "remote", project: false, status: { type: "needs_auth", error: "401 unauthorized" }, tools: [] },
  ],
  skills: [
    { name: "review-pr", path: ".hae/skills/review-pr/SKILL.md", status: "ready" },
    { name: "deploy <b>it</b>", path: ".hae/skills/deploy/SKILL.md", status: "needs: bash" },
  ],
  memory: [
    { n: 1, action: "add", file: "MEMORY.md", content: "The user prefers cargo nextest <script>x</script>", old_text: null },
    { n: 2, action: "replace", file: "USER.md", content: "Name: R.", old_text: "Name: unknown" },
  ],
};
