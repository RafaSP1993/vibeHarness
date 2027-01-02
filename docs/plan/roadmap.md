# Implementation Roadmap

**Status:** approved 2026-12-27, Tauri 2 included. Detailed plans: [milestone 0](milestone-0.md), finished, [milestone 1](milestone-1.md), finished, [milestone 2](milestone-2.md), finished, [milestone 3](milestone-3.md), finished, and [milestone 4](milestone-4.md), built and waiting for its demo.
**Specs:** [context](../architecture/context-architecture.md), [threats](../architecture/threat-model.md), [messages](../architecture/message-format.md), [database](../architecture/database-schema.md), [UI contract](../architecture/api-contract.md).

This roadmap only fixes the order and the result of each milestone. **Each milestone gets its own detailed plan just before it starts**, using what the previous one taught us.

## 1. Order

| # | Milestone | What you have at the end |
|---|---|---|
| 0 | Foundations and risk checks | An app you can install and open on Windows |
| 1 | **Security** | The protections everything else is built on, tested by attacking them |
| 2 | First conversation | Chat with one model; nothing is lost if the app closes |
| 3 | Projects and daily use | Projects, instructions, quotes and waiting messages |
| 4 | Several models | Switch model in a conversation and compare cost and speed |
| 5 | Long conversations | Talk for days without filling the context, and see what the model sees |
| 6 | Files and knowledge | Images, PDF and project files |
| 7 | Tools with permissions | Models read the web, edit files and run commands safely |
| 8 | Memory | Projects remember decisions |
| 9 | Factory: engine | Run a chain of models with a review loop |
| 10 | Factory: visual designer | Draw the chain by dragging boxes |

**Useful for daily work from milestone 3. Version 1 is milestones 0–10 plus the final security review (section 3).** Shared memory between projects and automatic updates are v1.1.

**Why this order:** each milestone works on its own, and each risk is controlled before the feature that needs it. Security comes before the first API key or model call, because adding it later costs more and leaves gaps.

## 2. Milestones

### 0. Foundations and risk checks
- Repository, Rust workspace, Tauri 2 with Angular, Windows installer, CI with tests and 80% coverage.
- Database with migrations and a single writer. One copy of the app at a time.
- **Three short prototypes, thrown away afterwards:**
  1. *Sandbox on Windows*, the largest risk (section 4).
  2. *Node editor:* Foblex Flow against `@swimlane/ngx-graph`, with 50 connected boxes, inside the app window.
  3. *Gemini:* tools and caching without storing conversations at Google. Done with Mistral first ([ADR-0003](../decisions/0003-mistral-api.md)); Gemini follows before milestone 4.

**Done when:** the app installs and opens on your computer, and each prototype has a written conclusion.

### 1. Security
- **App window:** commands allowed per window, protected window for sensitive actions, strict Content Security Policy, safe display of model text.
- **Keys:** Windows Credential Store; never shown, logged or sent to the UI.
- **Permissions:** one engine that decides every action, denied by default; approvals tied to one exact action; allowed domains.
- **Trust labels:** `private` and `untrusted`, inherited by everything derived from them.
- **Network:** one single exit for all requests, with TLS, blocked internal addresses and no automatic redirects.
- **Limits:** spending and number of calls, enforced in code.
- **Record:** audit log that shows if it was altered; private data removed from technical logs.
- **Supply chain:** `cargo audit`, `npm audit` and secret scanning in CI, few dependencies, fixed versions.
- **Attack kit:** a set of attacks that runs in CI and grows with every milestone.

There are no models or real tools yet, so everything is tested with simulated ones.

**Done when:** every threat in the threat model has a test or a milestone assigned, all attacks in the kit fail, and the main window cannot approve its own actions.

### 2. First conversation
- One provider adapter, streaming, stop and retry.
- Tokens, cost and time per call, using the limits of milestone 1.

**Done when:** closing the app during a reply loses no saved text and repeats nothing, and a spending limit really stops a call.

### 3. Projects and daily use
- Projects, instructions that apply from the next message, conversation list, quotes.
- Waiting messages, *send now* and *stop*, as in the Claude app. Notifications and work in the background.
- Daily encrypted backup and restore. Deletion of conversations and projects, and configurable retention.

