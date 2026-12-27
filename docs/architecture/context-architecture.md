# Context Architecture

**Status:** proposal, design phase. Sources checked 2026-12-26. The product is a desktop app; this document does not depend on that.
**Scope:** how the harness organizes projects, instructions, knowledge, memory, instances, turns and tools.
**Labels:** section 2 is documented by the linked source. Section 3 is inferred. Sections 4 to 10 are our design.

## 1. Summary

1. **Context is compiled, not stored.** The database keeps immutable records. For each model call, a context compiler selects and orders them for the target model.
2. **Stable content goes first, volatile content last**, so provider caches keep working.
3. **Position and authority are separate.** Every segment is labeled as an instruction or as data. Data never gains authority.
4. **Load little, fetch the rest.** Indexes are always present; details arrive through tools.
5. **The prefix is frozen for an "epoch".** Anything that rewrites earlier context happens only at an epoch boundary.

## 2. What Claude documents

| Topic | Documented behavior | Source |
|---|---|---|
| Classic projects | Each has its own chats, instructions and knowledge base | [1] |
| Knowledge | Loaded in context when it fits. Near the limit, paid plans switch automatically to a search tool that retrieves relevant parts, and can switch back | [2] |
| Projects (beta) | Each thread has its own context window. Instructions (max 16,000 characters) go to each new thread. Changed instructions reach new threads, not running ones | [3] |
| Project memory (beta) | Stored as files. Cloud threads read the `MEMORY.md` index at start and open other files when needed | [3] |
| Chat memory | Saved as topics. A project uses its own memory plus account memory (can be turned off), never another project's. Past-chat search runs as a tool call | [4] |
| Claude Code instructions | `CLAUDE.md` files are concatenated from broad to specific, and sent as a user message after the system prompt. They guide the model but are not enforced; hooks and permissions enforce | [5] |
| Claude Code memory | Only the first 200 lines or 25 KB of the index load at start; topic files load on demand | [5] |
| Request order | Cache prefix is `tools` → `system` → `messages`. A change invalidates its level and everything after it | [6] |
| Context size | Everything sent counts, cached or not. Accuracy and recall degrade as tokens grow ("context rot") | [7] |
| Tools | Selection degrades beyond 30–50 tools. Deferred tools stay out of the prefix and load when found by search | [8][9] |
| Compaction | Older turns are replaced by a summary. In Claude Code, root instructions and memory are then reloaded from disk | [10][11] |
| Preserved thinking | On recent models, a thinking block is tied to the exact `system`, `tools` and earlier messages. Editing them can cause a 400 error | [12] |
| Trust | Documents, search results and tool outputs are information, not commands. Third-party content belongs in tool results, never in the system prompt | [13][14] |
| Subagents | Work in a separate window; only a summary and a small metadata trailer return | [11] |

## 3. What we infer

- **Not found in public docs:** the exact order in which claude.ai places project instructions, knowledge and memory; its switch-to-search threshold; how it encodes a quoted reply. Our choices for these are our own.
- Classic projects, the Projects beta and Claude Code are different products. The common pattern we extract is: *small stable instructions + always-loaded index + on-demand detail + isolated windows*.
- Most Claude guidance should transfer to other models (put stable content first, keep context small), but this must be tested with our evaluation set.

## 4. Context layers

The compiler emits layers in this order. Adapters map them to each provider.

| # | Layer | Content | Changes | Authority |
|---|---|---|---|---|
| 1 | Tools | Core tools plus `tool_search` | Per epoch | Harness |
| 2 | Harness policy | Behavior, trust rules, per-family prompt | Per release | Harness |
| 3 | Project instructions | Text written by the user | Per epoch | User (standing) |
| 4 | Memory index | One line per memory topic | Per epoch | Data |
| 5 | Knowledge | Full files, or a file index when in search mode | Per epoch | Data |
| 6 | History | Summary of old turns, then recent turns verbatim | Append-only | Per item |
| 7 | Current turn | Attachments, quotes, date, then the user's message last | Every turn | User; attachments and quotes are data |

- Layers 1–3 map to `tools` and `system`. Layers 4–5 open the first user message, tagged with source, so data never sits in the system prompt.
- Volatile values such as the date go only in layer 7.
- User text comes last: Anthropic reports up to 30% better quality in tests with the query after long documents [15].

## 5. Rules for each element

**Project.** The isolation boundary. In v1, instructions, knowledge, memory and instances never cross projects.

