# Project Brief: Multi-Model Agent Harness

**Status:** design phase, no code yet.
**Legend:** items are agreed unless marked _(proposed)_, which means not yet confirmed.

## 1. Working rules

- **Language:** code, comments, tests and docs are in **English**. Use **Spanish** only when addressing the user.
- **Code comments:** brief and concise. Other documents can be as long as they need.
- **Testing:** write the test first, then the code. At least **80% coverage**.
- **Architecture goals:** robust, secure, and able to get the most out of each model.

## 2. Product

A **desktop app** (Windows first): a harness similar to Claude, including its way of running a project, that works with different models through API keys.

- **Projects:** same logic as Claude Projects (instructions, knowledge files, conversations, memory, default models).
- **Instance:** one conversation. Opening a new conversation creates a new instance. Each instance has its own context.
- **Reply:** quote fragments of earlier messages, as Claude does. No conversation branching.
- **Attachments:** text, images and PDF in v1. Audio and video later.
- **Statistics:** view of stats and performance for each instance.
- **Software factory designer:** visual UI to drag boxes and connect them, assigning a model and a role to each box.

## 3. Stack

| Layer | Choice |
|---|---|
| Core (agent engine, adapters, security, persistence) | Rust |
| Rust libraries | tokio, reqwest, serde, rusqlite _(proposed)_ |
| Desktop shell | Tauri 2, with the system web view |
| Frontend | Angular (TypeScript) + Bootstrap |
| Database | SQLite; Postgres only if it becomes multi-user; DuckDB for heavy analytics _(proposed)_ |
| UI libraries _(proposed)_ | ng-bootstrap, ngx-echarts, Foblex Flow or ngx-graph |
| UI contract | Tauri commands and channels, with TypeScript types generated from Rust |

## 4. Architecture _(proposed)_

- Layers: provider adapters, agent core, tools, desktop shell, persistence.
- Provider-neutral internal format for messages, tools and responses.
- `ModelClient` interface (`complete`, `stream`, errors, token usage).
- Adapters: Anthropic, OpenAI-compatible (includes local models via Ollama), Gemini.
- Model registry in configuration, with a capability matrix (tools, vision, PDF, streaming, context size).
- One engine runs both chats and factories; stats and UI are its clients.

### Data

- Hierarchy: project → instance → turn → tool call.
- Record model, tokens, cost and latency **per turn**, since the model can change mid-conversation.
- Messages are immutable. A quote stores source message, position and quoted text.
- Files live on disk, addressed by content hash; the database keeps metadata.

### Model efficiency

- Stable content first in prompts, to use provider prompt caching.
- Visible context composition, token budgets, and summaries of old turns (originals kept).
- Load only the tools needed; keep schemas compact.
- Per-family prompts, parallel tool calls, model cascades, batch APIs.
- Retries with exponential backoff, provider fallback, timeouts, circuit breakers.
- Evaluation set to compare models and catch regressions.

## 5. Statistics

Input and output tokens, cost, latency (time to first token and total), tool-call success, errors and rate limits. Breakdown by model, project, instance and factory node.

## 6. Software factory

- A design is a graph: each node has a role, model, prompt and tools; edges carry artifacts.
- Loops have an iteration limit and an exit condition.
- Edges have a typed, validated contract.
- Human approval checkpoints.
- Budget per node and per run; test mode with cheap models.
- Design serialized (JSON/YAML), separate from the editor.
- Start with a linear pipeline plus a review loop, then the full graph.

## 7. Security and privacy

Security is a top priority.

**Security _(proposed)_**

- Threat model (STRIDE) before coding.
- No network port. Sensitive actions only in a separate protected window. Authentication and TLS if remote access is ever added.
- API keys encrypted, write-only in the UI, never logged.
- Least-privilege tool permissions; sandboxed execution; approval for destructive actions.
- Files, web pages and tool results are untrusted data (prompt injection).
- Sanitize model output; isolate attachment parsers with size, time and memory limits.
- Block internal networks on outbound requests (SSRF); CSRF protection and rate limits.
- Audit log, dependency audits (`cargo audit`, `npm audit`), encrypted backups.

**Privacy**

- Configurable retention; deletion per instance and per project.
- Option to keep metrics without content; redact personal data in logs.
- Record each provider's data policy in the model registry.

## 8. Testing approach _(proposed)_

- Unit tests with fake providers; contract tests for each adapter.
- Recorded responses for reproducible, free tests; real API tests run on demand.
- CI fails below 80% coverage.

## 9. Open questions

1. ~~Deployment target~~ **Agreed:** desktop app on the user's own computer (Windows).
2. ~~Single user or multi-user?~~ **Agreed:** single user, for personal use.
3. ~~Confirm SQLite~~ **Agreed:** SQLite. Library: rusqlite _(proposed)_.
4. Which Angular node-editor library? Prototype early: it is the main technical risk.
5. ~~Factory nodes: shared state or message passing?~~ **Agreed for now:** message passing with typed artifacts; explore alternatives later.
6. Is OCR for scanned PDFs needed in v1?

## 10. First task

**Study the architecture of Claude's context**, to define how all information and instructions are organized in this project.
