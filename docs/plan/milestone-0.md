# Milestone 0 Implementation Plan: Foundations and Risk Checks

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** An installable Windows desktop app that opens, stores data safely and is covered by CI, plus three written answers about the main technical risks.

**Architecture:** A Rust workspace with a small `store` crate (SQLite, one writer thread, reader pool) and a Tauri 2 app that exposes one command, `app_status`, to an Angular UI. TypeScript types are generated from Rust. Prototypes live on branches that are never merged; only their conclusions are.

**Tech Stack:** Rust, Tauri 2, Angular 22, Bootstrap 5, rusqlite, ts-rs, GitHub Actions.

**Spec:** [roadmap.md](roadmap.md) (milestone 0), [database-schema.md](../architecture/database-schema.md), [api-contract.md](../architecture/api-contract.md), [threat-model.md](../architecture/threat-model.md).

**Status:** approved 2026-12-27, in progress. Versions checked 2026-12-27.

## Global Constraints

- Code, comments, tests and docs in English. Code comments brief.
- Coverage at least 80% of lines in Rust and in the UI; CI fails below it.
- Target: Windows x64. Installer for the current user, no administrator rights.
- SQLite 3.51.3 or later, bundled. `journal_mode=WAL`, `synchronous=FULL`, `foreign_keys=ON`, `secure_delete=ON`, `busy_timeout=5000`. Tables are `STRICT`.
- Data folder: Tauri's `app_local_data_dir`, identifier `com.vibeharness.desktop`. Never a synced folder.
- No network port, no remote pages. Commands are declared explicitly in `AppManifest::commands`.
- Starting versions: Tauri 2.13, Angular 22.3, rusqlite 0.44, ts-rs 12, Bootstrap 5.3. Node 24. TypeScript and the test runner are the versions Angular 22 selects. Lockfiles are committed.
- GitHub Actions are pinned to a commit SHA, with read-only permissions by default.
- One pull request per task.
- Commits follow [commit-policy.md](../commit-policy.md): brief messages, the user is the only author, no co-author or tool attribution lines.

## Review Focus

1. The app is opened twice → the first window comes to the front; no second writer. (Task 4)
2. The database was created by a newer version → clear error, file untouched. (Task 2)
3. The database file is damaged → clear error with its path; never deleted or replaced. (Task 2)
4. The Windows user name has spaces or accents → everything works. (Task 2)
5. The process is killed while writing → confirmed data is still there at the next start. (Task 3)

## File Structure

```
Cargo.toml                 workspace, shared versions and lints
rust-toolchain.toml        exact Rust version, same in CI
deny.toml                  licenses, sources, known vulnerabilities
crates/store/src/
  lib.rs                   public interface
  open.rs                  open, settings, migrations, checks
  queue.rs                 job queue shared by writer and readers
  writer.rs                writer thread and grouped commits
  readers.rs               read-only pool
  error.rs                 StoreError
  migrations/001_init.sql
app/                       Tauri: main.rs, status.rs, build.rs, tauri.conf.json, capabilities/main.json
ui/                        Angular; generated types in src/app/generated/
.github/workflows/         ci.yml, and commits.yml (also runs when a title changes)
docs/                      specs, plan, decisions/
```

`domain`, `security`, `providers` and `engine` are created in the milestone that first needs them.

---

### Task 1: Repository and CI

**Files:** Create `Cargo.toml`, `deny.toml`, `README.md`, `.gitignore`, `.github/workflows/ci.yml`, `docs/` (copy of the design documents and `commit-policy.md`), `scripts/check-commits.sh` (from `plan/scripts/`), `crates/store/{Cargo.toml,src/lib.rs}`.

**Produces:** the workspace and a CI every later task must pass.

- [ ] **Step 0:** Before the first commit, set `user.name` and `user.email` in the clone, and add `.claude/settings.json` (local, not committed), both as in the commit policy. Check with `git log --format='%an <%ae>'` after the first commit.
- [ ] **Step 1:** Create the workspace with a `store` crate that only exposes `sqlite_version()`, because coverage cannot be measured on an empty crate. Shared lints: `unsafe_code = "forbid"`, Clippy warnings are errors.
- [ ] **Step 2:** Create `ci.yml`, run on pull requests and `main`:

