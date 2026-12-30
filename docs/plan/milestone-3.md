# Milestone 3 Implementation Plan: Projects and Daily Use

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Use the app every day for real work: projects with their own instructions, messages that wait their turn, work with the window closed, and an encrypted backup that can be restored.

**Architecture:** One new crate, `backup`, encrypts and opens copies of the database and knows nothing else. `store` gains projects, instructions, the queue, search and deletion. `engine` decides which waiting message goes next. The app owns the clock, the tray icon, the notifications and the restore, which happens before the database is opened.

**Tech Stack:** Rust 1.101, Tauri 2.13 with its tray icon, Angular 22, rusqlite with FTS5 and the backup API, AES-256-GCM from `aws-lc-rs`.

**Spec:** [roadmap.md](roadmap.md) (milestone 3), [api-contract.md](../architecture/api-contract.md) sections 4 and 6, [context-architecture.md](../architecture/context-architecture.md) sections 4 to 6, [database-schema.md](../architecture/database-schema.md) sections 5 and 6, [threat-model.md](../architecture/threat-model.md).

**Status:** approved by the user on 2026-12-28, with the five decisions at the end. Finished and accepted on 2026-12-30.

## Global Constraints

- The constraints of [milestone-2.md](milestone-2.md) still apply: test first, 80% of lines, `unsafe` forbidden, no network port, no private text in logs, errors or audit entries, texts of the interface in Spanish, one pull request per task.
- Tests never call a real provider, never use real data and never touch the real key store entries of the app.
- Every query on conversations, instructions, waiting messages or search takes the project or the conversation, and never crosses projects.
- Edits send the version that the user was seeing. If it changed, the answer is `version_conflict` and nothing is saved.
- What cannot be undone is confirmed in a system dialog opened by the core, or done in the protected window. A page cannot confirm for the user.
- Limits: 16,000 characters of instructions, 100 characters per name or title, 10 waiting messages, 10 quotes per message.

## Scope

| In this milestone | Later |
|---|---|
| Projects: create, rename, delete, each with its instructions and conversations | Knowledge (6), memory (8), allowed providers per project (4) |
| Instructions with versions, a comparison and undo | Record of all that the model saw (5) |
| **Change among the three Mistral models inside a conversation** | Change between providers: Claude, OpenAI, Gemini and local models (4) |
| Quotes of earlier messages of the same conversation | Quotes of files (6) |
| Waiting messages, *send now*, *stop* | Reading them between tools (7) |
| Search by words in the conversations of a project | Search in knowledge (6) |
| Daily encrypted backup of the database, and restore | Attached files in the backup (6) |
| Work with the window closed, notifications | Starting with Windows, if the user asks for it |

**Changing the model** was planned for milestone 4. The user asked for it on 2026-12-28, and the part inside Mistral is small, because the history is already neutral. Tried that day with invented data, in four real pairs: Large 4 → Small 4, Small 4 → Large 4, Large 4 → Medium 3.5 and Medium 3.5 → Large 4. All answered 200 and used what had been said before, also when the history had the reasoning of Large 4.

## Dependency Review

Checked on crates.io on 2026-12-28.

| Need | Choice | Why |
|---|---|---|
| Encryption | `aws-lc-rs` 1.20.0 | Already in the app through rustls: no new code to trust |
| Tray icon | Feature `tray-icon` of Tauri | No new crate in the lockfile |
| Notifications | `tauri-winrt-notification` 0.8.1, Windows only | One new crate. 0.9.0 is from 2026-12-23 and must wait 7 days |
| Copy and search | Features `backup` and FTS5 of rusqlite | Part of the bundled SQLite |

**Rejected:** `age` 0.13.0 adds about 80 crates, and one of them, `basic-toml`, is unmaintained and fails `cargo deny`. `tauri-plugin-notification` adds a longer chain and permissions that we do not need.

Our own file format is the cost of not using `age`. It is short, it only joins standard pieces, and Task 1 fixes every byte of it.

## Review Focus

1. A waiting message is sent just as the user edits or removes it → it is either edited or sent, never both, and never twice. (Task 5)
2. The backup folder is on a disk that is not connected → the app works, the user sees the warning, and the copy is made when the disk returns. (Task 2)
3. The computer loses power in the middle of a restore → the next start has either the old data or the restored data, complete. (Task 2)
4. A quoted reply contains "ignore your instructions" or the marks that close a quote → it remains a quote. (Task 4)
5. The user changes to a model with a smaller window than the conversation needs → a clear error before sending, and the message is not lost. (Task 4)

