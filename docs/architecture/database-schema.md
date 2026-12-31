# Database Schema

**Status:** proposal, design phase. References checked 2026-12-26.
**Agreed:** SQLite, single user, desktop app on Windows. Heavy use with many conversations and agents at the same time.
**Related:** [context-architecture.md](context-architecture.md), [threat-model.md](threat-model.md), [message-format.md](message-format.md).

## 1. How it stays robust under heavy use

SQLite allows many readers and one writer at the same time; in WAL mode they do not block each other [1]. The design makes that single writer a strength:

1. **One writer.** All writes go through one queue and one connection. Waiting writes are grouped in one commit.
2. **Several readers.** A small pool of read-only connections.
3. **Short transactions.** Never open during a model call, a tool run or an approval.
4. **Save before acting.** A model call or tool call is recorded as `running` before it starts. After a crash, `running` becomes `interrupted`, and actions with outside effects are never repeated automatically.
5. **Partial replies.** Streaming text is saved about once per second, not per token.
6. **Large content outside.** Attachments and long tool outputs are files on disk, named by content hash. The file is written before its row.
7. **Persistence behind an interface,** so a move to Postgres would not change the agent core.

### Load test

We created these tables (before adding `queued_messages`) in SQLite 3.55.0 with 100,000 stored turns (1.4 GB). Then 100 conversations wrote with no pauses for 10 seconds, with 4 readers.

| Measure | Result |
|---|---|
| Throughput | About 640 turns per second |
| Write wait | 66 ms median, 167 ms at p99 |
| Read of the last 100 parts | 6 ms median, 69 ms at p99 |
| Errors or lock failures | 0 |

Real agents wait seconds for the model, so real load should be far lower. This was a short simulation on a cloud machine, in Python, without `secure_delete`. Repeat it with the real code on the user's computer.

## 2. Settings

| Setting | Value | Reason |
|---|---|---|
| `journal_mode` | `WAL` | Readers and writer work together |
| `synchronous` | `FULL` | With `NORMAL`, recent commits can be lost in a power failure [1]. The test showed similar speed |
| `foreign_keys` | `ON` | Integrity and cascading deletion |
| `secure_delete` | `ON` | Overwrites deleted content |
| `busy_timeout` | 5 s | Safety net; the queue avoids conflicts |
| Tables | `STRICT` | Enforces column types |

- **SQLite 3.51.3 or later is required:** earlier versions have a WAL corruption bug, except for a few patched releases [1].
- The database must be on a local disk, never a network or synced folder. WAL does not work over network filesystems [1].
- Readers finish quickly, because a permanent reader stops the WAL file from being recycled [1].

**Library: rusqlite** (0.44.0 bundles SQLite 3.55.0 [2]). It fits one dedicated writer thread and gives access to the backup API. sqlx offers compile-time query checks, but its connection pool makes it easy to create competing writers [3].

## 3. Conventions

- IDs are UUIDv7 text: unique and ordered by time. Times are UTC milliseconds. Money is integer millionths.
- Flexible fields are JSON, validated on write. Anything we filter or sum is a real column.
- Every project-level query goes through a function that requires `project_id`.

## 4. Tables

### Providers and models

| Table | Main columns |
|---|---|
| `providers` | name, kind, base_url, key_ref, data_policy |
| `models` | provider_id, name, context_window, max_output, effort, capabilities, enabled |
| `model_prices` | model_id, valid_from, prices, and the ones of a long request |

`key_ref` points to the operating system's key store. **API keys are never in the database.**

### Projects

| Table | Main columns |
|---|---|
| `projects` | name, version, deleting |
| `project_providers` | project_id, provider_id: providers allowed for this project |
| `allowed_domains` | project_id, host: no approval needed. The exact name only |
| `tool_permissions` | project_id, tool, mode (`deny`, `ask`, `allow`). Without a row, the tool is refused |
| `instruction_versions` | project_id, version, body. A version never changes |
| `files` | hash, size, media_type |
| `knowledge_files` | project_id, name, version, file_hash, untrusted, active |
| `knowledge_chunks` | knowledge_file_id, position, text, plus a full-text index (FTS5) |
| `memory_entries` | project_id, topic, version, index_line, body, status, author, source_turn_id |

- A memory write that needs approval has status `pending` and is not loaded into any context.
- Knowledge search starts with full-text search. Vector search can come later if tests show a need.

### Conversations

