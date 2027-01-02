# Neutral Message Format

**Status:** proposal, design phase. Provider facts checked 2026-12-26.
**Scope:** the internal format for messages, tools, responses, streaming and usage. Every other part of the harness uses only this format.
**Related:** [context-architecture.md](context-architecture.md), [threat-model.md](threat-model.md).

## 1. Principles

1. **One format inside, adapters at the edge.** Only adapters know provider formats.
2. **Two records per model output:** neutral *parts*, used by everything, and the *replay record*, the exact provider output, used only to send it back to the same provider.
3. **Trust labels are set by the harness.** They never come from the text, the model or the provider.
4. **Nothing is lost silently.** If a model cannot receive something, the adapter converts it by a fixed rule and records it in the context manifest.
5. **The harness owns the conversation.** We do not rely on provider-side storage.

## 2. What providers do today

| | Anthropic Messages | OpenAI Responses | Gemini | Ollama (OpenAI-compatible) |
|---|---|---|---|---|
| Unit | Messages with content blocks [1] | Typed items [4] | `generateContent`: contents with parts. Interactions API: steps [6] | Chat messages or Responses items [8] |
| Standing instructions | Top-level `system` [1] | `developer` message or `instructions` [4] | System instruction | `system` message |
| Tool arguments | JSON object | JSON **string** [5] | JSON object | JSON **string** |
| Tool result | `tool_result` block, linked by ID, first in the next user message [2] | `function_call_output`, linked by `call_id` [5] | Function response; `function_result` in Interactions [6] | Tool message or `function_call_output` |
| Tool failure | `is_error` flag [2] | Text in the output | Text in the output | Text in the output |
| Reasoning to return | Signed thinking blocks, unchanged | Reasoning items, encrypted [4][5] | Thought signatures; missing ones cause a 400 on Gemini 3 [7] | Not required, to be tested |
| Provider storage | Stateless by default [1] | Stores by default; `store: false` available [4] | Interactions stores by default; `store=false` available [6] | Stateless [8] |

Cells without a number are our working knowledge. What each adapter does, and what was not checked with the real services, is in [ADR-0004](../decisions/0004-providers.md).

**API choice per provider:** Anthropic Messages; OpenAI Responses with `store: false`; Chat Completions for Mistral ([ADR-0003](../decisions/0003-mistral-api.md)) and for other compatible servers. For Gemini, Google recommends the Interactions API for new development [6], so we use it with `store=false`. Two things are still unchecked: that stateless tool use works, and its caching, because Google documents implicit caching there through stored interactions [10]. `generateContent` remains supported and is the alternative. Ollama has its own API, because the compatible one ignores the size of the context.

## 3. Structure

```
instance
└── turn                     a user message and the work until the final reply;
    │                        later user messages can join between tool calls
    ├── message (user)
    ├── model call           model, usage, stop reason, manifest, replay record
    │   └── message (assistant)
    ├── message (tool)       results of the calls above
    ├── message (user)       optional, written while the model was working
    └── model call ...
```

**Message fields**

| Field | Meaning |
|---|---|
| `id`, `instance_id`, `turn_id`, `seq` | Identity and order |
| `role` | `user`, `assistant`, `tool` or `harness` |
| `parts` | Ordered list of parts |
| `model_call_id` | Only for `assistant` |
| `created_at`, `schema_version` | Time and format version |

`harness` messages are notices such as "Instructions updated". Project instructions are not messages; the context compiler adds them.

**Part types**

| Part | Main fields | Notes |
|---|---|---|
| `text` | `text` | Markdown |
| `image`, `document` | `file_hash`, `media_type`, `name` | Reference only; bytes stay on disk |
| `quote` | `source_message_id`, `start`, `end`, `text` | Always data |
| `tool_call` | `call_id`, `name`, `arguments`, `arguments_raw` | Raw string kept when the provider sends a string |
| `tool_result` | `call_id`, `status`, `parts`, `full_output_hash` | Status: `ok`, `error`, `denied`, `timeout`, `cancelled`, `unknown` (cut off, may have happened) |
| `reasoning` | `summary` | Visible text only; the opaque data stays in the replay record |
| `refusal` | `text` | Kept apart from normal text |
| `summary` | `text`, `from_seq`, `to_seq` | Created by compaction |
| `unknown` | `provider`, `type` | A new provider type: shown as unsupported, never dropped |

Audio and video fit later as new part types.

**Labels on every part**

| Label | Values | Use |
|---|---|---|
| `origin` | `user`, `model`, `tool`, `file`, `memory`, `node`, `harness` | Audit and display |
| `authority` | `instruction`, `data` | Section 4 of the context architecture |
| `untrusted` | yes / no | Controls memory writes |
| `private` | yes / no | Controls approval of external actions |

Labels are inherited: a summary, quote or artifact built from a labeled part keeps `untrusted` and `private`.

**Example**

```json
{
  "id": "msg_18", "turn_id": "turn_6", "seq": 18, "role": "tool", "schema_version": 1,
  "parts": [{
    "type": "tool_result", "call_id": "call_42", "status": "ok",
    "origin": "tool", "authority": "data", "untrusted": true, "private": false,
    "parts": [{ "type": "text", "text": "{\"source\":\"https://example.com\",\"body\":\"...\"}" }],
    "full_output_hash": "sha256:..."
  }]
}
```

## 4. Rules that always hold

