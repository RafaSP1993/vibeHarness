# Threat Model (STRIDE)

**Status:** reviewed 2026-12-28, at the end of milestone 1. Tests of each threat: [coverage.md](../security/coverage.md).
**Method:** STRIDE [1] over the layers in [context-architecture.md](context-architecture.md), checked against the OWASP Top 10 for LLM Applications 2026 [2].
**Risk ratings** are our own judgment.

## 1. Main conclusions

1. **Assume the model will sometimes be fooled.** The design limits the damage instead of trusting the prompt.
2. The most dangerous combination is **untrusted content + private data + a way to act or send data out**. The harness asks for approval as soon as the last two coincide, whether or not untrusted content was read. This is stricter than the "Agents Rule of Two" [3], which inspired it.
3. **The app window is not trusted.** It shows text written by models, so sensitive actions (approvals, keys, limits) live in a separate protected window. As a desktop app there is no local port, so websites cannot reach the core.
4. Only the user can change instructions, permissions, budgets and approvals. The model has no tool for it.

## 2. Assumptions

| Assumption | If it changes |
|---|---|
| Desktop app on Windows, single user, no network port (confirmed 2026-12-27) | Any remote access needs TLS, login and a review of this document |
| The operating system account and the user are trusted | Multi-user needs per-user keys, roles and data isolation |
| Providers process prompts under their own data policies | Policy is recorded in the model registry and shown to the user |

**Out of scope:** a compromised operating system, physical attacks, model training.

## 3. What we protect

1. Provider API keys.
2. The user's machine and files.
3. Private content: conversations, knowledge, memory, attachments.
4. Integrity of instructions, permissions and approvals.
5. The user's money (token spend).
6. The audit log.

## 4. Trust boundaries

```
App window ──B1──> Commands ──> Core ──B2──> Model providers
                                │  │
                                │  └──B3──> Tools / sandbox ──B4──> Web, external services
                                └─────B5──> Database, files, key store

Untrusted files ──B6──> Attachment parsers ──> Core
Installer and updates ──B7──> App
```

**Untrusted:** web pages, external tool results, files marked untrusted, model output, provider responses, and artifacts between factory nodes.

## 5. Threats

Risk: **H** high, **M** medium, **L** low, before controls.

### Spoofing

| ID | Threat | Where | Risk | Control |
|---|---|---|---|---|
| S1 | Code injected in the main window calls core commands as if it were the user | B1 | H | Commands listed per window; sensitive ones only in the protected window, which has its own private browser profile, deleted on closing or at the next start; strict Content Security Policy with Trusted Types; no remote pages; the browser of the windows has no network and no WebRTC, because that policy leaves ways open [4] |
| S2 | Content pretends to be the user or the harness ("System: approved") | B3, B6 | H | Authority comes from the record's origin, never from its text. The core sets the origin; the window cannot send one, and the screen writes the author from it |
| S3 | A fake provider endpoint receives keys and prompts | B2 | M | TLS verification always on, except for local models on the same computer, whose address is fixed in the code; each key is bound to its configured host; changing a host requires entering the key again |
| S4 | Another program of the same user connects to the pipe that keeps one copy of the app, or creates it first | Core | L | The pipe carries no data and only shows the window; remote clients are refused; commands in the sandbox cannot reach it. A program that creates it first can stop the app from opening, which we accept |
| S5 | A program of this computer takes the port of Ollama first and reads what is sent to a local model | B2 | L | It never gets a key, and only the conversations that the user sends to a local model. Accepted: a program like that can already read the files of the user |

### Tampering

| ID | Threat | Where | Risk | Control |
|---|---|---|---|---|
| T1 | Prompt injection in web pages, files or tool results changes the model's behavior | B3, B6 | H | Untrusted content only in tool results, JSON-encoded, with its source; section 6 limits the damage |
| T2 | Injection persists through memory, summaries or artifacts | B5 | H | Approval for memory writes after untrusted content; the "tainted" mark is inherited by summaries and artifacts |
| T3 | The model rewrites project instructions, which apply automatically from the next message | B5 | H | Only the user edits instructions, in the UI. The model may only suggest text. Versions, diff and undo |
| T4 | Path traversal or symlinks reach files outside the allowed folder | B3, B5 | H | Canonical paths checked against an allowed root; files stored by content hash |
| T6 | A fake or altered installer or update | B7 | M | Builds come from our own repository; v1 has no automatic updates; later ones must be signed |
| T7 | A saved reply that was changed gives orders or breaks the conversation when it is sent again | B2, B5 | M | Only the known blocks of the assistant are accepted from a replay record. If one is not valid, the conversation goes on with its text |
| T5 | A malicious dependency | Build | M | Lockfiles, `cargo audit`, `cargo deny`, `npm audit`, no deprecated packages, new versions wait 7 days, few dependencies |

