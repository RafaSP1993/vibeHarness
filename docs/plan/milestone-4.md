# Milestone 4 Implementation Plan: Several Models

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Use Claude, OpenAI, Gemini, Mistral and local models in the same conversation, decide which providers each project can use, and compare their cost and speed.

**Architecture:** Each provider is one adapter in `providers`, behind the `Provider` interface that Mistral already uses. `engine` picks the adapter from the model of each call and never learns a provider's format. `store` holds the catalog, the prices and the providers allowed in each project, and refuses to record a call to any other. The network exit gains one more way out, only for Ollama on this computer.

**Tech Stack:** Rust 1.101, Tauri 2.13, Angular 22, rusqlite. No new library.

**Spec:** [roadmap.md](roadmap.md) (milestone 4), [message-format.md](../architecture/message-format.md) sections 2 and 6 to 8, [context-architecture.md](../architecture/context-architecture.md) sections 6 and 8, [threat-model.md](../architecture/threat-model.md) (S3, I6, D3), [api-contract.md](../architecture/api-contract.md), [database-schema.md](../architecture/database-schema.md).

**Status:** approved by the user on 2026-12-31, with the five decisions at the end as recommended. In progress. Checked on 2026-12-30 against what milestone 3 built.

**Change of 2027-01-01:** the user decided to add the cloud providers without testing them against the real services. Their adapters are written from the documentation, and the steps with a key (Task 1 and Step 5 of Tasks 4 to 6) are not done. What this leaves unchecked is in [ADR-0004](../decisions/0004-providers.md).

## Global Constraints

- The constraints of [milestone-3.md](milestone-3.md) still apply: test first, 80% of lines, `unsafe` forbidden, no network port, no private text in logs, errors or audit entries, texts of the interface in Spanish, one pull request per task.
- Tests never call a real provider. Real calls are made only by the scripts of Task 1, by hand, with invented data.
- API keys are never written in a chat, a file or the repository. The user types them in the protected window. The scripts read them from the secrets of their environment.
- A conversation goes only to providers allowed in its project. The core checks it, whatever the window says.
- We ask every provider not to store the conversation, where it has that setting, and never use its conversation identifiers.
- Names, prices and sizes of the models are data, never code. Every price has the date from which it is valid.
- What a provider sends is untrusted: sizes are limited before reading, unknown events are ignored and unknown reasons never count as success.

## Scope

| In this milestone | Later |
|---|---|
| Claude, OpenAI and Gemini, text only | Images and PDF (6), tools (7) |
| Local models with Ollama on the same computer | Other compatible servers, such as LM Studio or OpenRouter, when the user needs one (decision 4) |
| Change of provider inside a conversation | Summaries when the new model is smaller (5) |
| Providers allowed in each project | |
| Retries, and one optional fallback model per project | Chains of cheap and expensive models (9) |
| Statistics by day, provider and model | Statistics by box of the factory (10), quality comparison with an evaluation set (5) |
| The effort of each model fixed in the catalog | A control to choose it, if the user misses it |

## What the User Needs First

None of these are needed to approve the plan. Each one only blocks the real test of its own provider, so the rest goes on.

