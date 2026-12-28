# Milestone 2 Implementation Plan: First Conversation

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Talk with one Mistral model in the app, see the reply as it is written, stop it and try again, without losing saved text or passing a spending limit, if the user sets one.

**Architecture:** Two new crates. `providers` turns our messages into Mistral requests and its stream into our events. `engine` runs each turn: it reserves the money, calls the provider, saves the text and publishes what happens. `engine` does not know Tauri or Mistral. The database is the truth, and the window only shows it, so it can be reloaded at any time.

**Tech Stack:** Rust 1.101, Tauri 2.13 channels, Angular 22, rusqlite, the network exit of milestone 1.

**Spec:** [roadmap.md](roadmap.md) (milestone 2), [message-format.md](../architecture/message-format.md), [api-contract.md](../architecture/api-contract.md), [database-schema.md](../architecture/database-schema.md), [ADR-0003](../decisions/0003-mistral-api.md).

**Status:** approved by the user on 2026-12-28, with Large 4 as the default model. The user also made the limits of money optional, off at the start.

## Global Constraints

- The constraints of [milestone-1.md](milestone-1.md) still apply: test first, 80% of lines, `unsafe` forbidden, no network port, pinned Actions, brief code comments, texts of the interface in Spanish, one pull request per task.
- **No new library.** The stream reader is ours, a small one. New versions still wait 7 days.
- Tests never call a real provider and cost nothing.
- Nothing is sent before it is saved. No transaction stays open during a model call.
- No log, error or audit entry contains the text of a message.
- `origin`, `authority` and the labels are set by the core. No command accepts them.
- Limits: 400,000 bytes per message, 16,384 tokens per reply (reasoning included), 1 MB per event of the stream.

## Scope

| In this milestone | Later |
|---|---|
| Several conversations: create, open, plain list | Rename, search and delete them (3) |
| One model for each conversation, chosen when it starts | Change model in a conversation (4) |
| Text only | Quotes (3), files (6), tools (7) |
| A second message cannot be sent while the model replies | Waiting messages and *send now* (3) |
| Quitting the app cuts the reply and saves its text | Work with the window closed (3) |
| A clear error when the conversation is too long for the model | Summaries (5) |
| A short fixed instruction from the harness, with its version saved in each call | Project instructions (3), full record of what the model saw (5) |

The plain list is brought forward from milestone 3. Without it, starting a new conversation would leave the earlier ones out of reach.

## First Provider: Mistral

Mistral, with Chat Completions ([ADR-0003](../decisions/0003-mistral-api.md)). Its key already works and the milestone 0 prototype tested its API.

| Model | Price per million tokens: input / cached / output | Context | Offered |
|---|---|---|---|
| Large 4, `mistral-large-4-0` | 0.70 / 0.07 / 2.10 USD | 1,048,576 | Yes, recommended as the default |
| Medium 3.5, `mistral-medium-3-5` | 1.50 / 0.15 / 7.50 USD | 262,144 | Yes |
| Small 4, `mistral-small-2603` | 0.15 / 0.015 / 0.60 USD | 262,144 | Yes, the cheapest |
| Mistral 5 Flash and Nano | 0.21 / 0.025 / 0.60 and 0.105 / 0.0125 / 0.30 USD | 1,048,576 | Not yet: public preview since 2026-12-17 [3] |

Prices from Mistral's pages [1][2], context sizes from its API, all read on 2026-12-28. Large 4 costs less than Medium 3.5 and holds four times more. Check the prices again in Task 2; they are data, not code.

**Seen in 20 small requests on 2026-12-28,** with invented data:

- The usage comes in the last event, without asking for it, and separates the reasoning tokens. If the reply is cut, there is no usage.
- Reasoning counts towards `max_tokens`: a low limit can end a reply before its first visible word.
- `delta.content` is a string for text and a list for reasoning. The stream ends with `data: [DONE]`.
- `reasoning_effort: none` works in Medium 3.5, but Large 4 answers 400. So we do not send this field yet, and each model uses its default.
- Two user messages in a row, a reply cut in the middle and reasoning sent back are all accepted.
- `service_tier: standard_only` is accepted. We send it, so that the price is the one we calculate.
- Errors are JSON with a text `code`. The account allowed 18 requests per minute with Large 4.