| Job | System | Commands |
|---|---|---|
| `rust` | `windows-latest` | `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo llvm-cov --workspace --fail-under-lines 80` |
| `commits` | `ubuntu-latest` | `scripts/check-commits.sh "$BASE_SHA..$HEAD_SHA"` with `fetch-depth: 0`, and the same subject rules for the pull request title, passed as an environment variable and never inserted into the script |
| `supply-chain` | `ubuntu-latest` | `cargo deny check`, `cargo audit`, secret scan with gitleaks |

- [ ] **Step 3:** Write a `README.md` with setup on Windows: Rust MSVC, Microsoft C++ Build Tools, Node 24.
- [ ] **Step 4:** On a temporary branch, add a failing test and check that `rust` fails. Do the same with a commit that has a co-author line and check that `commits` fails. Remove the branch.
- [ ] **Step 5:** GitHub settings: squash merging only, with the pull request title as message. After the first merge, check the author and the Contributors page.
- [ ] **Step 6:** All jobs pass. Commit: `chore: set up workspace and CI`.

### Task 2: Open the database safely

**Files:** Create `crates/store/src/{open.rs,error.rs,migrations/001_init.sql}`; test `crates/store/tests/open.rs`.

**Produces:**
```rust
pub struct Store;                                   // Clone, Send, Sync
impl Store { pub fn open(path: &Path) -> Result<Store, StoreError>; }
pub enum StoreError {
    SchemaTooNew { found: usize, supported: usize },
    Corrupt { path: PathBuf },
    Io { path: PathBuf, source: std::io::Error },
    Sqlite(rusqlite::Error),
    Panicked,
    Closed,
}
```
Migration 001 creates `app_info(key TEXT PRIMARY KEY, value TEXT NOT NULL) STRICT`. Product tables arrive with their milestones.

- [ ] **Step 1: Write the failing tests**

| Test | Asserts |
|---|---|
| `applies_required_settings` | `journal_mode` is `wal`, `synchronous` is 2, `foreign_keys` is 1, `secure_delete` is 1, `busy_timeout` is 5000 |
| `bundled_sqlite_is_recent` | `rusqlite::version_number() >= 3_051_003` |
| `reopening_keeps_data` | a value in `app_info` survives closing and opening |
| `rejects_newer_schema` | with `user_version = 999`: `SchemaTooNew { found: 999, supported: 1 }`, and the file bytes are unchanged |
| `reports_damaged_file` | a file of 8 KB of zeros after a wrong header: `Corrupt` with that path, and the file still exists unchanged |
| `opens_path_with_spaces_and_accents` | works in a folder named `José Pérez ñ` |
| `reports_unusable_folder` | when the parent path is a file: `Io` with that path |

- [ ] **Step 2:** Run `cargo test -p store --test open`. Expected: does not compile, `Store` is missing.
- [ ] **Step 3:** Implement `Store::open`. Read `user_version` through a read-only connection **before** changing any setting, so a newer file is not modified. Detect damage by reading the schema. Do not run `quick_check` at every start, because it is slow on large databases; it belongs to backups (milestone 3).
- [ ] **Step 4:** Run the tests. Expected: 7 passed.
- [ ] **Step 5:** Commit: `feat(store): open and migrate the database safely`.

**Changes made while building:** migrations run in a small loop of our own, because `rusqlite_migration` 2.9 does not support rusqlite 0.44. `Panicked` and `Closed` arrive with task 3, which is the first to use them. Tests were also added for a damaged schema, a newer schema that this version cannot read, a folder in place of the file, a lost main file with a remaining WAL, a disk without WAL support, recovery after a crash, and an interrupted first start.

### Task 3: One writer, many readers

**Files:** Create `crates/store/src/{queue.rs,writer.rs,readers.rs}`; tests `crates/store/tests/{concurrency.rs,crash.rs}`.

**Consumes:** `Store::open`.

**Produces:**
```rust
impl Store {
    pub async fn write<T, F>(&self, f: F) -> Result<T, StoreError>
        where T: Send + 'static, F: FnOnce(&Connection) -> Result<T, StoreError> + Send + 'static;
    pub async fn read<T, F>(&self, f: F) -> Result<T, StoreError>
        where T: Send + 'static, F: FnOnce(&Connection) -> Result<T, StoreError> + Send + 'static;
    pub async fn close(&self);
}
```