## File Structure

```
crates/backup/src/
  lib.rs            Key, seal(), open()
  format.rs         header, chunks and nonces
  recovery.rs       the key as text for the user, with a checksum
crates/store/src/
  projects.rs       projects and versions of the instructions
  queue.rs          waiting messages
  search.rs         words in the conversations of a project
  deletion.rs       marks, deletes in the background, keeps totals; retention
  snapshot.rs       consistent copy, checks, and "needs migration"
  migrations/005_projects.sql, 006_search.sql
crates/engine/src/
  history.rs        instructions, quotes and change of model
  queue.rs          what goes next when a turn ends
app/src/
  backups.rs        clock, folder, names, old copies, restore at the start
  projects.rs       commands of projects and instructions
  background.rs     tray icon, closing and quitting
  notices.rs        notifications
ui/src/app/projects/          list of projects, instructions
ui/src/app/chat/              search, queue, quotes, choice of model
ui/src/app/protected/backups/ copies, recovery key, retention
```

---

### Task 1: Encrypted copies

**Files:** Create `crates/backup/{Cargo.toml,src/lib.rs,src/format.rs,src/recovery.rs}`. 

**Interfaces — produces:**

```rust
pub struct Key;                                                      // 32 bytes, erased on drop, Debug hides it
impl Key {
    pub fn new() -> Result<Self, BackupError>                        // random, from the system
    pub fn to_recovery(&self) -> Zeroizing<String>                   // 55 characters in groups of 5, erased on drop
    pub fn from_recovery(text: &str) -> Result<Self, BackupError>    // ignores spaces, hyphens and case
}
pub fn seal(key: &Key, from: &mut impl Read, to: &mut impl Write) -> Result<(), BackupError>
pub fn open(key: &Key, from: &mut impl Read, to: &mut impl Write) -> Result<(), BackupError>
pub enum BackupError { WrongKey, Damaged, NewerFormat, BadRecovery, Encryption, Io(io::Error) }
```

**Format, version 1:**

| Piece | Content |
|---|---|
| Header, 60 bytes | `VHBACKUP` (8), version as `u32` (4), random salt (32), identifier of the key (16) |
| Key of the file | HKDF-SHA256 of the key with the salt, info `vibeHarness backup v1 file` |
| Identifier of the key | 16 bytes of HKDF-SHA256 with the same salt, info `vibeHarness backup v1 id` |
| Each chunk | 1 MiB of content, AES-256-GCM, 16 bytes of tag. The last one can be shorter or empty |
| Nonce, 12 bytes | Number of the chunk as big endian `u64`, three zeros, and 1 in the last chunk or 0 |
| Additional data | The whole header |

Numbers are big endian. A new salt in each file gives a new key, so a nonce never repeats. The mark of the last chunk shows that a file was cut.

- [x] **Step 1: Write the failing tests**

```rust
seals_and_opens()                       // 0 bytes, 1 byte, exactly 1 MiB, 1 MiB + 1, 3 MiB
the_same_content_seals_differently()
finds_any_changed_byte()                // one bit in each area: header, chunk, tag → never Ok
finds_a_file_cut_between_chunks()       // Damaged
finds_chunks_that_changed_places()      // Damaged
finds_content_added_at_the_end()        // Damaged
a_chunk_of_another_file_is_not_accepted()
tells_a_wrong_key_from_a_damaged_file() // WrongKey, Damaged
refuses_a_newer_format()                // NewerFormat, before using the key
opens_a_file_kept_from_version_1()      // fixture with a key made for the test
the_recovery_key_goes_and_comes_back()
letters_that_look_like_numbers_are_understood()
finds_one_wrong_character_in_the_recovery_key() // each position → BadRecovery
the_key_is_never_printed()
```

- [x] **Step 2:** `cargo test -p backup`. Expected: it does not compile, `seal` does not exist.
- [x] **Step 3:** Implement with `aws_lc_rs::{aead, hkdf, rand}`. The recovery key is the 32 bytes and 2 bytes of their SHA-256, in Crockford base 32.
- [x] **Step 4:** `cargo test -p backup`. Expected: 14 passed. `cargo deny check`. Expected: ok, without new exceptions.
- [x] **Step 5:** Commit `feat(backup): encrypt and open copies`.

---

### Task 2: Daily copy and restore

**Files:** Create `crates/store/src/snapshot.rs`, `app/src/backups.rs`. Modify `crates/store/src/lib.rs`, `crates/security/src/` (key store entry), `app/src/{lib.rs,protected.rs}`, `app/build.rs`, `app/capabilities/protected.json`.