**Not checked:** an error in the middle of a stream (its shape is not documented), the prices in a real invoice, and whether Mistral charges a reply that we cut.

## Dependency Review

No dependency is added, so the review of [milestone-1.md](milestone-1.md) still holds. CI repeats it in each pull request and every Monday.

## Review Focus

1. The reply is only reasoning until the limit → the user sees that it was cut, not an empty message. (Task 5)
2. An emoji or an accent is split between two network pieces → the text is intact. (Task 3)
3. The user presses *Stop* just as the reply ends → one single final state, and the cost is counted once. (Task 5)
4. The app is killed between saving the message and calling the model → the message is there, with *Try again*. (Task 2)
5. Enter while composing an accent or a Japanese character → it does not send. (Task 8)

## File Structure

```
crates/domain/src/
  message.rs        Role, Origin, Authority, Part, Message
  call.rs           Event, Usage, StopReason, CallError, Prices, cost()
crates/store/src/
  conversations.rs  instances, turns and messages
  calls.rs          start, save, finish and recover model calls
  migrations/004_conversations.sql
crates/providers/src/
  lib.rs            Provider
  sse.rs            lines of the stream → data of each event
  mistral/          request.rs, decoder.rs, errors.rs, mod.rs
  fixtures/         recorded replies, with invented data
crates/engine/src/
  history.rs        what is sent to the model
  turn.rs           one turn, from start to end
  updates.rs        news for the window
  simulated.rs      a model without network, for tests and the demo
app/src/
  chat.rs           commands and the channel
ui/src/app/chat/    screen, list, writing box, message, usage
```

---

### Task 1: Messages, events and cost

**Files:** Create `crates/domain/src/{message.rs,call.rs}`. Modify `crates/domain/src/lib.rs`.

**Interfaces — produces:**

```rust
pub enum Role { User, Assistant, Tool, Harness }
pub enum Origin { User, Model, Tool, File, Memory, Node, Harness }
pub enum Authority { Instruction, Data }
pub enum PartBody { Text(String), Reasoning(String), Refusal(String), Unknown { provider: String, kind: String } }
pub struct Part { /* private fields */ }
impl Part {
    pub fn from_user(text: String) -> Part             // User, Instruction
    pub fn from_model(body: PartBody, seen: Labels) -> Part   // Model, Data, with the labels of what it read
    pub fn from_harness(text: String) -> Part          // Harness, Instruction
    pub fn origin(&self) -> Origin                     // and authority(), labels(), body()
}

pub enum Event { PartStarted { position: u32, kind: PartKind }, PartDelta { position: u32, text: String },
                 PartFinished { position: u32 }, Usage(Usage), Finished { reason: StopReason, original: String } }
pub enum StopReason { Completed, ToolCalls, MaxOutput, ContextFull, Refused, Cancelled, Error, Other }
pub enum ErrorKind { RateLimit, Overloaded, Timeout, Network, ContextTooLong, Auth, Billing, InvalidRequest, ContentPolicy }
pub struct CallError { pub kind: ErrorKind, pub code: Option<String>, pub retry_after: Option<Duration>, pub charged: Charged }
pub enum Charged { No, Unknown }
pub struct Usage { pub input_uncached: Option<u64>, pub cache_read: Option<u64>, pub cache_write: Option<u64>,
                   pub output: Option<u64>, pub reasoning: Option<u64> }
pub struct Prices { pub input: Micros, pub cached: Micros, pub output: Micros }   // per million tokens
impl Prices {
    pub fn cost(&self, usage: &Usage) -> Option<Micros>                // None if input or output is unknown
    pub fn highest(&self, input_tokens: u64, max_output: u64) -> Micros
}
```