1. Messages are never edited, only deleted, and `seq` only grows.
2. Every `tool_call` gets exactly one `tool_result`, also when it fails, is denied or is cancelled.
3. All results of parallel calls go together, in call order, before any new text.
4. We generate `call_id`. The adapter maps it to the provider's ID.
5. Tool arguments are validated against the schema **before** permission checks and execution. Invalid arguments return an `error` result, with a retry limit.
6. Only the user or the harness can create a part with `instruction` authority.
7. An interrupted reply is saved and marked incomplete. Incomplete tool calls never run.

## 5. Tool definition

`name`, `description`, `input_schema` (JSON Schema), plus harness-only fields that are never sent to the model: `effect` (`read`, `write`, `external`), `permission`, `timeout`, `output_limit`, `deferred`.

`effect` decides when the approval rule applies. A tool without a declared effect is treated as `external`.

Schemas use a common subset of JSON Schema. Adapters adjust provider differences, such as strict mode.

## 6. Responses, errors and usage

**Stop reasons:** `completed`, `tool_calls`, `max_output`, `context_full`, `refused`, `cancelled`, `error`, `other`. The provider's original value is stored as well. Unknown values become `other` and never count as success.

**Errors:**

| Kind | Action |
|---|---|
| `rate_limit`, `overloaded`, `timeout`, `network` | Retry with backoff, then allowed fallback |
| `context_too_long` | Compact once, then retry |
| `auth`, `billing`, `invalid_request` | Stop and tell the user |
| `content_policy` | Stop; no automatic switch to another provider |

**Usage per model call:** `input_uncached`, `cache_read`, `cache_write`, `output`, `reasoning`, `cost`, `time_to_first_token`, `total_time`. `reasoning` is a part of `output`, not an extra. A value the provider does not report is stored as unknown, not as zero. Cost uses the price version valid at that moment.

## 7. Streaming

Adapters turn provider events into one set:

`call_started` → `part_started` → `part_delta` → `part_finished` → `usage` → `call_finished` or `call_failed`

- Tool arguments arrive in fragments. They are parsed only after `part_finished`.
- Usage values replace earlier ones. Anthropic, for example, reports cumulative counts [3].
- Unknown events are ignored and logged by type, without content.
- The UI receives these same events through a channel, renamed as in [api-contract.md](api-contract.md), which also defines how to continue after a reload.

## 8. Sending history to a model

| Case | Rule |
|---|---|
| Same provider | Send the replay record unchanged, reasoning included. After a change of instructions, Claude gets it without the reasoning, which was signed with the earlier ones |
| Record that the provider refuses | Ask once more, with the text of every reply |
| Another Claude model | Send everything; the API drops the blocks that model cannot read [9] |
| Another provider | Build from neutral parts, without opaque reasoning |
| No image or PDF support | The UI warns when attaching; a new message with that file is rejected before calling the model. The file is not sent and the user sees a warning that the model does not accept it. Files already in the history become a short "file not available to this model" note, so the model knows something is missing |
| No tool support | Earlier calls and results become labeled data text; tools are disabled |
| Gemini 3 or later with calls made by another model | Its signatures do not exist. Send past calls as labeled data text; Google strongly discourages adding calls its API did not generate [7] |

**Model changes happen between turns.** If a fallback is needed in the middle of a turn, finished tool results are kept and tools are not run again, to avoid repeating their effects.

## 9. Security

- The replay record can contain private text. It has the same protection, retention and deletion as the message.
- If a secret is removed from history, the replay record is deleted too, with later ones that depend on it [9].
- Limits apply before parsing: size per part, parts per message, nesting depth and calls per turn.
- Untrusted tool text is JSON-encoded by the core, not by each tool.
- Control and invisible Unicode characters in untrusted text are shown or removed.

## 10. Essential tests

- For each adapter: neutral → provider → neutral keeps the meaning, using recorded responses.
- The same history always produces identical bytes, to protect the cache.
- Switch among the three providers in one conversation that has tools and images.
- Parallel calls, denied calls, interrupted streams and unknown events.
- Labels survive summaries, quotes and factory artifacts.
- Model or tool text cannot change a label.

## 11. Decisions

| # | Question | Answer | Status |
|---|---|---|---|
| 1 | Keep the exact provider output as well as the neutral format? | Yes | Agreed 2026-12-26 |
| 2 | What happens if a model cannot read an image or PDF? | Only a warning that the model does not accept the file. No text extraction | Agreed 2026-12-26 |

**Next step:** [database-schema.md](database-schema.md).

## Sources

1. [Anthropic: using the Messages API](https://platform.claude.com/docs/en/build-with-claude/working-with-messages)
2. [Anthropic: handle tool calls](https://platform.claude.com/docs/en/agents-and-tools/tool-use/handle-tool-calls)
3. [Anthropic: streaming](https://platform.claude.com/docs/en/build-with-claude/streaming)
4. [OpenAI: migrate to the Responses API](https://developers.openai.com/api/docs/guides/migrate-to-responses)
5. [OpenAI: function calling](https://developers.openai.com/api/docs/guides/function-calling)
6. [Google: migrating to the Interactions API](https://ai.google.dev/gemini-api/docs/migrate-to-interactions)
7. [Google: thought signatures](https://ai.google.dev/gemini-api/docs/generate-content/thought-signatures)
8. [Ollama: OpenAI compatibility](https://docs.ollama.com/api/openai-compatibility)
9. [Anthropic: preserved thinking](https://platform.claude.com/docs/en/build-with-claude/preserved-thinking)
10. [Google: Interactions API overview](https://ai.google.dev/gemini-api/docs/interactions-overview)