**Instructions.** Versioned; max 16,000 characters. They guide the model. Anything that *must* hold (permissions, budgets, approvals) is enforced in code.

**Knowledge files.** Two modes, chosen by token budget for the current model:
- *Inline:* all files in context.
- *Search:* only the index in context, plus `knowledge_search` and `knowledge_read`. Results return as tool results with file, version and position.

Files the user adds are data without authority. The user can mark a file as *untrusted* (for example, from a third party); it is then served only through tool results, never inline.

**Memory.** Facts and decisions learned while working, one topic per entry, with a link to the source turn.
- The model writes through a `memory` tool; the user can view, edit and delete everything.
- Instructions win over memory when they conflict.
- Once untrusted content (web pages, tool results from outside, files marked untrusted) enters an instance, its memory writes need user approval, even after compaction. This prevents an injected page from persisting itself.

**Instance.** One conversation with its own context. It shares only project-level content. Reading other instances of the same project, if added, is an explicit tool call.

**Turn.** A user message and all work until the final reply. Messages written meanwhile can join it between tool calls. It can contain several model calls, so we record tokens, cost and latency per **model call** and sum them per turn. This adds one level to the brief: project → instance → turn → model call → tool call.

**Quotes.** Stored as source message, position and text. Rendered as a labeled excerpt just before the user's message. A quote stays data, even when it quotes an instruction.

**Attachments.** Belong to the instance, not to project knowledge, unless the user promotes them.