### Repudiation

| ID | Threat | Where | Risk | Control |
|---|---|---|---|---|
| R1 | It is unclear who caused an action: user, model or injected content | Core | M | Audit log with actor, tool, argument hash, approval and context manifest ID |
| R2 | The log is edited or erased | B5 | L | Append-only, hash-chained entries; no tool can access the log |

### Information disclosure

| ID | Threat | Where | Risk | Control |
|---|---|---|---|---|
| I1 | Data leaves through a tool, for example hidden in a URL | B4 | H | Section 6 rules; outbound requests visible to the user |
| I2 | Data leaves through rendered output (remote images, links) | B1 | H | Sanitized Markdown, no automatic remote loading, strict Content Security Policy, no network and no WebRTC in the windows; a link opens only after the core shows its whole address and the user accepts |
| I3 | API keys leak through logs, errors, UI or context | B2, B5 | H | Stored in the operating system key store, write-only in the UI, redaction; keys never enter the context or the sandbox |
| I4 | SSRF: a tool reads internal services or cloud metadata | B4 | H | Reject private, loopback and link-local addresses; connect only to the validated IP; no automatic redirects [5] |
| I5 | Content crosses projects | B5 | M | Every query scoped by project ID; separate search indexes |
| I6 | Fallback or a model switch sends data to an unwanted provider | B2 | M | Allowed providers per project; fallback stays inside that list |
| I7 | Hidden context is extracted | B2 | L | Treat all context as readable by the user; keep no secrets in it |
| I8 | A notification shows private text on a locked screen | – | L | Its text is fixed: it never holds a title, a project or a message |
| I9 | A restored copy allows again a provider that the user had taken out | B5 | M | A restore never allows more than what was allowed just before it |
| I10 | A "local" model that really runs in the cloud receives a conversation | B2 | M | Ollama says where each model runs. The ones of the cloud are refused in the list, when saving and before each call, and a reply that comes from there is cut |

### Denial of service

| ID | Threat | Where | Risk | Control |
|---|---|---|---|---|
| D1 | Loops or injected tasks burn tokens and money | Core | H | Hard limits in code: model calls per turn, always; cost per turn, node, run and day, if the user sets them |
| D2 | A malicious file exhausts memory or CPU (zip or PDF bomb) | B6 | M | Parsers in a separate process with size, time and memory limits |
| D3 | A provider fails or limits the rate | B2 | M | Timeouts, backoff, circuit breaker, allowed fallback |
| D4 | The fallback spends more than the user expects | Core | L | Off until the user turns it on; its price goes through the same limits, and the reply says which model answered |

### Elevation of privilege

| ID | Threat | Where | Risk | Control |
|---|---|---|---|---|
| E1 | The model uses a powerful tool that the user did not intend | B3 | H | Deny by default; permissions per project and per tool, checked in code |
| E2 | Code escapes the sandbox | B3 | H | Windows process container, no network by default, no secrets, only the working folder is writable, own desktop so that the screen cannot be read, memory and time limits; without all of these, commands do not run ([ADR-0001](../decisions/0001-windows-sandbox.md)) |
| E3 | An approval is reused, forged by the main window or misleads the user | B1 | H | Only the protected window can approve. Each approval covers one exact action and expires; the UI shows the real arguments, not the model's description, with hidden characters as codes; the buttons wait a second after each change |
| E4 | A factory node gains more power through another node | Core | M | Each node has its own permissions; artifacts are validated data and carry no permissions |
| E5 | Model output runs as code in the UI, a shell or SQL | B1, B5 | H | Escape by context, parameterized SQL, argument lists instead of shell strings |
| E6 | A command leaves a script, setting or Git hook in the working folder that runs later outside the sandbox | B3 | H | Changes to these files are shown to the user; the app never runs hooks from the folder outside the sandbox |

## 6. Approval rule

**An action needs user approval when the instance holds private data and the action sends data out or changes state outside the sandbox.** It does not matter whether untrusted content was read.

| Flag, tracked in code | Set when |
|---|---|
| **Private** | Knowledge, memory, attachments or local files are in context. It never clears, even after compaction |
| **Action** | The next tool call would send data out or change state outside the sandbox |
| **Untrusted** | Untrusted content entered the instance. It does not affect this rule; it controls memory writes (T2). It never clears |