**Done when:** you can use it for real work, and a restored backup matches the original.

### 4. Several models
- Claude (Anthropic), OpenAI and Gemini adapters next to the Mistral one, and local models with Ollama. Other compatible servers wait until one is needed.
- Model switch between providers in the same conversation (among the Mistral models, from milestone 3), allowed providers per project, retries and fallback, statistics screen.

**Done when:** one conversation passes through every provider and keeps its history.

### 5. Long conversations
- Full context compiler: layers, epochs, budgets, compaction and cache use.
- Screen showing what the model saw. First evaluation set to compare models.

**Done when:** a conversation larger than the model's window continues, and the evaluation set shows that key decisions survive compaction.

### 6. Files and knowledge
- Images and PDF, with a warning when the model does not accept them.
- Isolated file parsers with limits. Knowledge inline or by search.

**Done when:** a malicious file cannot exhaust the computer, and the injection samples pass on each supported model.

### 7. Tools with permissions
- Web reading, file editing and command execution in the sandbox, all through the permission engine.

**Done when:** the attack kit fails against the real tools, including escape, internal network and reused approval attempts.

### 8. Memory
- Project memory, review screen, approval after untrusted content, deletion with its conversation.

**Done when:** an injected page cannot save a memory without approval.

### 9. Factory: engine
- Designs as JSON, roles, typed artifacts, review loop with a limit, budgets, checkpoints, test mode with cheap models.

**Done when:** a "programmer → reviewer" chain finishes, resumes after a restart and never exceeds its budget.

### 10. Factory: visual designer
- Drag, connect and validate boxes; follow a run live; statistics per box.

**Done when:** a chain drawn on screen gives the same result as its JSON design.

## 3. Security during the whole project

Milestone 1 builds the base, but tools, files and memory do not exist yet at that point. So:

- **In every milestone:** review the threat model, add attacks to the kit, and do not close it with a high risk open.
- **Before version 1:** full review of the finished app against the threat model, attack tests on real models, and a restore test. Problems of high risk block the release.

## 4. Main risks

| Risk | Plan |
|---|---|
| **Sandbox on Windows.** Anthropic's open-source sandbox uses mature system tools on Linux and macOS, but calls its Windows support alpha [1] | The prototype chose the Windows process container instead ([ADR-0001](../decisions/0001-windows-sandbox.md)). To confirm on the user's computer. If it fails there, milestone 7 ships without command execution |
| Node editor does not fit | The prototype in milestone 0 decides early |
| Windows blocks an unsigned app | Check on your computer in milestone 0; a signing certificate only if needed |
| Providers change their APIs | Recorded responses plus on-demand tests against the real APIs |
| Compaction loses important details | Originals are always kept; evaluation set in milestone 5 |
| The project grows too large | Every milestone is usable, so work can stop at any of them |

## 5. Structure

```
crates/
  domain/      neutral messages, labels, rules; no external dependencies
  security/    permissions, approvals, limits, network exit, audit log
  providers/   one adapter per provider
  store/       SQLite, files, key store, backups
  engine/      turns, context compiler, tools, factory
app/           Tauri: windows, commands, live updates, installer
ui/            Angular; generated types in their own folder
```

`domain` depends on nothing. `engine` cannot act without `security`, and does not know Tauri. This lets tests run without network, cost or a window.

## 6. Rules for every milestone

- Test first. At least 80% coverage, with security rules always tested.
- Tests are free by default: fake providers and recorded responses.
- One pull request per task, small enough to review.
- Code, comments and docs in English. Docs change in the same pull request.
- A milestone ends with a short demo and your approval.

**Versions seen on 2026-12-27:** Rust 1.101, Tauri 2.13, Angular 22.3, rusqlite 0.44, ts-rs 12, ng-bootstrap 21, Foblex Flow 19.5, `@swimlane/ngx-graph` 13. Exact versions are fixed in milestone 0.

## 7. Open question

Which provider should be the first one? Mistral is proposed in [milestone 2](milestone-2.md), and the user decides with that plan.

## Source

1. [Anthropic sandbox-runtime](https://github.com/anthropic-experimental/sandbox-runtime)