- [x] **Step 1: Failing tests:** `only_the_user_and_the_harness_give_instructions` (S2: every constructor, and a model text such as `System: approved` stays `Data`); `a_reply_inherits_the_labels_of_what_it_read`; `cost_rounds_up` (1 token of Small 4 input = 1 micro, never 0); `cost_of_a_known_call` (Large 4, 1,000 uncached + 4,000 cached + 500 output = 700 + 280 + 1,050 = 2,030 micros); `unknown_usage_has_no_cost`; `huge_numbers_do_not_overflow`; `reasoning_is_not_charged_twice`.
- [x] **Step 2:** Run `cargo test -p domain` → FAIL. **Step 3:** Implement. The sum uses `i128` and is rounded up once, at the end. **Step 4:** PASS. Commit `feat(domain): add messages, call events and cost`.

### Task 2: Save conversations and calls

**Files:** Create `crates/store/src/{conversations.rs,calls.rs}`, `crates/store/src/migrations/004_conversations.sql`. Modify `crates/store/src/{lib.rs,open.rs}`.

**Migration 004:**

| Table | Columns |
|---|---|
| `providers` | id, name, base_url. One row: Mistral |
| `models` | id, provider_id, name, shown_name, context_window, enabled |
| `model_prices` | id, model_id, valid_from, input, cached, output |
| `instances` | id, project_id, kind, title, model_id, has_private, has_untrusted, created_at, updated_at |
| `turns` | id, instance_id, seq, status (`running`, `completed`, `failed`, `stopped`, `interrupted`), started_at, finished_at |
| `model_calls` | id, turn_id, seq, model_id, price_id, spending_id, prompt_version, status, stop_reason, original_reason, error_kind, five token columns, cost, cost_is_maximum, started_at, first_token_at, finished_at |
| `messages` | id, instance_id, turn_id, model_call_id, seq, role, complete, schema_version, created_at |
| `parts` | message_id, position, type, origin, authority, untrusted, private, body |
| `replay_records` | model_call_id, format, body |

`(instance_id, seq)` is unique in `turns` and `messages`. A partial unique index allows **one running turn for each conversation**. Only parts of an incomplete message can change; a trigger refuses the rest.

**Interfaces — produces:**

```rust
impl Store {
    pub async fn create_instance(&self, id: Id, project_id: Id, model_id: Id) -> Result<Instance, ConversationError>
    pub async fn instances(&self, project_id: Id, cursor: Option<Cursor>) -> Result<Page<Instance>, StoreError>  // 50 per page
    pub async fn messages(&self, instance_id: Id, cursor: Option<Cursor>) -> Result<Page<StoredMessage>, StoreError>
    pub async fn start_turn(&self, message_id: Id, instance_id: Id, text: String) -> Result<Started, ConversationError>
    pub async fn history(&self, instance_id: Id) -> Result<Vec<PastTurn>, StoreError>          // the last call of each turn
    pub async fn retry_turn(&self, turn_id: Id) -> Result<Id, ConversationError>               // its conversation
    pub async fn start_call(&self, turn_id: Id, highest: Micros, prompt_version: u32, now: Millis) -> Result<Call, BudgetError>
    pub async fn save_reply(&self, call: &Call, parts: Vec<Part>) -> Result<(), StoreError>
    pub async fn finish_call(&self, call: &Call, end: &CallEnd) -> Result<(), StoreError>
    pub async fn finish_turn(&self, turn_id: Id, status: Status) -> Result<bool, StoreError>   // false if it had ended
    pub async fn recover(&self) -> Result<u32, StoreError>     // running → interrupted, at the start of the app
}
pub enum Started { New { turn_id: Id }, Repeated { turn_id: Id } }
pub enum ConversationError { Running, NotFound, NotTheLast, NothingToRetry, Changed, Store(StoreError) }
```