**Tools.** Keep 3–5 core tools loaded; use `tool_search` from about 10 tools or 10k tokens of schemas (Anthropic's guidance [8]). Large results are stored on disk, and the context gets an excerpt plus a reference.

**Factory nodes.** Each node run is a new instance: role prompt, its own tools, and the typed input artifact. It receives artifacts, not the previous node's transcript. This answers open question 5 of the brief with **message passing**, for now.

## 6. Epochs and compaction

An **epoch** is a span of turns that share the same frozen layers 1–5. Within it, history is append-only. This protects the cache and preserved thinking.

A new epoch starts when:
- history reaches the compaction threshold;
- the user has changed instructions, knowledge or memory since the last message;
- the user switches to a model whose window cannot hold the current context.

**Changed project content applies automatically from the next message**, in open and new instances. A turn already running finishes with the version it started with.
- The compiler reloads layers 1–5 and keeps the history. No summary is needed. Reasoning blocks that are no longer valid are dropped.
- The conversation shows a small "Instructions updated" marker, and the manifest records the version used by each call.
- Cost: the next call usually pays for the full context again, once per change.
- Memory written by the model does not start an epoch. It is already in the history of the instance that wrote it, and other instances load it at their next epoch.

**At a compaction boundary:** replace old tool results with references → summarize old turns → reload layers 1–5 from the database → keep recent turns verbatim, dropping reasoning blocks that are no longer valid.

- The summary keeps goals, decisions, constraints, open items and file references. It has data authority, and records its source range, model and prompt version.
- Originals are never modified. The UI always shows the full conversation.
- Our own summarizer is the default because it works with every provider. Native compaction is an optional adapter feature.

**Model switch.** Stored history is neutral. Opaque reasoning blocks are kept with their provider and model. The Anthropic adapter returns them unchanged; other providers never receive them. The first call after a switch normally pays for the full context again.

## 7. Token budget

`usable = context window − reserved output − safety margin`

| Part | Initial limit (to tune with evaluations) |
|---|---|
| Layers 1–4 | 10% of usable |
| Inline knowledge | 25% of usable, otherwise search mode |
| Memory index | 200 lines or 25 KB, and within the 10% above |
| Compaction trigger | 75% of usable, or a lower per-model cap in the registry |

- If mandatory content does not fit, fail with a clear message. Never truncate instructions silently.
- Small local models may need smaller prompts and earlier compaction.

## 8. Provider mapping

| | Anthropic | OpenAI | Gemini |
|---|---|---|---|
| Caching | Explicit breakpoints (max 4) or automatic; 5 min or 1 h [6] | Shared prefix; 30 min default on GPT-5.6 and later [16] | Implicit on 2.5 and later; explicit only on some models [17] |
| Minimum prefix | 512–4,096 tokens by model | 1,024 tokens on GPT-5.6 and later | 2,048–4,096 tokens by model |
| Adapter work | Place breakpoints after layers 3, 5 and 6 | Keep the prefix byte-identical | Keep large shared content first |

Mistral caches by itself, in blocks of 64 tokens, and needs no markers ([ADR-0003](../decisions/0003-mistral-api.md)).

These values change often, so they live in the model registry, not in code. OpenAI-compatible servers, including Ollama, declare their own capabilities; assume no caching until tested.

## 9. Security

Summary only; the full analysis is in [threat-model.md](threat-model.md).

| Risk | Control |
|---|---|
| Prompt injection | Authority label on every segment; untrusted content only in tool results, JSON-encoded, with its source |
| Injection that succeeds anyway | Permissions, sandbox and approvals enforced in code, never by the prompt |
| Memory poisoning | Approval for writes after untrusted content; source link; user review |
| Summary laundering | Summaries stay data and cannot create permissions or approvals |
| Cross-project leak | Every query is scoped by project ID; isolation tests |
| Secret exposure | API keys never enter the context; tools receive handles, not values |
| Data sent to the wrong provider | Check the provider's data policy before a model switch or fallback |
| Model rewriting its own rules | Only the user edits instructions, in the UI; the model has no tool for it |
| Incomplete deletion | Deleting an instance also deletes its summaries and search index, and offers to delete memories it created |

The deletion control differs from Claude, where deleting a conversation does not remove the memories it generated [4].

## 10. Context manifest

Each model call saves a manifest: for every segment, its layer, source ID, version hash, authority, token count, and whether it was included, summarized or left out, and why. It stores no content.

It powers the visible context view, the per-instance statistics, reproducible tests and security audits.

**New records:** instruction version, knowledge file version, memory entry, epoch, summary, model call, context manifest.

**Essential tests:** same input gives an identical prefix; budgets are respected; data never lands in the system layer; projects stay isolated; deletion cascades; a model switch keeps history valid.

## 11. Decisions

| # | Question | Answer | Status |
|---|---|---|---|
| 1 | Do changed instructions affect open conversations? | Yes, automatically from the next message | Agreed 2026-12-26 |
| 2 | Can the model save memory without asking? | Yes, except after reading untrusted content | Agreed 2026-12-26 |
| 3 | Is there memory shared across projects? | Not in v1; planned for v1.1 | Agreed 2026-12-26 |
| 4 | How do factory nodes communicate? | Message passing with typed artifacts. Explore alternatives later | Agreed for now 2026-12-26 |

**v1.1 backlog:** memory shared across projects. It must be opt-in per project and keep the isolation controls in section 9.

**Related:** [threat-model.md](threat-model.md), [message-format.md](message-format.md).

## Sources

1. [What are projects?](https://support.claude.com/en/articles/9517075-what-are-projects)
2. [RAG for projects](https://support.claude.com/en/articles/11473015-retrieval-augmented-generation-rag-for-projects)
3. [Projects in Claude Code (beta)](https://code.claude.com/docs/en/claude-projects)
4. [Chat search and memory](https://support.claude.com/en/articles/11817273-use-claude-s-chat-search-and-memory-to-build-on-previous-context)
5. [How Claude remembers your project](https://code.claude.com/docs/en/memory)
6. [Prompt caching](https://platform.claude.com/docs/en/build-with-claude/prompt-caching)
7. [Context windows](https://platform.claude.com/docs/en/build-with-claude/context-windows)
8. [Tool search tool](https://platform.claude.com/docs/en/agents-and-tools/tool-use/tool-search-tool)
9. [Tool use with prompt caching](https://platform.claude.com/docs/en/agents-and-tools/tool-use/tool-use-with-prompt-caching)
10. [Compaction](https://platform.claude.com/docs/en/build-with-claude/compaction)
11. [Explore the context window](https://code.claude.com/docs/en/context-window)
12. [Preserved thinking](https://platform.claude.com/docs/en/build-with-claude/preserved-thinking)
13. [Claude's constitution](https://www.anthropic.com/constitution)
14. [Mitigate jailbreaks and prompt injections](https://platform.claude.com/docs/en/test-and-evaluate/strengthen-guardrails/mitigate-jailbreaks)
15. [Prompting best practices](https://platform.claude.com/docs/en/build-with-claude/prompt-engineering/claude-prompting-best-practices)
16. [OpenAI prompt caching](https://developers.openai.com/api/docs/guides/prompt-caching)
17. [Gemini context caching](https://ai.google.dev/gemini-api/docs/generate-content/caching)

See also [Effective context engineering for AI agents](https://www.anthropic.com/engineering/effective-context-engineering-for-ai-agents).