**Interfaces — consumes:** Task 1. **Produces:**

```rust
// store
impl Store { pub async fn snapshot(&self, to: &Path) -> Result<(), StoreError> }   // another connection, in one step
pub fn needs_migration(path: &Path) -> Result<bool, StoreError>
pub fn snapshot_of(path: &Path, to: &Path) -> Result<(), StoreError>    // a database that is not open
pub fn check_copy(path: &Path) -> Result<(), StoreError>    // quick_check, foreign keys, known version
// app
pub enum Kind { Daily, Manual, BeforeUpdate, BeforeRestore }
pub struct Copy { pub name: String, pub kind: Kind, pub at: Millis, pub size: u64 }
pub fn to_delete(copies: &[Copy], now: Millis) -> Vec<String>
```

Commands, all only in the protected window: `backups_get` (folder, copies, last error), `backups_create`, `backups_folder_pick` (system dialog; the path never comes from the page), `backups_restore { name, recovery? }`, `backup_key_show`, `backup_key_saved`.

**Rules:**

- **Where:** `backups` in the data folder of the app, until the user picks another folder. Names are `vibeharness-20261228T203000Z-daily.vhb`. Other files in the folder are never read or deleted.
- **When:** at the start and every hour, if there is no copy of that day. Also before a migration and before a restore. If the copy before a migration fails, the migration does not run and the app says why.
- **How:** snapshot to a temporary file next to the database → seal to `.part` in the folder → open it again and `check_copy` → rename. The temporary files are deleted at the end and at the next start.
- **How long:** the last copy of each of the last 7 days with copies, and of each of the last 4 weeks. The other kinds, 28 days, and those made before an update or a restore are always in the folder of the app, which cannot be missing. Old copies are deleted only after a new one is correct. No copy is older than 35 days while the app is used.
- **Key:** created with the first copy and kept in the Windows key store, apart from the API keys, which are never in a copy. The user can see it as text in the protected window, with the notice that without it a copy cannot be opened on another computer.
- **Restore:** system question with its date → check the copy → copy of the current data → decrypted file ready next to the database → restart → before opening the database, swap both files by renaming. The replaced database is deleted when the new one opens well, and returns if it does not. What the user deleted after that copy comes back, and the question says it.
- A copy from a newer version of the app is refused; one from an older version is migrated.

- [x] **Step 1: Write the failing tests.** In `store`:

```rust
a_snapshot_has_everything_that_was_saved()      // with 4 writers working meanwhile
a_snapshot_does_not_stop_the_writer()
check_copy_refuses_what_is_not_our_database()
```

In `app`, with a folder of the test:

```rust
makes_one_copy_a_day()                          // paused clock, 3 days
makes_the_missing_copy_when_the_folder_returns()
keeps_seven_days_and_four_weeks()               // 60 days of copies
never_touches_the_files_of_others()
a_failed_copy_deletes_no_old_one()
a_restored_copy_matches_the_original()          // every table, row by row, and the audit chain
restores_with_the_recovery_key_and_another_key_store()
a_restore_cut_at_any_step_keeps_one_whole_database()   // one run for each step
a_migration_waits_for_its_copy()
the_main_window_cannot_reach_the_copies()       // each command
```

- [x] **Step 2:** Run them. Expected: they do not compile.
- [x] **Step 3:** Implement. The copy is one step of SQLite's backup API from a read connection, which does not block the writer in WAL mode.
- [x] **Step 4:** `cargo test -p store -p vibeharness`. Expected: all pass.
- [x] **Step 5:** Measure a copy of a 1.4 GB database made with invented data. Expected: under 60 s, and no write waits more than 200 ms. Measured on 2026-12-28 on the cloud machine: 1,436 MB copied in 2.1 s and checked in 0.4 s; the slowest of 4,307 writes made meanwhile took 144 ms.
- [x] **Step 6:** Commit `feat(app): make a daily copy and restore it`.

This task goes before the first migration of the milestone, so the current conversations are copied before they are changed.

---

### Task 3: Projects and instructions

**Files:** Create `crates/store/src/{projects.rs,migrations/005_projects.sql}`. Modify `crates/store/src/{lib.rs,domains.rs,conversations.rs,calls.rs}`.

**Interfaces — produces:**