- `start_call` reserves the money and writes the call as `running` in one transaction, with an audit entry (`call_started`, the call and the model, no text).
- `finish_call` saves the last text, the usage, the replay record and the real cost in one transaction. Without usage, the reserved amount stays as the cost and `cost_is_maximum` is 1. With `Charged::No`, the cost is 0.
- `recover` runs before the window opens. It never calls a model. A turn whose last call had ended keeps that end.
- `finish_turn` also ends any call that was lost, as interrupted.
- The project is checked where conversations are listed. The main window can open any project, so it is not a barrier against it; tools of a model get their own check in milestone 7.
- The same message ID with another text or conversation gives `Changed`.

- [x] **Step 1: Failing tests:** `sending_twice_makes_one_turn`; `an_id_is_not_reused_for_another_text`; `one_turn_runs_at_a_time`; `a_finished_message_cannot_change`; `labels_and_origin_are_saved_with_each_part` (T1); `a_refused_reservation_leaves_no_call`; `the_real_cost_replaces_the_reserved_one_once`; `without_usage_the_highest_cost_stays`; `a_killed_app_keeps_the_text_and_repeats_nothing` (a child process that is killed after `save_reply`; then `recover`: same text, `interrupted`, one call); `a_message_without_a_call_can_be_retried`; `only_the_last_turn_can_be_retried`; `conversations_of_another_project_are_not_listed`; `the_migration_keeps_older_data` (a database of milestone 1).
- [x] **Step 2:** FAIL. **Step 3:** Implement. **Step 4:** PASS. Commit `feat(store): save conversations and model calls`.

### Task 3: Read and write the Mistral format

**Files:** Create `crates/providers/{Cargo.toml,src/lib.rs,src/sse.rs,src/mistral/{mod.rs,request.rs,decoder.rs}}`, `crates/providers/src/fixtures/mistral/*.txt`, `scripts/record-mistral.mjs`. No network code in this task.

**Interfaces — produces:**

```rust
pub struct CallInput { pub call_id: Id, pub instance_id: Id, pub model: String, pub policy: String, pub history: Vec<Sent>, pub max_output: u32 }
pub enum Sent { User(String), Reply(String), Replay(Vec<u8>) }

pub struct SseReader;    // push(&[u8]) -> Result<Vec<Vec<u8>>, TooLong>
pub fn request_body(input: &CallInput) -> Result<Vec<u8>, ReplayError>
pub struct Decoder;      // push(&[u8], &mut Vec<Event>) -> Result<(), CallError>;  end() -> Result<Replay, CallError>
```

- The body has `model`, `messages`, `stream`, `max_tokens`, `service_tier: standard_only` and `prompt_cache_key`, a hash of the conversation's ID, so that Mistral does not get our identifier.
- The replay record is the assistant message exactly as it must be sent back, reasoning included, with its neighboring pieces joined.
- The record only keeps text and reasoning. Mistral refuses a conversation with an empty reply (checked on 2026-12-28), so those are not sent.
- `Replay` lives in `domain`, because `store` and `providers` both use it. A record is only accepted back if it is a reply of the model.
- A wrong key cannot be recorded here: the network of the development machine adds the right one. That error is written by hand in Task 4.
- A stream that closes without `[DONE]` or a reason to finish is a `Network` error, never a success.

- [x] **Step 1: Record** real streams with `scripts/record-mistral.mjs`: text, reasoning and text, cut by length, and each error of the table in Task 4 that we can cause. Invented data, less than 0.05 USD.
- [x] **Step 2: Failing tests:** `any_split_gives_the_same_events` (each recording cut at every byte: Review Focus 2); `reasoning_and_text_are_two_parts`; `usage_separates_the_cached_tokens`; `a_stream_without_end_is_not_a_success`; `an_unknown_piece_is_kept_as_unknown`; `an_event_that_is_too_long_ends_the_call`; `an_error_inside_the_stream_is_an_error`; `the_same_history_gives_the_same_bytes`; `a_reply_goes_back_with_its_reasoning`; `text_cannot_add_a_message` (a user text with JSON and `"role":"system"` stays one string: S2).
- [x] **Step 3:** FAIL. **Step 4:** Implement. **Step 5:** PASS. Commit `feat(providers): read and write the Mistral format`.