**Behavior:** one dedicated thread owns the writing connection. The queue holds up to 1,024 jobs; when full, callers wait. Up to 64 waiting jobs share one commit. Each job runs in its own savepoint, so a failed job does not affect the others. `write` returns only after the commit. Four read-only connections.

- [ ] **Step 1: Write the failing tests**

| Test | Asserts |
|---|---|
| `concurrent_writes_all_arrive` | 100 tasks with 50 writes each: 5,000 rows, no error |
| `failed_job_does_not_affect_others` | in one batch, the failing job returns its error and leaves no row; the rest are saved |
| `panicking_job_does_not_stop_the_writer` | returns `Panicked`; the next write works |
| `readers_do_not_wait_for_a_slow_writer` | while a write is running, a read finishes without waiting for it |
| `readers_cannot_write` | an `INSERT` inside `read` returns an error |
| `close_finishes_pending_writes` | 100 queued writes are saved; later calls return `Closed` |
| `confirmed_writes_survive_a_kill` | the helper prints a number after each confirmed write; the test kills it after 200, reopens, and finds every printed number and `quick_check` = `ok` |

- [ ] **Step 2:** Run `cargo test -p store`. Expected: the new tests do not compile.
- [ ] **Step 3:** Implement both modules.
- [ ] **Step 4:** Run the tests 10 times to detect unstable ones. Expected: always pass.
- [ ] **Step 5:** Commit: `feat(store): add single writer and reader pool`.

**Changes made while building:** the crash test starts itself again as the process to kill, so no helper program is shipped. `close` cannot fail. All queries of one `read` see the same moment of the database. If SQLite undoes a whole shared transaction (for example, disk full), every job in it gets an error, and the jobs that had not run yet continue in a new one. A commit hook stops a job from saving anything outside the shared commit.

### Task 4: Desktop app with Angular

**Files:** Create `app/` and `ui/` as in the file structure; modify `ci.yml`.

**Consumes:** `Store::{open, write, read, close}`.

**Produces:** command `app_status() -> Result<AppStatus, AppError>`, with types exported by `ts-rs` to `ui/src/app/generated/`:
```rust
pub struct AppStatus { pub app_version: String, pub sqlite_version: String, pub starts: u32 }
pub struct AppError { pub code: String, pub message: String, pub retryable: bool }
```

- [ ] **Step 1: Write the failing Rust tests** for the functions behind the command: `starts_counts_each_launch` (1, then 2 after reopening) and `store_errors_have_stable_codes` (`SchemaTooNew` → `database_too_new`, `Corrupt` → `database_damaged`, `Io` → `database_unavailable`).
- [ ] **Step 2: Write the failing UI tests** for `StatusComponent`, with the command replaced by a fake: shows version and start count; shows a readable message for each of the three error codes; shows a loading state.
- [ ] **Step 3:** Create the Tauri app and the Angular app (standalone components, strict mode, Bootstrap styles). Implement until both sets pass.
- [ ] **Step 4: Security settings**
  - Content Security Policy: `default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; connect-src ipc: http://ipc.localhost; object-src 'none'; frame-src 'none'; base-uri 'none'`.
  - `AppManifest::commands(&["app_status"])`; `capabilities/main.json` grants only that command to the window `main`.
  - Navigation to any other address is blocked. Developer tools only in debug builds.
  - A test reads the configuration files and fails if the policy or the permissions become wider.
- [ ] **Step 5:** Add the single-instance plugin, registered first. Its callback shows and focuses the `main` window.
- [ ] **Step 6:** If the database cannot open, the window still opens and shows the error and the file's location. The app never deletes the file.
- [ ] **Step 7:** Add to CI: job `ui` (`npm ci`, lint, `ng test` with 80% `coverageThresholds`, `npm audit --audit-level=high`) and a check that generated types have no pending changes (`git diff --exit-code ui/src/app/generated`).
- [ ] **Step 8:** Commit: `feat(app): show application status in a Tauri window`.

**Changes made while building:** the interface texts are in Spanish, the user's language. New windows and downloads are blocked too, and `freezePrototype` is on. `cargo deny` only checks the crates used on Windows. `cargo audit` no longer fails on unmaintained crates, because it also counts Linux-only ones; `cargo deny` still does it for Windows. The single-instance plugin was replaced with our own named pipe (`app/src/single_instance.rs`), because its Linux part needs a `zbus` version with a known flaw (RUSTSEC-2026-0724) and two unmaintained crates.