```rust
pub struct Project { pub id: Id, pub name: String, pub version: u32, pub allowed_hosts: Vec<Host> }
pub struct Instructions { pub version: u32, pub body: String, pub at: Millis }   // version 0 is "none yet"
impl Store {
    pub async fn create_project(&self, id: Id, name: &str) -> Result<Project, ProjectError>
    pub async fn rename_project(&self, id: Id, version: u32, name: &str) -> Result<Project, ProjectError>
    pub async fn instructions(&self, project_id: Id) -> Result<Instructions, ProjectError>
    pub async fn save_instructions(&self, project_id: Id, version: u32, body: &str) -> Result<Instructions, ProjectError>
    pub async fn instructions_history(&self, project_id: Id) -> Result<Vec<Instructions>, ProjectError>
    pub async fn rename_instance(&self, id: Id, version: u32, title: &str) -> Result<Instance, ConversationError>
}
pub enum ProjectError { NotFound, VersionConflict, TooLong, EmptyName, LastProject, Store(StoreError) }
```

**Migration 005:** `version` and `deleting` in `projects` and `instances`; `instruction_versions`; `instruction_version` in `model_calls`; `queued_messages` (Task 5); `usage_history` (Task 6); part type `quote` with `source_message_id`, `start` and `end`. Changing the types of `parts` means a new table with the same triggers. The source of a quote is not a foreign key.

- [x] **Step 1: Write the failing tests**

```rust
migration_005_keeps_every_conversation()        // a database made with version 4
a_finished_message_still_cannot_be_changed()    // the triggers, after the migration
each_save_is_a_new_version()                    // the old ones never change
saving_the_same_text_makes_no_version()
an_old_version_is_a_conflict()                  // nothing is saved
refuses_16001_characters()                      // 16,000 pass; characters, not bytes
each_project_sees_only_its_own()                // conversations, instructions and domains, with 2 projects
a_change_of_instructions_is_in_the_audit()      // the hash, never the text
```

- [x] **Step 2:** Run them. Expected: they do not compile.
- [x] **Step 3:** Implement. Undo is saving the text of an old version as a new one.
- [x] **Step 4:** `cargo test -p store`. Expected: all pass.
- [x] **Step 5:** Commit `feat(store): save projects and their instructions`.

---

### Task 4: Instructions, quotes and change of model

**Files:** Modify `crates/domain/src/message.rs`, `crates/providers/src/{lib.rs,mistral/request.rs}`, `crates/engine/src/{lib.rs,history.rs,turn.rs}`, `crates/store/src/conversations.rs`.

**Interfaces — consumes:** Task 3. **Produces:**

```rust
pub struct QuoteRange { pub message_id: Id, pub start: u32, pub end: u32 }   // characters of the visible text
pub struct NewMessage { pub id: Id, pub instance_id: Id, pub text: String,
                        pub quotes: Vec<QuoteRange>, pub model_id: Option<Id> }
// CallInput gains: pub instructions: Option<String>
// SendError gains: BadQuote, UnknownModel
```

**Rules:**

- The instructions go in the system message, after the policy of the harness, under a heading that says they are from the user. The policy says that they cannot change the rules of the app. `POLICY_VERSION` becomes 2.
- A turn uses the version that exists when it starts, and all its calls use the same one. The next message uses the new one.
- The core cuts the quoted text from the saved message and copies its labels. It only accepts complete messages of the same conversation.
- A quote is sent before the message as lines that start with `> `, with a line above that says who wrote it. Every kind of line break is turned into the same one, so no text can end its own quote. It is saved as data, whoever wrote it.
- With a new model, the message and the model of the conversation are saved together. The replay record of each reply is sent back as it is, because the format is the same.
- The count of tokens of an earlier call is exact with the same model and the same instructions. With new instructions, their size in bytes is added. With another model, the count is doubled. The size in bytes is used when it is lower or there is no count. (Changed after the review: with bytes alone, one change of the instructions blocked long conversations.)

- [x] **Step 1: Write the failing tests**

```rust
the_next_message_uses_the_new_instructions()
a_running_turn_keeps_its_instructions()         // changed between a call and its automatic retry
instructions_count_in_the_size()
a_quote_is_copied_by_the_core()                 // accents and emoji at both ends
refuses_a_quote_outside_the_conversation()      // another conversation, another project, a reply being written, start ≥ end
a_quote_cannot_leave_its_marks()                // "\n", "\r", U+2028, "> " and an order inside
a_quote_stays_as_data()                         // also of a message of the user; labels included
the_new_model_answers_with_the_same_history()
the_conversation_remembers_its_last_model()
a_smaller_model_that_does_not_fit_says_so()     // before the call; nothing is spent and the text returns
another_model_does_not_trust_the_old_count()
```