### Task 4: Call Mistral through the network exit

**Files:** Create `crates/providers/src/mistral/errors.rs`. Modify `crates/providers/src/{lib.rs,mistral/mod.rs}`. Move the test server of `crates/security/src/network/exit.rs` to `testing.rs`, so that other crates can use it; a release that includes it does not compile.

**Interfaces — consumes:** `security::Exit::send`, `Purpose::Provider`. **Produces:**

```rust
pub type Answer<'a, T> = Pin<Box<dyn Future<Output = Result<T, CallError>> + Send + 'a>>;
pub trait Provider: Send + Sync { fn call(&self, input: CallInput) -> Answer<'_, Box<dyn Stream>>; }
pub trait Stream: Send { fn next(&mut self) -> Answer<'_, Option<Event>>; fn replay(self: Box<Self>) -> Result<Replay, CallError>; }
pub struct Mistral;      // new(exit: Arc<Exit>)
```

| Answer | `ErrorKind` | Charged |
|---|---|---|
| 401, 403 | `Auth` | No |
| 402, 403 with a code `23xx`, or 429 with a limit of 0 | `Billing` | No |
| 429 | `RateLimit`, with `Retry-After` | No |
| 400 with code `3059` | `ContextTooLong` | No |
| 400, 404, 422 | `InvalidRequest` | No |
| 500, 502, 503, 504 | `Overloaded` | Unknown |
| Cannot connect | `Network` | No |
| Cut or silent after sending | `Network`, `Timeout` | Unknown |

The table follows Mistral's list of errors [4].

- [x] **Step 1: Failing tests** against the local HTTPS server of milestone 1: `each_error_has_its_kind` (one row per line of the table); `the_error_text_is_not_shown_or_logged` (the server returns part of the prompt in its error); `dropping_the_stream_closes_the_connection`; `a_missing_key_never_connects`.
- [x] **Step 2:** FAIL. **Step 3:** Implement. **Step 4:** PASS. Commit `feat(providers): call Mistral`.

### Task 5: The engine: one turn

**Files:** Create `crates/engine/{Cargo.toml,src/lib.rs,src/history.rs,src/turn.rs,src/simulated.rs}`.

**Interfaces — consumes:** `Store` (Task 2), `Provider` (Task 4). **Produces:**

```rust
pub struct Engine;
impl Engine {
    pub fn new(store: Store, provider: Arc<dyn Provider>) -> Self                  // Task 6 adds the updates
    pub async fn send(&self, message: NewMessage) -> Result<Started, SendError>    // returns at once
    pub async fn retry(&self, turn_id: Id) -> Result<(), SendError>
    pub fn stop(&self, turn_id: Id)                                                // no error if it already ended
    pub async fn shut_down(&self)                                                  // saves and ends every turn
}
```

**One turn:** save the message → calculate the highest cost → `start_call` → call the provider → save the text once per second → `finish_call` → `finish_turn`.

- **Highest cost:** the tokens of the last call plus one token for each new byte, plus 1,000, all as uncached input, and the whole `max_tokens`. A token is never less than one byte, so the estimate is high, and `finish_call` corrects it.
- **Too long:** if that input and `max_tokens` do not fit in the model, `send` answers `context_too_large` before saving or spending. This can happen a little early.
- **Automatic retry:** only for `RateLimit`, `Overloaded`, `Timeout` and `Network`, and only if no text arrived. Three calls in total, waiting 2 and 4 seconds, or what `Retry-After` says up to 60. Each one reserves its own money and counts for the limits. *Stop* also ends the wait.
- **History:** for each turn, the user message and only its last call. A finished reply goes back as its replay record. A cut reply goes back as plain text, without reasoning. A reply without text is left out.
- **Closing the app:** `shut_down` ends each turn as interrupted, with its text.
- **An end that is new or has no sense here** (tool calls, for example) is never a success.
- **Labels:** the reply gets the joined labels of all it read, and the conversation keeps them in `has_private` and `has_untrusted`.