- Exception: requests to domains the user allowed for the project.
- Reading a page counts as sending data out, because its URL can carry data. Calls to the chosen model provider do not count; I6 covers them.
- Without private data, normal tool permissions apply.
- Factory runs that cannot ask must stop at a checkpoint. They never continue by default.

Most projects have knowledge or memory, so in practice most external actions will ask unless the domain is allowed. The allowlist must be easy to edit from the approval prompt.

## 7. OWASP LLM Top 10 (2026) coverage

| OWASP risk | Covered by |
|---|---|
| Prompt Injection | S2, T1, T2, section 6 |
| Sensitive Information Disclosure | I1–I6, I8–I10 |
| Excessive Agency | T3, E1–E4, section 6 |
| Supply Chain | T5 |
| Data and Model Poisoning | T2 for our data; model training is out of scope |
| Unbounded Consumption | D1–D4 |
| Misinformation | Partial: sources shown with results, review nodes, evaluation set |
| Hidden Context Exposure | I7 |
| Vector and Embedding Weaknesses | I5, T2 |
| Improper Output Handling | I2, E5 |

## 8. Order of work

1. **Before the first model call:** S1, S3, I2, I3, D1, audit log (R1).
2. **Before the first tool:** E1–E3, E5, T4, I4, section 6.
3. **Before attachments and web content:** T1, D2, I2, "untrusted" flag.
4. **Before memory:** T2, T3.
5. **Before the factory:** E4, budgets per node and run.

**Essential security tests:** main window cannot run protected commands; path traversal; SSRF including redirects and mapped IPv6; secrets absent from logs and context; project isolation; approvals cannot be reused; budgets stop a loop; a set of injection samples run against each supported model.

The first two steps, except the sandbox (E2), are built in milestone 1 of the [roadmap](../plan/roadmap.md); the rest arrive with the feature that needs them.

## 9. Remaining risks

- **Prompt injection has no complete fix.** An injected page can still produce a wrong or biased answer, even without tools.
- An allowed domain can itself be used to send data out.
- The audit chain shows accidental changes, partial edits and edits made without redoing it. Someone with full access to the file can rebuild the whole chain or cut its end.
- The erased arguments of an approval can stay in the write-ahead file until SQLite reuses it or the app closes. Disk encryption protects them.
- To check a certificate, Windows can ask by itself for the addresses written in it. Those requests do not go through our network exit; they carry no data of the user.
- A copy of another computer, or of a folder that is no longer connected, does not expire. What was deleted later is still in it, encrypted.
- The network library keeps copies of a key while it sends a request, and does not erase them from memory.
- In an instance without private data, injected content can still trigger an action that normal tool permissions allow.
- Users may approve without reading. We reduce the number of prompts, but cannot remove this risk.
- Providers see everything sent to them.
- Code injected in the main window could read the conversations and send messages to the provider, inside the limits of calls and money. What stops it: nothing remote is loaded, the text of a model is never HTML, and the window has no network of its own. What remains: a flaw in the web view or in our own code. It could not see the keys, change the limits or send to another address.
- The adapters of Claude, OpenAI and Gemini follow their documentation, and were not tried with the real services ([ADR-0004](../decisions/0004-providers.md)). If one is wrong, the reply ends with an error, or its cost can differ from the bill.
- The provider can keep the messages for a time and, if the user does not turn it off in its panel, use them to improve its models. The key screen explains it.
- Code injected in the main window could still edit instructions. Every change is visible, versioned and reversible, and it cannot approve actions.
- The system web view can have its own flaws. Windows updates it, not us.

## 10. Decision

Agreed 2026-12-26: approval is required when private data and an external action coincide (section 6). The per-project list of allowed domains is part of our proposal.

## Sources

1. [Microsoft: STRIDE categories](https://learn.microsoft.com/azure/security/develop/threat-modeling-tool-threats)
2. OWASP Top 10 for LLM Applications 2026, read through [Invicti](https://www.invicti.com/blog/web-security/owasp-llm-top-10-2026-whats-new) and [Help Net Security](https://www.helpnetsecurity.com/2026/08/06/owasp-2026-llm-top-10-released/). The [OWASP page](https://genai.owasp.org/llm-top-10/) we could read still showed the 2025 edition
3. [Agents Rule of Two, summarized by Simon Willison](https://simonwillison.net/2025/Nov/2/new-prompt-injection-papers/)
4. [Tauri: capabilities](https://v2.tauri.app/security/capabilities/)
5. [OWASP: SSRF prevention](https://cheatsheetseries.owasp.org/cheatsheets/Server_Side_Request_Forgery_Prevention_Cheat_Sheet.html)