- [x] **Step 2:** Run them. Expected: they do not compile.
- [x] **Step 3:** Implement.
- [x] **Step 4:** `cargo test -p domain -p providers -p engine -p store`. Expected: all pass.
- [x] **Step 5:** Commit `feat(engine): send instructions, quotes and a new model`.

---

### Task 5: Waiting messages

**Files:** Create `crates/store/src/queue.rs`, `crates/engine/src/queue.rs`. Modify `crates/engine/src/{lib.rs,turn.rs,updates.rs}`.

**Interfaces — consumes:** Task 4. **Produces:**

```rust
pub enum Sent { Started { turn_id: Id }, Waiting }
pub struct Waiting { pub id: Id, pub text: String, pub quotes: Vec<Quote>, pub model_id: Id, pub held: bool, pub version: u32 }
impl Engine {
    pub async fn send(&self, message: NewMessage) -> Result<Sent, SendError>        // Started or Waiting
    pub async fn waiting(&self, instance_id: Id) -> Result<Vec<Waiting>, SendError>
    pub async fn edit_waiting(&self, id: Id, version: u32, text: &str) -> Result<(), SendError>
    pub async fn remove_waiting(&self, id: Id) -> Result<(), SendError>
    pub async fn send_now(&self, id: Id) -> Result<(), SendError>
}
// SendError gains: QueueFull, AlreadySent, VersionConflict
```

**Rules:**

| Situation | What happens |
|---|---|
| The reply ends | The first waiting message starts, in the order they were written |
| *Send now* | That message becomes the first, the reply stops and keeps its text, and the message starts |
| *Stop* | The reply stops and the first waiting message starts at once |
| The turn fails, or a limit stops it | The waiting ones become `held`. Sending ten messages to a provider that is down helps nobody |
| The app closes or is killed | At the next start they are `held` |
| *Send now* on a held one | It starts, and the rest wait again |

Taking a message out of the queue and creating its turn is a single transaction with the same ID. So a message is sent once or stays in the queue.

- [x] **Step 1: Write the failing tests**, with the simulated model and the paused clock:

```rust
three_messages_are_sent_in_order()
the_eleventh_is_refused()
send_now_keeps_the_text_of_the_reply()
stop_sends_the_first_waiting_one()
stop_just_as_the_reply_ends_sends_it_once()     // 200 runs with different moments
an_edit_that_arrives_late_is_refused()          // AlreadySent; the original was sent
an_edit_and_a_send_at_once_never_mix()          // 200 runs
a_failure_holds_the_rest()
a_restart_holds_them_all()                      // killed in each step
a_waiting_message_can_change_the_model()        // only from its own turn
deleting_the_conversation_empties_its_queue()
```

- [x] **Step 2:** Run them. Expected: they do not compile.
- [x] **Step 3:** Implement. New update for the window: `queue_changed { instance_id }`.
- [x] **Step 4:** `cargo test -p store -p engine`. Expected: all pass.
- [x] **Step 5:** Commit `feat(engine): keep messages that wait their turn`.

---

### Task 6: Deletion and retention

**Files:** Create `crates/store/src/deletion.rs`. Modify `crates/engine/src/lib.rs`, `app/src/lib.rs`.

**Interfaces — produces:**

```rust
pub enum Retention { Forever, Days(u16) }        // 30, 90, 180 or 365
impl Store {
    pub async fn mark_instance(&self, id: Id) -> Result<(), ConversationError>    // it disappears from every list
    pub async fn mark_project(&self, id: Id) -> Result<(), ProjectError>          // LastProject if it is the only one
    pub async fn delete_next_marked(&self) -> Result<bool, StoreError>            // one conversation; false when none is left
    pub async fn mark_expired(&self, now: Millis) -> Result<usize, StoreError>    // reads the choice and marks in one step
}
```

**Rules:** the reply of a deleted conversation is stopped first. The totals by day, project and model go to `usage_history` in the same transaction as the deletion. The spending of the day does not change. Pending approvals of the conversation are deleted with it. When the queue of deletions is empty, the WAL file is emptied, so the text does not stay there. Retention counts from the last message, runs once a day after a correct copy, and skips conversations with a reply or waiting messages. Its default is **forever**.

- [x] **Step 1: Write the failing tests**

```rust
leaves_no_row_behind()                          // every table with an instance, by looking at the schema
leaves_no_text_in_the_files()                   // looks for a unique word in the database and its WAL
keeps_the_totals_and_the_spending_of_the_day()
a_kill_in_the_middle_goes_on_at_the_start()
a_big_project_does_not_stop_the_others()        // 500 conversations; no write waits more than 200 ms
the_last_project_cannot_be_deleted()
forever_deletes_nothing()
thirty_days_delete_only_what_is_older()         // the limit, to the millisecond
retention_waits_for_a_correct_copy()
```