| Table | Main columns |
|---|---|
| `instances` | project_id, kind (`chat` or `node`), title, model_id, has_private, has_untrusted, version, deleting |
| `epochs` | instance_id, number, reason, instruction_version_id, snapshot |
| `turns` | instance_id, seq, status, started_at, finished_at |
| `model_calls` | turn_id, epoch_id, model_id, instruction_version, status, stop_reason, error_kind, tokens, cost, price_id, times |
| `messages` | instance_id, turn_id, model_call_id, seq, role, complete, schema_version |
| `parts` | message_id, position, type, origin, authority, untrusted, private, body, file_hash, and the source of a quote |
| `queued_messages`, `queued_quotes` | instance_id, position, body, model_id, status (`waiting`, `held`), version |
| `replay_records` | model_call_id, format, body (compressed provider output) |
| `search_items`, `search` | Full-text index (FTS5) of titles and visible texts. Triggers keep it up to date |
| `manifests` | model_call_id, body |
| `tool_calls` | model_call_id, name, effect, status, duration |
| `approvals` | project_id, instance_id, tool, arguments (erased when it ends), effect, host, private, action_hash, status, expires_at |

- `queued_messages` survive a restart, but are then `held` until the user confirms.
- The UI creates the ID of each user message. Being unique, sending it twice cannot create two.
- `(instance_id, seq)` is unique, so messages cannot be duplicated or reordered.
- `snapshot` lists the memory and knowledge versions used in that epoch.
- `replay_records` is separate because it is large and rarely read.

### Factory

| Table | Main columns |
|---|---|
| `factories`, `factory_versions` | project_id, name; version, design (JSON) |
| `factory_runs` | factory_version_id, status, budget |
| `node_runs` | run_id, node_key, iteration, instance_id, status |
| `artifacts` | node_run_id, type, body, file_hash, untrusted, private |

Design versions never change, so every run can be traced to its exact design.

### Control and statistics

| Table | Main columns |
|---|---|
| `budgets` | scope (`turn`, `day`), max_cost (empty is no limit), max_calls. Nodes and runs come in milestone 9 |
| `spending` | turn_id, day, state (`reserved`, `settled`), cost. Reserved before each call, so that a crash still counts |
| `usage_history` | day, project_id, model_id, calls, errors, tokens, cost, has_maximum |
| `audit_log` | seq, time, actor, action, object_id, args_hash, prev_hash, hash |

Triggers stop any change or deletion in `audit_log`.

Statistics are calculated from `model_calls` and `tool_calls`. `usage_history` holds only totals, kept when conversations are deleted.

## 5. Deletion

1. The conversation is marked and disappears from every list. Its reply stops. A background task deletes what is marked, also after a restart, and then empties the write-ahead log, which can still have the text.
2. Totals are added to `usage_history`.
3. The user chooses whether to delete memories created by the conversation. Kept memories lose their link to it.
4. Deleting the instance removes everything below it.
5. Files with no remaining references are removed by a cleanup task.
6. The audit log keeps IDs and hashes only, never content.

In the test, deleting one 200-turn conversation took 0.1 s and left no orphan rows. Deleting a project with 100,000 turns in one step took 14 s and would block other writes, so **projects are deleted one conversation at a time** in the background.

Backups keep deleted content until they expire. The UI must say so.

## 6. Backups and migrations

- Daily backup with SQLite's backup API, never by copying the live file. Encrypted, with 7 daily and 4 weekly copies, together with the attachment files.
- The app only deletes backups made with its own key: the ones of another computer can be all that is left of it. A restore deletes none.
- A restore keeps the spending of the day, and turns off the automatic deletion of conversations until the user chooses it again.
- Each backup is checked with `quick_check`, and restoring is part of the tests.
- Schema changes are numbered migrations, each in one transaction, with a backup before.

## 7. Protection at rest

- **The target computer runs Windows.** Data goes in the user's local application data folder, never inside OneDrive.
- API keys: operating system key store (macOS Keychain, Windows Credential Store, Linux Secret Service [4]).
- Database and files: readable only by the user's account, and protected by the system's disk encryption (FileVault, BitLocker or LUKS).
- SQLCipher could encrypt the database itself. rusqlite supports it [2], but it adds a password or key to manage. It protects little against malware running as the same user.

## 8. Essential tests

- Kill the process during writes and streaming: no corruption, no repeated external action.
- 100 active conversations with the real writer queue.
- Deletion leaves no rows, index entries or files behind.
- Queries never return data from another project.
- Every migration runs on a copy of a real older database.
- Backup, restore and compare.

## 9. Decision

Agreed 2026-12-26: the system's disk encryption protects the database and files, and API keys stay in the system key store. The app checks at startup, where the system allows it, whether disk encryption is on, and warns if it is off.

**Next step:** [api-contract.md](api-contract.md).

## Sources

1. [SQLite: Write-Ahead Logging](https://www.sqlite.org/wal.html)
2. [rusqlite](https://github.com/rusqlite/rusqlite)
3. [Write contention with SQLx and SQLite](https://emschwartz.me/psa-write-transactions-are-a-footgun-with-sqlx-and-sqlite/)
4. [keyring crate](https://docs.rs/keyring/3.6.3)