- [x] **Step 1: Failing tests** with the simulated model and paused time: `a_reply_is_saved_as_it_arrives` (after 1 second of stream, the database has the text); `stopping_keeps_the_text` (at most 1 second after the order, and `stopped`); `stopping_as_it_ends_gives_one_state` (Review Focus 3); `the_limit_stops_the_call_before_it_leaves` (the simulated model receives 0 calls); `the_day_limit_also_stops_a_retry`; `without_a_limit_the_cost_is_still_counted`; `temporary_errors_are_retried_twice`; `a_reply_that_started_is_not_retried`; `a_bad_key_is_not_retried`; `retry_after_is_respected`; `only_reasoning_until_the_limit_says_it_was_cut` (Review Focus 1); `a_cut_reply_goes_back_without_reasoning`; `labels_pass_to_the_reply`; `twenty_conversations_reply_at_once`.
- [x] **Step 2:** FAIL. **Step 3:** Implement. **Step 4:** PASS. Commit `feat(engine): run a turn with its limits`.

### Task 6: Live news for the window

**Files:** Create `crates/engine/src/updates.rs`. Modify `crates/engine/src/turn.rs`.

**Interfaces — produces:**

```rust
pub enum Update { Reset, TurnChanged { .. }, CallStarted { .. }, CallFinished { .. }, CallFailed { .. },
                  PartStarted { .. }, PartDelta { message_id: Id, position: u32, fragment: u64, text: String },
                  PartFinished { .. }, BudgetWarning { scope: Scope, percent: u8 } }
impl Updates {
    pub fn subscribe(&self) -> Subscription                        // news of state, for all conversations
    pub fn watch(&self, id: SubscriptionId, instances: Vec<Id>)    // text, only for these
    pub fn running(&self, instance_id: Id) -> Option<Snapshot>     // text so far and the next fragment
}
```

`TurnChanged` says which limit refused a call. The warning is only for the limit of the day: in this milestone a turn has almost always one call.

Text is grouped every 40 ms. A subscription holds up to 1,000 updates; beyond that it is emptied and gets one `Reset`.

- [x] **Step 1: Failing tests:** `a_reload_in_the_middle_loses_and_repeats_nothing` (join a snapshot and the later fragments at every point → the final text); `text_only_goes_to_those_who_watch`; `fragments_are_grouped`; `a_slow_window_gets_a_reset`; `the_warning_comes_once_at_80_and_100`; `a_closed_window_does_not_stop_the_turn`.
- [x] **Step 2:** FAIL. **Step 3:** Implement. **Step 4:** PASS. Commit `feat(engine): publish live updates`.

### Task 7: Commands of the app

**Files:** Create `app/src/chat.rs`, new files in `ui/src/app/generated/`. Modify `app/src/{commands.rs,lib.rs,windows.rs,status.rs}`, `app/capabilities/main.json`, `ui/src/app/protected/keys/`, `docs/architecture/api-contract.md`.

**Interfaces — commands of the main window:** `instances_list { cursor }`, `instances_create { id, model_id }`, `messages_list { instance_id, cursor }`, `messages_send { id, instance_id, text }`, `turns_stop { turn_id }`, `turns_retry { turn_id }`, `models_list`, `updates_open { channel }`, `updates_watch { instance_ids }`, `updates_read { count }`, and `spending_today` for the total of the day. The protected window gets none of them, only `privacy_panel_open`, which opens one fixed address.

New error codes: `turn_running`, `turn_not_retryable`, `message_too_large`. A limit that refuses a call comes with `messages_list`, as `refusal`, because the message is already saved.