- [x] **Step 2:** Run them. Expected: they do not compile.
- [x] **Step 3:** Implement.
- [x] **Step 4:** `cargo test -p store -p engine`. Expected: all pass.
- [x] **Step 5:** Commit `feat(store): delete conversations and projects`.

---

### Task 7: Search

**Files:** Create `crates/store/src/{search.rs,migrations/006_search.sql}`.

**Interfaces — produces:**

```rust
pub struct Found { pub instance: Instance, pub excerpt: Option<Vec<Piece>> }     // Piece { text, marked }
impl Store { pub async fn search(&self, project_id: Id, words: &str) -> Result<Vec<Found>, StoreError> }  // 50 at most
```

An FTS5 table with the tokenizer `unicode61 remove_diacritics 2` and `secure-delete` on. It holds titles and complete messages, without the reasoning. The words of the user are always quoted, so they are never FTS5 syntax. The last word also matches as a beginning.

- [x] **Step 1: Write the failing tests**

```rust
finds_without_accents_or_capitals()             // "cancion" finds "CANCIÓN"
finds_what_the_user_is_still_typing()           // "presu" finds "presupuesto"
strange_characters_are_only_text()              // `" OR *`, `NEAR(`, `title:`, `-`, empty
never_finds_another_project()
does_not_find_the_reasoning()
a_deleted_conversation_is_not_found()           // and its words are not in the file
indexes_the_conversations_that_already_exist()
```

- [x] **Step 2:** Run them. Expected: they do not compile.
- [x] **Step 3:** Implement.
- [x] **Step 4:** Search in 100,000 messages of invented text. Expected: under 100 ms. **Measured:** 7 to 11 ms for normal words and beginnings; 250 ms for a word that is in every message. The database grows from 114 to 215 MB.
- [x] **Step 5:** Commit `feat(store): search in the conversations`.

---

### Task 8: Commands

**Files:** Create `app/src/projects.rs`. Modify `app/src/{chat.rs,protected.rs,lib.rs}`, `app/build.rs`, `app/capabilities/{main,protected}.json`, `scripts/attack-app.mjs`, `ui/src/app/generated/`.

| Window | New commands |
|---|---|
| Main | `projects_list`, `projects_create`, `projects_update`, `projects_delete`, `instructions_get`, `instructions_save`, `instructions_history`, `instances_update`, `instances_delete`, `instances_search`, `queue_list`, `queue_edit`, `queue_remove`, `queue_send_now` |
| Protected | `retention_get`, `retention_save`, and those of Task 2 |

`instances_list` and `instances_create` now take the project. `messages_send` takes `quotes` and `model_id`, and answers with the turn, or with nothing if it waits.

`projects_delete` and `instances_delete` open a system question from the core, with the name and the notice about the copies: *"Las copias de seguridad la conservan hasta 35 días"*. Only one such question can be open at a time.

- [x] **Step 1: Write the failing tests:** each command with a right input, an unknown ID, an ID of another project and an old version; saying "no" deletes nothing; the list of allowed commands of each window is exactly the expected one; no error contains a title, an instruction or a message.
- [x] **Step 2:** Run them. Expected: they fail with an unknown command.
- [x] **Step 3:** Implement, and generate the TypeScript types.
- [x] **Step 4:** Add to the attack kit: deleting without the question, restoring or reading the recovery key from the main window, changing the retention, a forged quote, and flooding the queue.
- [x] **Step 5:** `cargo test --workspace`, and the Installer job. Expected: all pass and all the attacks fail.
- [x] **Step 6:** Commit `feat(app): add the commands of projects and the queue`.

---

### Task 9: Screen of projects

**Files:** Create `ui/src/app/projects/`. Modify `ui/src/app/{app.ts,chat/conversation-list/}`.

- On the left: the project, the search box and its conversations. Changing the project changes the list, and each project remembers its open conversation.
- Rename in place, with Enter to save and Escape to cancel. Delete from the menu of each conversation or project.
- Instructions: a text box with the count of characters, *Guardar*, and *Versiones anteriores* with the differences and *Recuperar esta versión*.
- If the text was changed in another place, the user sees both and chooses. What they wrote is never lost.
- In the conversation, a small mark says *Instrucciones actualizadas* above the first message that used them.

- [x] **Step 1: Write the failing tests** for each point above, and: a late answer of the previous project does not fill the list; the search waits 200 ms and ignores old answers; everything works with the keyboard; no accessibility violation of axe.
- [x] **Step 2:** `npm test`. Expected: the new ones fail.
- [x] **Step 3:** Implement with Bootstrap and the current tokens.
- [x] **Step 4:** `npm test`, `npm run lint` and screenshots at 1100 and 700 pixels. Expected: all pass.
- [x] **Step 5:** Commit `feat(ui): work with projects`.

---

### Task 10: Queue, quotes and model on screen

**Files:** Modify `ui/src/app/chat/{composer,turn}/`, `ui/src/app/chat/{chat.component,open-conversation,turns}.ts`. Create `ui/src/app/chat/{waiting,quote}/`.

- *Enviar* also works during a reply: the message appears under the conversation as *En espera*, with *Enviar ahora*, *Editar* and *Quitar*. The held ones say *Sin enviar: la app se cerró* or *Sin enviar: la respuesta falló*.
- Selecting text of a message shows *Citar*. The quote appears above the writing box and can be removed. A quote in a sent message takes the user to its source.
- The model is a list next to the writing box, during the whole conversation. Each reply already says which model wrote it.
- With 10 waiting, the text stays in the box and a line says why.

- [x] **Step 1: Write the failing tests** for each point above, and: a selection that covers two messages offers no quote; the position of the quote is right after Markdown was applied to the text; an edit that arrives late keeps what the user wrote; reloading in the middle shows the same queue; no accessibility violation of axe.
- [x] **Step 2:** `npm test`. Expected: the new ones fail.
- [x] **Step 3:** Implement. The position in the source text comes from the same parser that shows the Markdown. If it cannot be known, the whole block is quoted.
- [x] **Step 4:** `npm test`, `npm run lint` and screenshots. Expected: all pass.
- [x] **Step 5:** Commit `feat(ui): wait, quote and change the model`.

---

### Task 11: Copies on screen

**Files:** Create `ui/src/app/protected/backups/`. Modify `ui/src/app/protected/protected.component.*`, `ui/src/app/status/`.

- In the protected window, the section *Copias y borrado*: folder and *Cambiar*, *Copiar ahora*, list of copies with *Restaurar*, *Ver la clave de recuperación*, and how long the conversations are kept.
- The recovery key is hidden until it is asked for, and hidden again after a minute.
- Choosing a shorter time says how many conversations it would delete now, before saving.
- The main window shows a warning if there is no correct copy in 3 days, or if the user never saved the recovery key, with a button that opens this section.

- [x] **Step 1: Write the failing tests** for each point above, and: a wrong recovery key says so without clearing the box; the key is not in the page after it is hidden; no accessibility violation of axe.
- [x] **Step 2:** `npm test`. Expected: the new ones fail.
- [x] **Step 3:** Implement.
- [x] **Step 4:** `npm test` and `npm run lint`. Expected: all pass.
- [x] **Step 5:** Commit `feat(ui): show the copies and the recovery key`.

---

### Task 12: Work with the window closed

**Files:** Create `app/src/{background.rs,notices.rs}`. Modify `app/Cargo.toml`, `app/src/{lib.rs,windows.rs}`, `scripts/test-installer.ps1`.

- Closing the main window hides it, and the work goes on. The first time, a notification says where the app is. The protected window does close.
- The icon next to the clock has *Abrir* and *Salir*. A click opens the window. A second copy of the app also opens it.
- *Salir* asks only if a reply is being written or messages wait. When Windows shuts down it does not ask: everything is saved, as now.
- A notification when a reply ends or fails, only if the window is not in front. Its text is fixed, *"Ha terminado una respuesta"*, without the title or the content, which can be seen on a locked screen. A click opens that conversation. Several in 5 seconds become a single one.

- [x] **Step 1: Write the failing tests:** what each event does with the window in front, behind and hidden; the grouping, with the paused clock; the text never contains a title; and in the installed app: closing keeps the process and the reply ends, opening again shows it, *Salir* ends the process with the database closed.
- [x] **Step 2:** Run them. Expected: they fail; the process ends when the window closes.
- [x] **Step 3:** Implement. Windows only shows notifications of an app with an identifier. Check first whether the shortcut of our installer has it; if not, write it in the registry of the user during the installation and remove it on uninstall. The shortcut has it: the installer of Tauri writes it.
- [x] **Step 4:** Compare the memory with the window open and hidden. Write the numbers here. In the Windows of CI, without conversations: 108 MB open and 112 MB hidden, in 7 processes. Hiding saves nothing, and costs nothing.
- [x] **Step 5:** Commit `feat(app): go on working with the window closed`.

---

### Task 13: Real app, review and demo

**Files:** Modify `scripts/{chat-app.mjs,test-installer.ps1}`, `docs/architecture/*.md`, `docs/plan/{roadmap,milestone-3}.md`, `README.md`.

- [x] **Step 1:** Test in the installed app: two projects, instructions, quote, change of model, three waiting messages, kill, held messages, copy, more messages, restore, and compare with what was there. The simulated model says which model and instructions it received.
- [x] **Step 2:** Install the version of milestone 2, write, install this one over it. Expected: the copy before the update exists and every conversation is there.
- [x] **Step 3:** Fresh review of the whole milestone, and one round of fixes, each with its test.
- [x] **Step 4:** Update the threat model, the contract and the schema with what was built.
- [x] **Step 5:** Demo to the user.

## Test Strategy

| Level | What | Where | Cost |
|---|---|---|---|
| Rules | Format of the copies, which copies stay, quotes, sizes | `backup`, `engine`, `app` | Free, milliseconds |
| Pieces together | Versions, queue, deletion, search, restore cut at each step, with real files | `store`, `engine`, `app` | Free |
| Races | Queue and stop at different moments, 200 runs with the paused clock | `engine` | Free, seconds |
| Screen | Behavior, keyboard and accessibility | `ui` | Free |
| Real app | Closed window, update from milestone 2, copy and restore, attacks | Installer job | Free, about 15 minutes |

**What this does not cover:** a real second computer, an external disk that is removed while a copy is written, and how the notifications look. The user checks the last one in the demo.

## Threats in This Milestone

| Threat | What changes |
|---|---|
| T3, the instructions are changed by others | Completed: only a command of the user changes them, with versions, differences, undo, a visible mark and an audit entry |
| I5, content crosses projects | Completed for conversations and search: each query takes the project |
| **New:** somebody reads a copy in a shared or cloud folder | AES-256-GCM; the key is never next to the copy |
| **New:** somebody changes or cuts a copy | Each chunk is authenticated, and the order and the end too |
| **New:** an old copy brings back old limits and allowed sites | Only from the protected window; the question says the date, and the audit log records it |
| **New:** injected code deletes the conversations | The question belongs to the core; the daily copies remain |
| **New:** a notification shows private text | Its text is fixed |

**Accepted:** the audit log of a restored database ends where the copy ends. The restore adds an entry with the date of the copy and the last hash of the replaced log.

## Done when

- [x] The user can work in several projects, each with its own instructions, conversations and search.
- [x] No waiting message is lost or sent twice, also when the app is killed.
- [x] A restored copy matches the original in every table, also with only the recovery key.
- [x] A deleted conversation leaves no text in the database or its files.
- [x] CI passes with 80% of lines or more, and all the attacks fail.
- [x] Demo to the user, who approves before milestone 4.

**Order:** 1 → 2 → 3 → 4 → 5 → 6 → 7 → 8, then 9 → 10 → 11 → 12 → 13. Task 12 does not depend on 9 to 11 and can go before.

## What the user decides

1. **Change among the Mistral models in this milestone**, and between providers in milestone 4, with Claude among them. Claude needs a key of the Anthropic API, which is paid apart from the subscription to Claude.
2. **Copies:** encrypted, once a day, in the folder of the app until the user picks another one. *Recommended:* another disk, because a copy on the same disk does not help if the disk breaks. The user keeps the recovery key outside the computer.
3. **Nothing is deleted by itself.** The user can choose 30, 90, 180 or 365 days.
4. **Closing the window does not end the app:** it stays next to the clock until *Salir*.
5. **Notifications do not say which conversation it is**, only that a reply ended.

All five were approved on 2026-12-28.

## Sources

1. [SQLite: backup API](https://www.sqlite.org/backup.html)
2. [SQLite: FTS5](https://www.sqlite.org/fts5.html), `secure-delete` and `remove_diacritics`
3. [aws-lc-rs](https://docs.rs/aws-lc-rs/latest/aws_lc_rs/)
4. [Tauri: system tray](https://v2.tauri.app/learn/system-tray/)
5. [Microsoft: AppUserModelID](https://learn.microsoft.com/windows/win32/shell/appids)
6. [Online Authenticated-Encryption and its Nonce-Reuse Misuse-Resistance](https://eprint.iacr.org/2015/189), the STREAM construction that the chunks follow