### Task 5: Installer and check on the real computer

**Files:** Modify `app/tauri.conf.json`; create `.github/workflows/installer.yml`, `scripts/test-installer.ps1`, `docs/install.md`.

- [ ] **Step 1:** Configure the NSIS installer with `installMode: currentUser`. If the app cannot start at all, show a native message instead of ending silently.
- [ ] **Step 2:** Add a CI job, started by hand or when the installer changes, that builds the installer, keeps it 7 days and publishes its SHA-256.
- [ ] **Step 3:** In CI: install silently, start the app, check that the process lives for 10 seconds and the database exists, start it again and check there is still one process, uninstall and check that the user's data is kept.
- [ ] **Step 4: With the user, on their computer:** install, open, close, open twice, uninstall. Record in `docs/install.md` any Windows warning, and whether Smart App Control is on.
- [ ] **Step 5:** Commit: `build: add Windows installer`.

### Task 6: Prototype — sandbox on Windows

**Question:** can we run commands written by a model on this computer without risking it? Limit: one working session per option.

**Options:** (A) Anthropic's `sandbox-runtime` for Windows; (B) commands inside WSL2 with `bubblewrap`; (C) Windows' own isolation (AppContainer with a job object).

- [ ] **Step 1:** Write one attack script and run it with each option, in a test folder with invented data only:

| Attempt | Expected |
|---|---|
| Read a file outside the allowed folder, directly and through a link | Blocked |
| Write outside the allowed folder | Blocked |
| Connect to the internet, the local network and `127.0.0.1` | Blocked |
| Read the Windows Credential Store | Blocked |
| Leave a process running after the time limit | All processes ended |
| Use more memory than allowed | Stopped |
| Run `git`, `python`, `node` and `cargo` inside the folder | Works |

- [ ] **Step 2:** Also measure start time, whether it needs administrator rights, and what must be installed.
- [ ] **Step 3:** Write `docs/decisions/0001-windows-sandbox.md`: results, choice and reason. **An option with any failed block is rejected.** If all are rejected, version 1 has no command execution.

Options A and C can start in CI. Option B needs the user's computer. Nothing is installed there without asking first.

### Task 7: Prototype — node editor

**Question:** Foblex Flow or `@swimlane/ngx-graph`?

- [ ] **Step 1:** Build the same screen with both, inside the Tauri window: 50 boxes and 80 connections; drag, connect, delete, zoom, undo; reject an invalid connection; save to JSON and load it again.
- [ ] **Step 2:** Compare: smoothness while dragging (target 50 frames per second or more), keyboard use, work needed for each feature, maintenance and license.
- [ ] **Step 3:** Write `docs/decisions/0002-node-editor.md` with screenshots and the choice.

### Task 8: Prototype — Gemini without storage

**Changed on 2026-12-27:** the user chose to run this test with Mistral first. Result: [ADR-0003](../decisions/0003-mistral-api.md). The Gemini test below waits for a key and is needed in milestone 4.

**Question:** with `store=false`, do tools and caching work in the Interactions API, or do we use `generateContent`?

**Needs:** a Gemini API key from the user, kept as a secret, never in chat or in the repository. Does not block the other tasks; its result is needed in milestone 4.

- [ ] **Step 1:** With invented data and a spending limit of 1 USD, run on both APIs: a tool call with its result over three turns, two parallel calls, and the same long prefix sent five times.
- [ ] **Step 2:** Record errors, whether thought signatures are accepted, and cached tokens reported.
- [ ] **Step 3:** Write the choice in `docs/decisions/`.

---

## Done when

- [ ] The app installs and opens on the user's computer, twice in a row, with one process.
- [ ] CI passes, with coverage of 80% or more in Rust and UI.
- [ ] The three decisions are written. The Gemini one may wait for its key.
- [ ] The threat model is reviewed with what the sandbox prototype showed.
- [ ] Demo to the user and their approval before milestone 1.

**Order:** 1 → 2 → 3 → 4 → 5. Tasks 6, 7 and 8 are independent; 7 needs task 4.

## What we need from the user

1. An empty private repository named `vibeharness`, with the Claude GitHub App allowed on it.
2. Time to install and try the app (task 5) and to allow the sandbox test (task 6).
3. A Gemini API key, later and only for task 8.