- **Quitting** calls `shut_down` and waits up to 3 seconds before closing the database.
- **The key screen** explains, before saving a Mistral key: Mistral may keep requests for a time, and using them for training is a setting of its own panel. It shows the address of that panel, which opens with `link_open`'s question.

- [x] **Step 1: Failing tests:** `each_window_has_exactly_its_commands` with the new ones; `origin_and_labels_cannot_be_sent` (extra fields change nothing); `a_message_that_is_too_large_is_refused`; `no_error_contains_the_message`; `quitting_during_a_reply_saves_it`; `the_window_opens_after_recovering`.
- [x] **Step 2:** FAIL. **Step 3:** Implement. **Step 4:** PASS, also the Windows check of `clippy`. Commit `feat(app): add the conversation commands`.

### Task 8: The conversation screen

**Files:** Create `ui/src/app/chat/{chat,conversation-list,composer,message,usage}/`, `ui/src/app/core/updates.service.ts`. Modify `ui/src/app/{app.ts,core/core.service.ts}`. Use the skill `frontend-design`, with Bootstrap.

```
┌──────────────────────┬───────────────────────────────────────────────┐
│ Nueva conversación   │ Revisar una función                 Large 4   │
│                      │                                               │
│ Revisar una función  │                          Tú                   │
│ Ideas para el viaje  │                          ¿Qué hace este...?   │
│                      │ Large 4                                       │
│                      │ ▸ Razonamiento                                │
│                      │ Esta función calcula...                       │
│                      │ 1.240 tokens, 0,0021 $, 3,4 s                 │
│                      │ ┌───────────────────────────────────────────┐ │
│ Claves  Límites      │ │ Escribe un mensaje              [Detener] │ │
│ Hoy: 0,12 de 5 $     │ └───────────────────────────────────────────┘ │
└──────────────────────┴───────────────────────────────────────────────┘
```

- Enter sends, Shift+Enter adds a line. The text stays in the box until the core accepts the message.
- The author comes from `origin`, never from the text. Reasoning is folded.
- The spending of today is always shown. The limit appears only if there is one, and so do its warnings.
- Under each reply: tokens, cost and time. "Como máximo" goes before a cost that is not the real one, and "sin datos" where the provider gave none.
- A stopped, interrupted or failed reply says so and offers *Reintentar*. The earlier attempt stays, folded.
- Each error has a sentence with the way out, for example *Falta la clave de Mistral* with a button that opens the protected window.
- The view follows the text only if the user is already at the end.

- [ ] **Step 1: Failing tests:** `sends with Enter but not while composing a character` (Review Focus 5); `keeps the text if the core refuses it`; `shows who wrote each message from its origin` (S2); `a reload in the middle of a reply ends with the same text`; `ignores fragments it already has`; `shows an unknown cost as unknown`; `offers to try again after a cut`; `explains each error`; `does not move the page while the user reads above`; and the accessibility checks of the other screens (names of the buttons, keyboard, live region that announces the end and not each word).
- [ ] **Step 2:** FAIL. **Step 3:** Implement. **Step 4:** PASS. Look at it in the browser at two window sizes. Commit `feat(ui): add the conversation screen`.

### Task 9: Show long replies without slowing down

**Files:** Create `ui/src/app/shared/safe-text/growing-text.ts`. Modify `safe-text.component.ts`, `pieces.ts`.

**Interfaces — produces:** `class GrowingText { append(text: string): readonly Piece[][]; }`. It reads again only the last unfinished block; the finished ones keep the same object, so Angular does not draw them again.

- [ ] **Step 1: Failing tests:** `gives the same result as reading it whole` (every example of `pieces.spec.ts`, letter by letter); `does not read finished blocks again` (count the calls); `a link defined later changes nothing that was hidden`; `keeps the limits of the whole text`.
- [ ] **Step 2:** FAIL. **Step 3:** Implement. If a text cannot be cut safely, such as a list or an open code block, the block stays open. **Step 4:** PASS. Measure a 100 KB reply in the browser and write the time in the pull request. Commit `perf(ui): read only the end of a growing reply`.