| Provider | What | Notes |
|---|---|---|
| Claude | API key from the [Claude Console](https://platform.claude.com) | **Paid apart from the Claude subscription.** A Pro or Max plan does not include the API. It is charged by use |
| OpenAI | API key from its platform | Also apart from ChatGPT. Reasoning summaries may ask for the organization to be verified [5] |
| Gemini | API key from Google AI Studio, in a project **with billing enabled** | On the free tier Google can use the messages to improve its products [8]. Its strongest model is not on the free tier |
| Ollama | Ollama installed and one model downloaded | Free. How well it runs depends on the graphics card |

The scripts of Task 1 also need `api.anthropic.com`, `api.openai.com` and `generativelanguage.googleapis.com` allowed in their environment, each key as a secret of its host. On 2026-12-28 `api.openai.com` was blocked there.

## Models Offered

Read on 2026-12-28 in the pages of each provider [1][4][7]. USD per million tokens. **Check them again in Task 1:** they changed several times during 2026.

| Model | Input | Cached | Cache write | Output | Context |
|---|---|---|---|---|---|
| Claude Opus 5.6, `claude-opus-5-6` | 4 | 0.20 | 5 | 20 | 1,000,000 |
| Claude Sonnet 5.6, `claude-sonnet-5-6` | 2 | 0.10 | 2.50 | 10 | 1,000,000 |
| Claude Haiku 5.5, `claude-haiku-5-5` | 0.10 | 0.01 | 0.125 | 0.50 | 1,000,000 |
| — with more than 100,000 tokens of input | 0.50 | 0.05 | 0.625 | 2.50 | |
| GPT-6.3 Astra, `gpt-6.3-astra` | 8 | 0.40 | 10 | 40 | 1,050,000 |
| — with more than 272,000 | 16 | 0.80 | 20 | 60 | |
| GPT-6.2 Sol, `gpt-6.2-sol` | 2 | 0.10 | 2.50 | 10 | 1,050,000 |
| — with more than 272,000 | 4 | 0.20 | 5 | 15 | |
| GPT-6 Luna, `gpt-6-luna` | 0.10 | 0.01 | 0.125 | 0.50 | 1,050,000 |
| — with more than 272,000 | 0.20 | 0.02 | 0.25 | 0.75 | |
| Gemini 4 Carbon, `gemini-4-carbon` | 4 | 0.20 | 4, and 5 from 2027-01-12 | 20 | 1,048,576 |
| Gemini 4 Hydrogen, `gemini-4-hydrogen` | 1.50 | 0.075 | 1.50, and 1.875 from 2027-01-12 | 7.50 | 1,048,576 |
| Gemini 3.8 Flash, `gemini-3.8-flash` | 0.75 | 0.075 | 0.75 | 3.75 | 1,048,576, to confirm |
| — from 2027-01-01 | 1.50 | 0.15 | 1.50 | 7.50 | |
| Ollama | 0 | 0 | 0 | 0 | The size chosen by the user |

- **Three per provider:** the strongest of the usual ones, a balanced one and a cheap one. Adding another is one row in a migration.
- **Not offered:** Claude Fable 5.2 (8 / 40 USD), which Anthropic recommends only when Opus is not enough, GPT-6.1 Terra, between two others, and every preview.
- A long request pays the higher price for **all** its tokens, also the cached ones.
- Mistral Large 4 stays as the default model of the app. A new key never changes it.
- Mistral does not charge extra for writing the cache, so its price there is the one of the input.

## Differences That Matter

| | Claude | OpenAI | Gemini | Ollama |
|---|---|---|---|---|
| Service | Messages [2] | Responses [4] | Interactions [6] | Its own `/api/chat` [9] |
| Key | `x-api-key` | `Authorization: Bearer` | `x-goog-api-key` | None |
| Not storing | Nothing to ask | `store: false` | `store: false` | On this computer |
| Instructions | `system` | `instructions` | `system_instruction` | Message `system` |
| Reasoning to return | Signed `thinking` blocks | Encrypted `reasoning` items | `thought` steps with their signature | None |
| Visible reasoning | `display: summarized` | `summary: auto` | `thinking_summaries: auto` | `message.thinking` |
| Cached tokens | Apart from the input | Inside the input | Inside the input | Not reported |
| Reasoning tokens | Inside the output | Inside the output | **Apart from the output** | Inside the output |
| End of the stream | `message_stop` | `response.completed`, `.incomplete` or `.failed` | `interaction.completed`, then `done` | `done: true` |

Three of these change the design:

1. **Claude ties its reasoning to all that came before it.** If the system prompt changes, sending back earlier `thinking` blocks gives an error 400 [3]. Our instructions change in open conversations from the next message, as agreed. So the rule of Task 3 leaves out the reasoning written under other instructions. Leaving out the oldest is allowed; leaving out one in the middle is not.
2. **Ollama's OpenAI-compatible service cannot set the size of the context** [9]. The default can be only 4,096 tokens, and users report that longer conversations lose their beginning without an error [11]. Task 1 checks it. Its own service accepts `num_ctx`, so we use that one.
3. **Ollama also offers models that run on its servers** [10]. They look like the local ones in the list. The app refuses them, or "local" would not mean local.

## Dependency Review

No new crate or npm package. **Rejected:** `anthropic` 0.1, the official Rust library, is a beta, and it would open its own connections. All requests must go through our network exit, which checks the address and holds the key. The same goes for the libraries of the others. The charts of the statistics are HTML and CSS.

## Review Focus

1. The user changes the instructions in a conversation with Claude, and the next message must work, not end in an error 400. (Tasks 3 and 4)
2. A conversation of 300,000 tokens with OpenAI costs double, and the spending limit must know it before the call. (Task 2)
3. The user takes a provider out of a project that has open conversations with it → they can be read, the next message says why it is not sent, and its text is not lost. (Tasks 8 and 11)
4. A key is replaced by one of another account, so the earlier encrypted reasoning is not valid → the conversation goes on without it. (Task 9)
5. Ollama is closed, or the model was deleted → a clear message in seconds, not a wait of minutes. (Task 7)

## File Structure

```
crates/domain/src/call.rs          rates, long requests, cost
crates/providers/src/
  lib.rs                           Provider, Providers
  http.rs                          what the adapters share: errors and stream of an answer
  sse.rs, lines.rs                 readers of events and of JSON lines
  anthropic/, openai/, gemini/, ollama/
                                   mod.rs, request.rs, decoder.rs, errors.rs, as in mistral/
  fixtures/<provider>/             recorded replies
crates/security/src/network/local.rs   the only way to this computer
crates/engine/src/
  history.rs                       what is sent when the provider or the instructions change
  health.rs                        providers that fail many times in a row
  turn.rs                          retries, repeat without records, fallback
crates/store/src/
  catalog.rs                       providers, models, prices, local models
  allowed.rs                       providers of each project and its fallback
  stats.rs                         totals and times
  migrations/007_catalog.sql, 008_allowed.sql
app/src/{providers,stats}.rs       commands
ui/src/app/chat/model-picker/      models by provider
ui/src/app/protected/{keys,providers}/
ui/src/app/stats/
scripts/record-providers.mjs       records real replies, by hand
docs/decisions/0004-providers.md
```

---

### Task 1: Check the real services

**Files:** Create `scripts/record-providers.mjs`, `docs/decisions/0004-providers.md`, `crates/providers/src/fixtures/{anthropic,openai,gemini,ollama}/`.

This is the Gemini prototype that milestone 0 left pending, extended to the other two. It costs less than 1 USD in total. If a key is missing, its provider is skipped and its adapter waits.

- [ ] **Step 1:** Write the script, with the cases of `record-mistral.mjs`: `text`, `reasoning`, `cut`, `only-reasoning`, `error-model`, `error-field`, `error-too-long`, and a wrong key.
- [ ] **Step 2:** `node scripts/record-providers.mjs <provider>`. Expected: one file per case, without the key or identifiers of the account. Look at each file before saving it in the repository, which is public.
- [ ] **Step 3:** Answer these questions with real requests and write the answers in the ADR:

| Provider | Question |
|---|---|
| All | Is a history accepted whose earlier replies are from another provider, as plain text? Two messages of the user in a row? |
| All | How long is the longest silence with a hard question? Our exit gives up after 120 seconds |
| All | Current prices, sizes and names |
| Claude | Is the reasoning refused after changing `system`, and accepted without the older blocks, as documented? Which code and message has an input that is too long? |
| Claude | Is a reply of Opus 5.6 accepted in a request to Sonnet 5.6 and to Haiku 5.5? |
| OpenAI | Does `store: false` return the encrypted reasoning by default? What happens with that of another model? Is `phase` returned? |
| Gemini | Does `store: false` work during several turns with its signatures? Is the cache used? Is a `model_output` step that it did not write accepted? |
| Gemini | Which status has a reply that is cut or blocked, and does the usage separate the cache writes? |
| Ollama | What does `/api/chat` do with an input longer than `num_ctx`? What does an error look like in the middle of a reply? **Checked on 2026-12-31 with 0.40.26:** it cuts the input to half of the context without saying so, unless `truncate` and `shift` are `false`. The error is a last line with only `error`. |

- [ ] **Step 4:** If Gemini fails without storage, use `generateContent` with `store: false`, the fallback of [message-format.md](../architecture/message-format.md), and correct Task 6 before starting it.
- [ ] **Step 5:** Commit `docs: check the services of each provider`.

---

### Task 2: Catalog and prices

**Files:** Create `crates/store/src/{catalog.rs,migrations/007_catalog.sql}`. Modify `crates/domain/src/call.rs`, `crates/store/src/{lib.rs,calls.rs,conversations.rs,deletion.rs}`.

**Interfaces — produces:**

```rust
// domain
pub struct Rates { pub input: Micros, pub cached: Micros, pub cache_write: Micros, pub output: Micros }
pub struct Prices { pub normal: Rates, pub long: Option<Long> }
pub struct Long { pub over: u64, pub rates: Rates }              // more input tokens than `over`, cached included
impl Prices {
    pub fn cost(&self, usage: &Usage) -> Option<Micros>
    pub fn highest(&self, input_tokens: u64, max_output: u64) -> Micros
}
// store: Model gains
pub provider: String, pub max_output: u32, pub effort: Option<String>
```

**Migration 007:**

- `providers`: the rows `anthropic`, `openai`, `gemini` and `ollama`.
- `models`: `max_output` and `effort`. 16,384 tokens for Mistral, as now, and 32,768 for the cloud models of this milestone, because their reasoning counts in it. Effort `medium` for the new ones; Mistral has none, as now. The new ones have `enabled` = 0 until each project has its list (Task 8) and their adapter is ready.
- `model_prices`: `cache_write`, `long_over`, `long_input`, `long_cached`, `long_cache_write`, `long_output`. The five `long_` ones are all empty or all filled. In the old rows, `cache_write` is the price of the input.
- An index on `started_at` in `model_calls`, for the statistics.
- `usage_history`: `has_maximum`, 1 if some cost added there is not exact. It is 1 in the old rows, because it was not saved. Deleting a conversation fills it from now on.

- [x] **Step 1: Write the failing tests**

```rust
migration_007_keeps_every_conversation()        // a database made with version 6
old_calls_keep_their_cost()
writing_the_cache_has_its_price()               // Opus 5.6: 1,000 written = 5,000 millionths
a_long_request_pays_more_for_everything()       // Sol, output 1,000: input 272,000 → 554,000; 272,001 → 1,103,004
cached_tokens_count_for_the_long_price()        // Haiku: 90,000 cached + 20,000 new → long
the_highest_cost_is_never_below_the_real_one()  // 10,000 random usages, each model of the catalog
a_price_starts_on_its_day()                     // 3.8 Flash: 2026-12-31T23:59:59.999Z and 2027-01-01T00:00Z
every_model_has_a_price_today()
```

- [x] **Step 2:** `cargo test -p domain -p store`. Expected: they do not compile.
- [x] **Step 3:** Implement. `highest` uses the dearer of `input` and `cache_write`. `MAX_OUTPUT` of the engine is replaced by the one of each model.
- [x] **Step 4:** `cargo test -p domain -p store -p engine`. Expected: all pass.
- [x] **Step 5:** Commit `feat(store): add the models of each provider`.

---

### Task 3: Several adapters at once

**Files:** Create `crates/providers/src/http.rs`. Modify `crates/providers/src/{lib.rs,mistral/}`, `crates/engine/src/{lib.rs,history.rs,turn.rs,simulated.rs}`, `crates/store/src/conversations.rs`, `app/src/{lib.rs,demo.rs}`.

**Interfaces — consumes:** Task 2. **Produces:**

```rust
pub trait Provider: Send + Sync {
    fn id(&self) -> &'static str;               // the name in `providers`
    fn format(&self) -> &'static str;
    fn call(&self, input: CallInput) -> Answer<'_, Box<dyn Stream>>;
}
#[derive(Clone)] pub struct Providers;
impl Providers {
    pub fn new(list: Vec<Arc<dyn Provider>>) -> Self
    pub fn get(&self, id: &str) -> Option<Arc<dyn Provider>>
}
pub enum Sent { User(String), Reply(String), Replay { record: Vec<u8>, same_start: bool } }
// CallInput gains: pub effort: Option<String>
// http.rs, inside the crate
pub trait Decode: Default + Send + 'static {
    fn push(&mut self, bytes: &[u8], events: &mut Vec<Event>) -> Result<(), CallError>;
    fn is_done(&self) -> bool;
    fn end(self) -> Result<Replay, CallError>;
}
pub async fn receive<D: Decode>(response: Response, explain: Explain) -> Result<Box<dyn Stream>, CallError>
pub type Explain = fn(u16, &HeaderMap, &[u8]) -> CallError;
// engine
Engine::new(store: Store, providers: Providers, updates: Updates) -> Engine
```

**Rules for the history:**

- A complete reply of the same format goes as its replay record. Any other goes as its visible text, without the reasoning, and never says which model wrote it.
- `same_start` is true if the call used the current `prompt_version` and `instruction_version`. As versions only grow, the false ones are always the oldest.
- A reply that the provider refused is shown on screen but is never sent back.
- The count of tokens of an earlier call is used as in milestone 3: exact with the same setup, plus the size of the instructions if they changed, and doubled with another model.
- **Except for a local model:** there the count of another model is not used, only the size in bytes. A cloud provider refuses what does not fit, but Ollama could cut it without saying so.

- [x] **Step 1: Write the failing tests**

```rust
each_model_uses_its_provider()                  // two simulated ones, with different formats
the_other_provider_gets_only_the_visible_text() // no reasoning, no record
coming_back_uses_the_old_records()              // A, B, A: the first reply of A goes as its record
new_instructions_mark_the_old_records()         // undoing the change too
a_refused_reply_is_not_sent_back()
labels_survive_a_change_of_provider()
a_local_model_ignores_the_count_of_another_one()
a_model_without_adapter_says_so()               // no call, and the message is kept
mistral_sends_the_same_bytes_as_before()        // fixtures made before this task
```

- [x] **Step 2:** `cargo test -p providers -p engine`. Expected: they do not compile.
- [x] **Step 3:** Move to `http.rs` what is not Mistral's: `Reply`, `read_error` and `from_network`. Mistral ignores `same_start`, because its reasoning is not signed.
- [x] **Step 4:** `cargo test --workspace`. Expected: all pass, without changes in the tests of Mistral apart from the new names.
- [x] **Step 5:** Commit `refactor(engine): choose the provider of each call`.

---

### Task 4: Claude

**Files:** Create `crates/providers/src/anthropic/{mod,request,decoder,errors}.rs`. Modify `app/src/lib.rs`. Create `crates/store/src/migrations/009_claude.sql`, which lets its models be chosen.

**Interfaces — consumes:** Task 3, `fixtures/anthropic/`. **Produces:** `pub struct Anthropic; impl Anthropic { pub fn new(exit: Arc<Exit>) -> Self }`, with id `anthropic` and format `anthropic.messages.v1`.

**Request:** `POST https://api.anthropic.com/v1/messages`, header `anthropic-version: 2026-10-21`.

```json
{
  "model": "claude-opus-5-6", "max_tokens": 32768, "stream": true,
  "system": [{ "type": "text", "text": "...", "cache_control": { "type": "ephemeral" } }],
  "cache_control": { "type": "ephemeral" },
  "thinking": { "type": "adaptive", "display": "summarized" },
  "output_config": { "effort": "medium" },
  "messages": []
}
```

- No `temperature`, `top_p` or `top_k`: this version refuses them.
- The first mark keeps the instructions for all the conversations of the project; the second one, the conversation. They last 5 minutes. One hour costs 2 times the input to write, instead of 1.25.
- With `same_start: false`, the `thinking` and `redacted_thinking` blocks of the record are left out and its text stays.
- `thinking` blocks go back exactly as they came, also with an empty text. The record accepts only `text`, `thinking` and `redacted_thinking`.

| Event | Ours |
|---|---|
| `content_block_start`, `_delta`, `_stop` | Part, by its type. `signature_delta` goes only to the record |
| `message_start`, `message_delta` | `Usage`. The counts are totals, so the last one wins |
| `message_stop` | `Finished` |
| `ping`, or a new one | Nothing |
| `error` | The kind of its `type`. It may have cost money |

| `stop_reason` | Ours |
|---|---|
| `end_turn`, `stop_sequence` | `Completed` |
| `max_tokens` | `MaxOutput` |
| `model_context_window_exceeded` | `ContextFull` |
| `refusal` | `Refused`. The category goes to `original`, never the explanation |
| `tool_use` | `ToolCalls` |
| Any other | `Other` |

| Error | Ours |
|---|---|
| 401, 403 | `Auth` |
| 402, or `enforced_spend_limit_reached` in `error.details.error_code` | `Billing` |
| 413, or the 400 of a long input found in Task 1 | `ContextTooLong` |
| 429 | `RateLimit`, with `retry-after` |
| 500, 504, 529 | `Overloaded` |
| The other 4xx | `InvalidRequest` |

- [x] **Step 1: Write the failing tests**

```rust
the_body_has_only_what_it_needs()               // the JSON above, exactly
the_same_history_gives_the_same_bytes()
any_split_gives_the_same_events()               // each recording, cut at each byte
reasoning_goes_back_as_it_came()                // signature included, and an empty text
old_reasoning_is_left_out()                     // same_start false, then true
an_altered_record_is_refused()                  // role user, tool_use, an unknown field
usage_adds_up()                                 // input, read and written, without counting twice
a_refusal_is_not_a_success_with_text()          // before the first word, and in the middle
an_error_in_the_middle_keeps_the_text()
each_error_has_its_kind()                       // the tables above
no_error_contains_the_text_of_the_provider()
the_key_only_goes_to_anthropic()
```

- [x] **Step 2:** `cargo test -p providers anthropic`. Expected: they do not compile.
- [x] **Step 3:** Implement.
- [x] **Step 4:** `cargo test -p providers`. Expected: all pass.
- [ ] **Step 5 (not done, see the change of 2027-01-01):** With the key, by hand: three turns, change of instructions, two more turns. Expected: no error 400, and cached tokens from the second turn on once the conversation passes 512 tokens. Write the result in the ADR.
- [x] **Step 6:** Commit `feat(providers): call Claude`.

---

### Task 5: OpenAI

**Files:** Create `crates/providers/src/openai/{mod,request,decoder,errors}.rs`. Modify `app/src/lib.rs`. Create `crates/store/src/migrations/010_openai.sql`, which lets its models be chosen.

**Interfaces — consumes:** Task 3, `fixtures/openai/`. **Produces:** `pub struct OpenAi`, with id `openai` and format `openai.responses.v1`.

**Request:** `POST https://api.openai.com/v1/responses` with `model`, `instructions`, `input`, `stream: true`, `store: false`, `max_output_tokens`, `reasoning: { effort, summary: "auto" }` and `service_tier: "default"`, so that the price is the one we calculate. Never `previous_response_id`.

- The record is the list of `output` items as `response.output_item.done` gives them. The one of `.added` can be incomplete. Every item returns in its order, with `encrypted_content` and `phase`. It accepts only `message` of the assistant and `reasoning`.
- With `same_start: false`, the `reasoning` items are left out, and the messages lose their `id`: with it, OpenAI asks for the reasoning that came before.
- New tokens are `input_tokens` less the cached and the written ones. If it does not say how many were written, all the new ones count as written, which is the dearer.

| Event | Ours |
|---|---|
| `response.output_text.delta`, `response.reasoning_summary_text.delta`, `response.refusal.delta` | Text, reasoning and refusal |
| `response.completed` | `Completed`, or `Refused` if there is a refusal |
| `response.incomplete` | `max_output_tokens` → `MaxOutput`; `content_filter` → `Refused`; any other → `Other` |
| `response.failed`, `error` | The kind of its `code`. It may have cost money |

`insufficient_quota`, `credit_balance_exhausted` and the codes of a limit of spending or use are `Billing`, although they come as a 429. The codes that end in `_policy_violation` are `ContentPolicy`. `context_length_exceeded` is `ContextTooLong`.

- [x] **Step 1: Write the failing tests:** the ones of Task 4 with this format, and:

```rust
it_asks_not_to_store()                          // also in a retry
written_tokens_are_not_counted_twice()
a_stream_without_its_last_event_is_an_error()
an_account_without_money_does_not_retry()
```

- [x] **Step 2:** `cargo test -p providers openai`. Expected: they do not compile.
- [x] **Step 3:** Implement.
- [x] **Step 4:** `cargo test -p providers`. Expected: all pass.
- [ ] **Step 5 (not done, see the change of 2027-01-01):** With the key, by hand: the same conversation as in Task 4. Write the result in the ADR.
- [x] **Step 6:** Commit `feat(providers): call OpenAI`.

---

### Task 6: Gemini

**Files:** Create `crates/providers/src/gemini/{mod,request,decoder,errors}.rs`. Modify `app/src/lib.rs`. Create `crates/store/src/migrations/011_gemini.sql`, which lets its models be chosen.

**Interfaces — consumes:** Task 3, `fixtures/gemini/` and the answers of Task 1. **Produces:** `pub struct Gemini`, with id `gemini` and format `gemini.interactions.v1`.

**Request:** `POST https://generativelanguage.googleapis.com/v1beta/interactions` with `model`, `system_instruction`, `input`, `stream: true`, `store: false` and `generation_config: { thinking_level, thinking_summaries: "auto", max_output_tokens }`. The key goes in its header, never in the address. Never `previous_interaction_id`.

- `input` is a list of steps: `user_input`, and the steps of each reply as they came, `thought` included. Google requires all of them back, also after a change of Gemini model. So this adapter ignores `same_start`, unless Task 1 shows an error.
- A reply of another provider goes as a `model_output` step with text. Not checked with the real service.
- `output` of our usage is `total_output_tokens` plus `total_thought_tokens`: Google counts them apart and charges both. The new tokens are `total_input_tokens` less `total_cached_tokens`. The new ones count as written. Before 2027-01-12 both have the same price.
- `requires_action` is `ToolCalls`. `incomplete` is `MaxOutput`, as its reference says, `failed` is an error, and any other is `Other`.

- [x] **Step 1: Write the failing tests:** the ones of Task 4 with this format, except `old_reasoning_is_left_out`, and:

```rust
it_asks_not_to_store()
thoughts_are_charged_as_output()
a_thought_without_summary_goes_back_with_its_signature()
the_key_is_not_in_the_address()
a_reply_of_another_provider_is_accepted()       // the form chosen in Task 1
```

- [x] **Step 2:** `cargo test -p providers gemini`. Expected: they do not compile.
- [x] **Step 3:** Implement.
- [x] **Step 4:** `cargo test -p providers`. Expected: all pass.
- [ ] **Step 5 (not done, see the change of 2027-01-01):** With the key, by hand: the same conversation as in Task 4. Write the result in the ADR.
- [x] **Step 6:** Commit `feat(providers): call Gemini`.

---

### Task 7: Local models

**Files:** Create `crates/security/src/network/local.rs`, `crates/providers/src/{lines.rs,ollama/}`. Modify `crates/security/src/network/{mod,exit}.rs`, `crates/store/src/catalog.rs`, `app/src/lib.rs`.

**Interfaces — produces:**

```rust
// security: the address is not an argument
pub enum LocalPath { Chat, Tags, Show }          // /api/chat, /api/tags, /api/show
impl Exit { pub async fn send_local(&self, path: LocalPath, body: Vec<u8>) -> Result<Response, NetworkError> }
// providers
pub struct Installed { pub name: String, pub largest_context: u32 }
impl Ollama {
    pub async fn installed(&self) -> Result<Vec<Installed>, CallError>
    pub async fn check(&self, name: &str) -> Result<Installed, CallError>
}
// store
pub async fn save_local_model(&self, name: &str, context: u32) -> Result<Model, StoreError>
pub async fn disable_local_model(&self, id: Id) -> Result<bool, StoreError>   // false if it was not there
```

**Rules:**

- The address is always `http://127.0.0.1:11434`, written in the code. It has its own connections, without a key, a proxy or redirects. A tool still cannot reach this computer.
- It waits 2 seconds to connect and up to 10 minutes without receiving anything, because loading a model takes time.
- A model with `remote_host` or `remote_model` is not shown and cannot be saved. Neither can a name with the tag `cloud` or one that ends in `-cloud`: Ollama sends it to its cloud without looking at what is installed. It is checked again before each call.
- The user chooses which installed models to use, and their context: 8,192, 16,384 (the default), 32,768, 65,536 or 131,072 tokens, never above the largest of the model. More context needs more memory.
- Request: `model`, `messages`, `stream: true`, `truncate: false`, `shift: false`, `options: { num_ctx, num_predict }`. `num_predict` is a quarter of the context. The size is checked before the call, so Ollama never has to cut the conversation. If it still does not fit, those two fields make it an error (a 400 that says `context length`) instead of a silent cut. Checked with Ollama 0.40.26 on 2026-12-31.
- Its replay record is only the visible text, with the format `ollama.chat.v1`.
- `done_reason`: `stop` → `Completed`, `length` → `MaxOutput`, any other → `Other`. A line with `error` is `Overloaded`. A 404 is `InvalidRequest`.
- Its cost is zero, with a price of zero in the catalog. The limit of calls per turn still counts.

- [x] **Step 1: Write the failing tests**

```rust
only_these_three_paths_exist()
a_tool_still_cannot_reach_this_computer()       // 127.0.0.1, localhost, ::1 and port 11434
a_redirect_is_not_followed()
no_key_goes_to_the_local_server()
a_model_in_the_cloud_is_refused()               // in the list, when saving, and if it changes later
ollama_closed_is_known_in_seconds()             // under 3 s, kind Network
any_split_gives_the_same_events()
a_line_without_end_is_cut()                     // 1 MB, as in the events of the others
the_context_is_always_sent()
a_long_conversation_is_refused_before_the_call()
a_local_call_costs_nothing_and_counts()
```

- [x] **Step 2:** `cargo test -p security -p providers -p store`. Expected: they do not compile.
- [x] **Step 3:** Implement.
- [x] **Step 4:** `cargo test -p security -p providers -p store`. Expected: all pass, and the earlier network attacks too.
- [x] **Step 5:** Commit `feat(providers): use local models with Ollama`.

---

### Task 8: Providers allowed in each project

**Files:** Create `crates/store/src/{allowed.rs,migrations/008_allowed.sql}`. Modify `crates/store/src/{calls.rs,projects.rs}`, `crates/engine/src/{lib.rs,turn.rs,updates.rs}`, `app/src/backups/mod.rs`.

**Migration 008** (moved here from 007, so that each table arrives with the code that uses it):

- `providers`: `default_allowed`, 1 only for `mistral`.
- `project_providers (project_id, provider_id)`, with Mistral for every existing project.
- `fallback_model_id` in `projects`, empty.
- `fallback_from` in `model_calls`: the model that should have answered, or empty.
- The models of a provider stay with `enabled` = 0 until its adapter is ready. The task of the adapter turns them on in its own migration.

**Interfaces — produces:**

```rust
pub struct ProjectProviders { pub project_id: Id, pub allowed: Vec<String>, pub fallback: Option<Id>, pub version: u32 }
impl Store {
    pub async fn project_providers(&self, project_id: Id) -> Result<ProjectProviders, ProjectError>
    pub async fn save_project_providers(&self, new: ProjectProviders) -> Result<ProjectProviders, ProjectError>
    pub async fn default_providers(&self) -> Result<Vec<String>, StoreError>      // for new projects
    pub async fn save_default_providers(&self, allowed: Vec<String>) -> Result<(), StoreError>
    pub async fn start_call(&self, turn_id: Id, highest: Micros, setup: Setup,
                            fallback_from: Option<Id>, now: Millis) -> Result<Call, StartError>
}
pub enum StartError { Budget(BudgetError), NotAllowed }     // BudgetError already has Store
// ProjectError gains: FallbackNotAllowed. SendError and Refusal gain: ProviderNotAllowed
```

**Rules:**

- `start_call` checks the provider in the same transaction that records the call. Without its row in `project_providers`, there is no call.
- `send` checks it before, so the text stays in the box. A waiting message is checked before its turn starts and becomes `held`, like one that does not fit.
- A new project starts with the providers marked `default_allowed`: only Mistral, until the user changes it in the protected window.
- `version` is the one of the project, so a rename and this change cannot overwrite each other.
- Restoring a copy could bring back a provider that the user had taken out. So each project keeps from the copy only what it allows now, or what the default list of now allows if the project no longer exists. The default list stays as it is now, and the fallbacks are cleared. The question of the restore says it.
- Saving a key allows nothing by itself. Taking a provider out does not cut a reply that is being written.
- The change is only in the protected window, and goes to the audit log with the names of the providers.

- [x] **Step 1: Write the failing tests**

```rust
a_provider_that_is_not_allowed_gets_nothing()   // the simulated provider receives no call
taking_it_out_between_two_retries_stops_them()
each_project_has_its_own_list()
a_new_project_starts_with_the_default_ones()
existing_projects_only_have_mistral()
a_restored_copy_allows_nothing_more()           // in app/src/backups
the_fallback_must_be_allowed()                  // when saving, and when its provider is taken out
the_change_is_in_the_audit()
```

- [x] **Step 2:** `cargo test -p store -p engine -p vibeharness`. Expected: they do not compile.
- [x] **Step 3:** Implement. Taking out the provider of the fallback also clears the fallback.
- [x] **Step 4:** `cargo test -p store -p engine -p vibeharness`. Expected: all pass.
- [x] **Step 5:** Commit `feat(store): choose the providers of each project`.

---

### Task 9: Retries and fallback

**Files:** Create `crates/engine/src/health.rs`. Modify `crates/engine/src/{turn.rs,updates.rs,history.rs}`.

**Interfaces — consumes:** Tasks 3 and 8. **Produces:**

```rust
pub struct Health;                                             // in memory, by provider
impl Health {
    pub fn failed(&self, provider: &str, kind: ErrorKind)
    pub fn worked(&self, provider: &str)
    pub fn is_down(&self, provider: &str) -> bool              // 5 failures in a row, for 60 s
}
// Update gains: FallbackStarted { instance_id, turn_id, from: Id, to: Id, kind: ErrorKind }
```

**What happens when a call fails without any text:**

| Kind | What happens |
|---|---|
| `RateLimit`, `Overloaded`, `Timeout`, `Network` | Up to 3 calls, as now. Then the fallback, if there is one |
| The same, and the provider is down | No more automatic retries: the fallback, or the error. A message of the user always tries |
| `InvalidRequest`, not charged, and records were sent | Once more with every reply as plain text. It helps if a record is no longer valid |
| `Auth`, `Billing`, `ContextTooLong`, `ContentPolicy`, or a refusal | Nothing automatic. The user is told |

- Only `Overloaded`, `Timeout` and `Network` count for `Health`.
- The fallback happens once per turn, with the model of the project, if its provider is still allowed, the conversation fits in it and the limits accept its price. It is a new call with its own retries.
- The fallback never changes the model of the conversation: the next message tries the first one again. The reply says who wrote it and why.
- If the fallback fails too, the screen explains the error of the first model. `StoredCall.fallback_from` says which calls are of a fallback.
- If some text arrived, there is no retry and no fallback: the text is kept, as now.
- All the calls count for the limit of 25 per turn.

- [x] **Step 1: Write the failing tests**, with two simulated providers and the paused clock:

```rust
without_a_fallback_nothing_changes()
the_fallback_answers_after_the_retries()
the_fallback_is_used_once()                     // it fails too → the turn fails; both errors are saved
a_refusal_never_changes_the_provider()          // nor Auth, Billing or ContentPolicy
the_fallback_obeys_the_project()
the_fallback_obeys_the_limits()
a_fallback_where_it_does_not_fit_is_not_used()
the_conversation_keeps_its_model()
five_failures_skip_the_retries_for_a_minute()   // and one that works clears it
a_message_of_the_user_always_tries()
an_invalid_record_does_not_block_the_conversation()    // one more call, with text only
stop_also_stops_the_fallback()
text_that_arrived_is_never_replaced()
```

- [x] **Step 2:** `cargo test -p engine`. Expected: they do not compile.
- [x] **Step 3:** Implement.
- [x] **Step 4:** `cargo test -p engine`. Expected: all pass.
- [x] **Step 5:** Commit `feat(engine): use another model if one is down`.

---

### Task 10: Statistics

**Files:** Create `crates/store/src/stats.rs`. Modify `crates/store/src/lib.rs`.

**Interfaces — produces:**

```rust
pub struct StatsFilter { pub project_id: Option<Id>, pub from: String, pub to: String }   // days, both included
pub struct ModelStats {
    pub model_id: Id, pub calls: u64, pub errors: u64, pub usage: Usage,
    pub cost: Micros, pub has_maximum: bool,          // some cost is not exact
    pub first_token: Option<Times>, pub speed: Option<u32>,   // tokens per second
}
pub struct Times { pub median: u32, pub slow: u32 }   // milliseconds; 95th percentile
pub struct DayCost { pub day: String, pub model_id: Id, pub cost: Micros }
impl Store {
    pub async fn stats(&self, filter: StatsFilter) -> Result<Vec<ModelStats>, StoreError>
    pub async fn daily_cost(&self, filter: StatsFilter) -> Result<Vec<DayCost>, StoreError>
}
```

- The totals add `model_calls` and `usage_history`, so deleting a conversation does not change what was spent. The times come only from the calls that still exist. `has_maximum` comes from both.
- Stopped calls count, but not as errors. Speed is the output after the first token divided by its time, only for complete calls.
- No project means all of them. This is the only query that crosses projects, and it returns numbers, never texts.
- The day is the one that the limits already use.

- [x] **Step 1: Write the failing tests**

```rust
adds_calls_by_model()                           // by hand, with 3 models and 2 days
a_deleted_conversation_still_counts_once()
a_deleted_unknown_cost_is_still_marked()
the_first_day_and_the_last_are_included()
a_project_only_sees_its_own()
an_unknown_cost_is_marked()
median_and_slow_with_few_calls()                // 0, 1, 2 and 20 calls
the_same_total_as_the_spending_of_the_day()
```

- [x] **Step 2:** `cargo test -p store`. Expected: they do not compile.
- [x] **Step 3:** Implement.
- [x] **Step 4:** A year of invented data, 100,000 calls. Expected: under 200 ms. Result on 2026-12-31, on 4 cores of a server: 105 ms for `stats` and 65 ms for `daily_cost`. Repeat it with `cargo test --release -p store --test stats -- --ignored --nocapture`.
- [x] **Step 5:** Commit `feat(store): compare cost and speed of the models`.

---

### Task 11: Commands

**Files:** Create `app/src/{allowed.rs,stats.rs}`. Modify `app/src/{chat.rs,protected.rs,links.rs,lib.rs}`, `app/build.rs`, `app/capabilities/{main,protected}.json`, `scripts/attack-app.mjs`, `ui/src/app/generated/`.

| Window | New commands |
|---|---|
| Main | `stats_query` |
| Protected | `project_providers_get`, `project_providers_save`, `default_providers_get`, `default_providers_save`, `local_models_list`, `local_models_save`, `local_models_remove` |

- `models_list` takes the project and also gives the provider, the price of today and whether it can be used: `ready`, `no_key` or `not_allowed`. It never says anything else about the key.
- `messages_list` also gives, for each reply, the model that should have answered, if it was another one.
- `privacy_panel_open` takes the name of a provider. The addresses are fixed in the core: `admin.mistral.ai`, `platform.claude.com`, `platform.openai.com` and `aistudio.google.com`.
- New errors: `provider_not_allowed`, `local_server_closed`, `local_model_in_cloud`.
- `local_models_list` also works with Ollama closed: it says so and gives only the saved ones.
- Done in two parts: first all but the local models, whose commands come after Task 7. The attack kit tries every command of the protected window from the main one, so it includes them.

- [x] **Step 1: Write the failing tests:** each command with a right input, an unknown name and an old version; the list of commands of each window is exactly the expected one; a message to a provider that is not allowed gives `provider_not_allowed` and saves nothing; no answer has a key or a text of the provider.
- [x] **Step 2:** `cargo test -p vibeharness`. Expected: they fail with an unknown command.
- [x] **Step 3:** Implement, and generate the TypeScript types.
- [x] **Step 4:** Add to the attack kit, from the main window: allowing a provider, changing the fallback, adding a local model, sending to a model of a provider that is not allowed, and reaching `127.0.0.1:11434`.
- [x] **Step 5:** `cargo test --workspace`, and the Installer job. Expected: all pass and all the attacks fail.
- [x] **Step 6:** Commit `feat(app): add the commands of providers`.

---

### Task 12: Providers on screen

**Files:** Create `ui/src/app/chat/model-picker/`, `ui/src/app/protected/providers/`. Modify `ui/src/app/protected/keys/`, `ui/src/app/chat/{chat.component.*,turn/,waiting/}`.

- The list of models replaces the one of milestone 3, next to the box, and is grouped by provider, with the price of each. The ones that cannot be used are at the end, with the reason and a button: *Añadir clave* or *Permitir en este proyecto*, which open the protected window.
- The first time that a conversation goes to a new provider, a line above the box says it before sending: *"Claude recibirá toda esta conversación"*. It does not ask for a click.
- A reply of the fallback says *"Respondió Mistral Large 4 porque Claude Opus 5.6 no estaba disponible"*.
- Protected window, *Proveedores*: for each project, which providers can be used and the fallback model, *Ninguno* at the start. Also the ones of new projects. The local models with their context come with Task 7.
- After saving a key, the window offers to allow that provider, project by project, with none marked.
- Each key has its notice:

| Provider | What it says, checked on 2026-12-28 |
|---|---|
| Claude | La API se paga aparte de tu suscripción a Claude. Anthropic no entrena con estos datos sin tu permiso. Con Opus 5.6 los guarda 30 días [1] |
| OpenAI | Se paga aparte de ChatGPT. No entrena con estos datos por defecto. Puede guardarlos hasta 30 días para vigilar abusos [5] |
| Gemini | Usa un proyecto con facturación. En el nivel gratuito, Google puede usar tus mensajes para mejorar sus productos [8] |

- [x] **Step 1: Write the failing tests** for each point above, and: a model that stops being allowed while the list is open cannot be sent; the text stays in the box after `provider_not_allowed`; the notice of a new provider is not repeated in the same conversation; everything works with the keyboard; no accessibility violation of axe.
- [x] **Step 2:** `npm test`. Expected: the new ones fail.
- [x] **Step 3:** Implement with Bootstrap and the current tokens.
- [x] **Step 4:** `npm test`, `npm run lint` and screenshots at 1100 and 700 pixels. Expected: all pass.
- [x] **Step 5:** Commit `feat(ui): choose among all the providers`.

---

### Task 13: Statistics on screen

**Files:** Create `ui/src/app/stats/`. Modify `ui/src/app/chat/chat.component.*`.

- Filters: 7, 30 or 90 days, and one project or all of them.
- Above, what was spent and the number of calls. Below, a bar for each day, divided by provider, and a table with one row per model: calls, errors, tokens, cached part, cost, time to the first word and speed. Each column can be sorted.
- A cost that is not exact has *"como máximo"*. What is not known is a dash, never a zero. Local models say *Gratis*.
- The colors are never the only sign, and the bars have the same data in a table for screen readers.
- A line explains that speed also depends on the length of each question, so it is not a test of quality.

- [x] **Step 1: Write the failing tests** for each point above, and: without data it says so; a late answer of an earlier filter is ignored; amounts under one cent are not shown as zero; no accessibility violation of axe.
- [x] **Step 2:** `npm test`. Expected: the new ones fail.
- [x] **Step 3:** Implement.
- [x] **Step 4:** `npm test`, `npm run lint` and screenshots. The app only has light colors. Expected: all pass.
- [x] **Step 5:** Commit `feat(ui): show the statistics`.

---

### Task 14: Real app, review and demo

**Files:** Modify `scripts/{chat-app,daily-app}.mjs`, `scripts/test-installer.ps1`, `docs/security/coverage.md`, `docs/architecture/*.md`, `docs/plan/{roadmap,milestone-4}.md`, `README.md`.

- [ ] **Step 1:** Test in the installed demo, with one simulated model per format: a conversation goes through the five providers and returns to the first one, with new instructions in the middle. Each simulated model checks the history that it receives. Closing the window only hides it: the test ends the app from the menu of the icon next to the clock.
- [ ] **Step 2:** In the same test: one provider fails and the fallback answers; a provider is taken out of the project and nothing more reaches it.
- [ ] **Step 3:** Install the version of milestone 3, write, and install this one over it. Expected: every conversation is there and only Mistral is allowed.
- [ ] **Step 4:** Fresh review of the whole milestone, and one round of fixes, each with its test.
- [ ] **Step 5:** Update the threat model, the format, the contract and the schema with what was built. In `coverage.md`, fill the rows I6 and D3, and add one row for each new threat of this plan.
- [ ] **Step 6:** Demo to the user on their computer, with their real keys: one conversation through every provider, and its cost compared with the panel of each one.

## Test Strategy

| Level | What | Where | Cost |
|---|---|---|---|
| Rules | Prices, long requests, history, health of each provider | `domain`, `engine` | Free, milliseconds |
| Format | Recorded replies, cut at each byte, and exact bodies | `providers` | Free, seconds |
| Pieces together | Allowed providers, fallback, statistics, with real files | `store`, `engine` | Free |
| Network | The local exit and the attacks against it | `security` | Free |
| Screen | Behavior, keyboard and accessibility | `ui` | Free |
| Real app | All formats, update from milestone 3, attacks | Installer job | Free |
| Real services | Task 1 and one conversation per adapter, by hand | Scripts | Under 1 USD in total |

**What this does not cover:** a change that a provider makes after the recordings. The scripts are run again when one starts to fail, and before version 1. Ollama with the graphics card of the user is only seen in the demo.

## Threats in This Milestone

| Threat | What changes |
|---|---|
| I6, data goes to an unwanted provider | Completed: allowed per project, only from the protected window, and checked in the transaction that records the call |
| D3, a provider fails | Completed: retries with a limit, a pause after 5 failures, and an optional fallback inside the allowed list |
| S3, a false server receives the messages | The cloud ones keep TLS and the key tied to its host. **New, accepted:** a program of this computer that takes the port of Ollama first could read the conversations sent to a local model. It never gets a key, and a program like that can already read the files of the user |
| **New:** a restored copy allows again a provider that the user had taken out | A restore never allows more than what was allowed before it |
| I4, a tool reaches internal services | The way to Ollama is not an address that a tool can ask for, and only has three paths |
| **New:** a "local" model that runs in the cloud | Refused in the list, when saving and before each turn |
| **New:** a changed replay record gives orders or breaks the conversation | Only known blocks of the assistant are accepted; without them, the conversation goes on with its text |
| **New:** the fallback spends more than expected | Off by default; its price goes through the same limits |
| I3, a key leaks | The key of Gemini goes in a header, never in the address, which could end in a log |

## Done when

- [ ] One conversation goes through Claude, OpenAI, Gemini, Mistral and a local model, and keeps its history.
- [ ] Changing the instructions never breaks a conversation, with any provider.
- [ ] A provider that is not allowed in the project receives nothing, also as a fallback.
- [ ] The cost that the app shows matches the panel of each provider, with less than 1% of difference.
- [ ] CI passes with 80% of lines or more, and all the attacks fail.
- [ ] Demo to the user, who approves before milestone 5.

If the user does not want one of the keys, that provider stays out of the first and fourth points, and its adapter is not finished without a real test.

**Order:** 1 → 2 → 3 (Task 1 needs the keys; without them, 2 and 3 go first), then 4, 5, 6 and 7 in any order, then 8 → 9 → 10 → 11 → 12 → 13 → 14. Claude goes first, because the user asked for it. A missing key delays only its own adapter.

## What the user decides

1. **Which keys to get.** Claude needs a key of the Anthropic API, **paid apart from the subscription**. OpenAI is also apart from ChatGPT, and Gemini needs a project with billing. *Recommended:* start with Claude, with a small amount of credit and a monthly limit in its panel, and add the others later.
2. **Each project allows its own providers,** and only Mistral at the start. A new key does not open the earlier conversations to its provider. *Recommended.*
3. **Fallback off at the start.** If it is turned on, the whole conversation goes to another provider when the first one fails. *Recommended:* off, and turn it on only in the projects where that is fine.
4. **Local models with Ollama now, other compatible servers later.** The roadmap has both in this milestone. The second needs any address, typed by hand, with its own prices and sizes. *Recommended:* wait until one is needed.
5. **When Claude refuses a message, the app says so and stops.** Anthropic can answer with another Claude model instead. *Recommended:* no, because the reply would be from a model that the user did not choose.

## Sources

Read on 2026-12-28. Some pages of OpenAI, Google and Ollama were saved copies from October to December, so Task 1 checks them again.

1. Anthropic: [models](https://platform.claude.com/docs/en/about-claude/models/overview), [prices](https://platform.claude.com/docs/en/about-claude/pricing), [data retention](https://platform.claude.com/docs/en/manage-claude/api-and-data-retention)
2. Anthropic: [streaming](https://platform.claude.com/docs/en/build-with-claude/streaming), [stop reasons](https://platform.claude.com/docs/en/build-with-claude/handling-stop-reasons), [errors](https://platform.claude.com/docs/en/api/errors), [versions](https://platform.claude.com/docs/en/api/versioning), [prompt caching](https://platform.claude.com/docs/en/build-with-claude/prompt-caching)
3. Anthropic: [preserved thinking, prefix checks](https://platform.claude.com/docs/en/build-with-claude/preserved-thinking/prefix-checks)
4. OpenAI: [models](https://developers.openai.com/api/docs/models), [prices](https://developers.openai.com/api/docs/pricing), [streaming events](https://developers.openai.com/api/reference/resources/responses/streaming-events/), [prompt caching](https://developers.openai.com/api/docs/guides/prompt-caching)
5. OpenAI: [reasoning](https://developers.openai.com/api/docs/guides/reasoning), [data controls](https://developers.openai.com/api/docs/guides/your-data)
6. Google: [Interactions API](https://ai.google.dev/gemini-api/docs/interactions-overview), [streaming](https://aistudio.google.com/docs/streaming), [thinking](https://aistudio.google.com/docs/thinking)
7. Google: [prices](https://aistudio.google.com/docs/pricing), [caching](https://aistudio.google.com/docs/caching), [Carbon](https://aistudio.google.com/docs/whats-new-gemini-4-carbon), [Hydrogen](https://aistudio.google.com/docs/whats-new-gemini-4-hydrogen)
8. Google: [prices, use of the data by tier](https://aistudio.google.com/docs/pricing), [logs policy](https://ai.google.dev/gemini-api/docs/logs-policy)
9. Ollama: [chat](https://docs.ollama.com/api/chat), [OpenAI compatibility](https://docs.ollama.com/api/openai-compatibility), [context length](https://docs.ollama.com/context-length)
10. Ollama: [list of models](https://docs.ollama.com/api/tags), [cloud and privacy](https://docs.ollama.com/faq)
11. Ollama, reported by a user: [`num_ctx` is ignored](https://github.com/ollama/ollama/issues/16814)