### Task 10: The real app, attacks and review

**Files:** Modify `app/src/demo.rs`, `scripts/{test-installer.ps1,attack-app.mjs}`, `docs/security/coverage.md`, `docs/architecture/{threat-model.md,message-format.md,database-schema.md}`.

- [ ] **Step 1:** The demo version uses the simulated model, slow on purpose. It has its own data and its own mark on screen. The normal version does not contain it, and `the_installer_has_no_test_features` checks it.
- [ ] **Step 2: Kill test** in the installer job: send a message, kill the app in the middle of the reply, open it again. The text on screen before the kill is there except for the last second, the turn says it was interrupted, and there was one call. Also quit normally, and also set a limit of 0 and see that no call leaves.
- [ ] **Step 3: New attacks** from the main window: send a message with a false origin or labels; pass the limit with 30 messages at once; make a reply load something from the network.
- [ ] **Step 4:** Threat model: injected code in the main window could now read the conversations and send messages to Mistral, inside the limits. Write what stops it (nothing remote is loaded, model text is never HTML) and what remains. Complete S2 and T1 in `coverage.md`.
- [ ] **Step 5:** One fresh review of the whole milestone, with the Review Focus. Fix what is serious.
- [ ] **Step 6:** Commit `test: attack and kill the app during a reply`.

---

## Test Strategy

| Level | What | Where | Cost |
|---|---|---|---|
| Rules | Cost, origin, format, any split of the stream | `domain`, `providers` | Free, milliseconds |
| Pieces together | Turn, limits, retry and recovery, with a real database and a simulated model | `store`, `engine` | Free, with paused time |
| Network | Errors and cuts against a local HTTPS server | `providers` | Free |
| Screen | Behavior and accessibility | `ui` | Free |
| Real app | Kill, quit, limit and attacks in the installed app | Installer job | Free, about 12 minutes |
| Real provider | Recordings made by hand when Mistral changes something | `scripts/record-mistral.mjs` | Cents |

**What this does not cover:** the real app with the real Mistral. CI has no key, so the user checks that in the demo. It is the only step that sends something real.

## Threats in This Milestone

| Completed | Continued |
|---|---|
| S2 (origin of each message), T1 (labels saved; tool results in 7) | D1 (real calls), D3 (cut and silent streams), I2 (text that grows), I3 (messages out of logs and errors), I5 (conversations by project; screens in 3) |

## Done when

- [ ] Killing the app during a reply loses at most the last second and repeats nothing.
- [ ] A spending limit stops a call before it leaves.
- [ ] Each reply shows its tokens, cost and time, and unknown values say so.
- [ ] CI passes with 80% of lines or more, and all the attacks fail.
- [ ] Demo to the user with their Mistral key: a real conversation, stop, try again, close in the middle and reach a low limit. The user approves before milestone 3.

**Order:** 1 → 2 on one side and 1 → 3 → 4 on the other. Then 5 → 6 → 7 → 8 → 9 → 10.

## What the user decides

1. Mistral as the first provider, with **Large 4** as the default model. Medium 3.5 and Small 4 can also be chosen.
2. Mistral 5 Flash and Nano wait until they leave the preview.
3. If the app closes during a reply, it is not continued by itself: the user presses *Reintentar*.
4. When Mistral does not say what a cut reply cost, the highest possible cost counts for the limits, if there are any.

All four were approved on 2026-12-28.

## Sources

1. [Mistral: API pricing](https://docs.mistral.ai/inference/pricing) (Large 4 and Mistral 5)
2. [Mistral: model pricing](https://docs.mistral.ai/models/pricing) (Medium 3.5 and Small 4)
3. [Mistral 5 Nano and Flash in public preview](https://docs.mistral.ai/resources/release-notes/2026-12-17-mistral-5-nano-and-flash-public-preview)
4. [Mistral: error glossary](https://docs.mistral.ai/resources/error-glossary.md)
