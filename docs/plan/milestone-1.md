# Milestone 1 Implementation Plan: Security

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** The protections that every later feature uses, each one tested by attacking it: keys, network, permissions, approvals, spending limits, records and a protected window.

**Architecture:** Two new crates. `domain` holds the rules as pure code, without dependencies on the other crates. `security` holds the key store and the only network exit. `store` gains the tables for approvals, limits and the audit log, and writes each change together with its audit entry. The Tauri app gains a second, protected window. There are no models or tools yet, so the tests use simulated ones.

**Tech Stack:** Rust 1.101, Tauri 2.13, Angular 22, rusqlite, reqwest with rustls, `keyring-core`, `cap-std`, `marked`.

**Spec:** [roadmap.md](roadmap.md) (milestone 1), [threat-model.md](../architecture/threat-model.md), [api-contract.md](../architecture/api-contract.md), [database-schema.md](../architecture/database-schema.md).

**Status:** finished. Approved by the user on 2026-12-27, and its demo on 2026-12-28.

## Global Constraints

- The constraints of [milestone-0.md](milestone-0.md) still apply: test first, 80% of lines, `unsafe` forbidden, no network port, pinned Actions, brief code comments, texts of the interface in Spanish, one pull request per task.
- **No unmaintained or deprecated library.** `cargo deny` and `cargo audit` pass without new exceptions.
- IDs are UUIDv7 text, times are UTC milliseconds, money is integer millionths of a US dollar. Tables are `STRICT`.
- Everything is **denied by default**: an unknown tool, address, window or command is refused.
- Every refusal has a stable error code. No error, log or audit entry contains a key, a prompt or the arguments of a tool.
- Only `security` may open network connections. A lint enforces it (Task 6).

**New libraries,** checked on 2026-12-27:

| Library | Version | Last release | For |
|---|---|---|---|
| `keyring-core` and `windows-native-keyring-store` (without `search`) | 1.1 | 2026-12, 2026-05 | Windows Credential Store. The `keyring` crate now only wraps these two |
| `zeroize` | 1.9 | 2026-11 | Erase keys from memory |
| `reqwest` with `rustls`, without `system-proxy` | 0.13 | 2026-09 | HTTPS. Already in the lockfile through Tauri |
| `sha2`, `uuid`, `url` | 0.11, 1.30, 2.5 | 2026-11, 2026-12, 2026-11 | Hashes, IDs, addresses. Already in the lockfile |
| `cap-std` | 4.0 | 2026-08 | Open files only inside one folder |
| `marked` | 18.4 | 2026-12 | Read Markdown. No dependencies |
| `open`, with `shellexecute-on-windows` | 5.4 | 2026-10 | Open links in the browser. The Tauri plugin for this brings back the `zbus` 5 removed in milestone 0 |
| `rcgen`, with `aws_lc_rs`, and `tokio-rustls` | 0.14, 0.26 | 2026-12, 2026-09 | Only in tests |

## Dependency Review

Asked by the user. Done on 2026-12-27 over the lockfiles: 395 Rust crates, 231 of them used on Windows; 52 more from this plan; and 562 npm packages, 9 of them in the app's dependencies. Compared with crates.io, npm and the RustSec advisories.

- **Direct dependencies:** all in their latest stable version, except three: `tokio` has a patch from today, TypeScript stays at 6.0 because Angular 22 does not accept 7, and Node 24 went into maintenance in October (Task 0).
- **Rust:** none withdrawn, unmaintained or with a known flaw, on any system.
- **npm:** 0 known flaws and one deprecated package, `dts-resolver`. It comes with Angular's own build tool, in its latest version, and is not part of the app. Only Angular can replace it.
- **Behind by a major version, through others:** for example `schemars` 0.8 and `windows` 0.62, which Tauri chooses. They have no advisories.
- **Old but not withdrawn:** 15 small Rust crates used now have had no release since mid 2024, for example `fnv`. They are finished pieces, not marked as unmaintained. `cap-std` adds two (`maybe-owned`, `ambient-authority`).
- **Avoided:** the Tauri plugin that opens links (it brings `zbus` 5), `keyring` (a wrapper), `proptest` (old pieces; a complete loop does the same here) and `ng-bootstrap` (it needs Popper, without releases since 2023; Bootstrap also asks for it, but we only use its styles, so it is not in the app). For menus and dialogs use Angular's own CDK.

**Not checked:** whether the repository of each indirect library is archived.

## Review Focus

1. The user presses Enter or clicks just as an approval appears → nothing is approved by accident. (Task 9)
2. The same approval is used twice, or two tasks use it at once → it works once. (Task 3)
3. An address changes its IP between the check and the connection → the checked IP is the one used. (Task 6)
4. The app is killed after reserving money for a call → that money still counts as spent. (Task 4)
5. A key has spaces or a line break from copying it → the ends are trimmed; if anything else is odd, it is refused without showing it. (Task 5)

## File Structure

```
crates/domain/src/
  lib.rs            ids and Micros (money)
  labels.rs         Labels: private, untrusted
  action.rs         Tool, Action, Effect, action_hash
  permissions.rs    decide()
  host.rs           Host: normalized domain name
crates/store/src/
  audit.rs          append, verify, list
  approvals.rs      request, decide, consume
  domains.rs        allowed domains per project
  budgets.rs        limits, reserve, settle
  migrations/002_security.sql
crates/security/src/
  secret.rs         Secret
  keys.rs           KeyStore, WindowsKeys, MemoryKeys
  network/          address.rs (rules for IPs and addresses), exit.rs (Exit)
  files.rs          Root
app/src/
  log.rs            technical log
  windows.rs        create both windows
  protected.rs      commands of the protected window
  attacks.rs        attack kit, only with the feature `attacks`
app/capabilities/   main.json, protected.json
ui/src/app/
  protected/        approvals, keys, domains, limits
  shared/safe-text/ Markdown without HTML
docs/security/coverage.md   each threat with its tests or its milestone
```

`domain` depends on no other crate of ours, `store` on `domain`, `security` on `domain`, and `app` on all three.

---

### Task 0: Keep dependencies current

**Files:** Modify `ui/package.json`, `.github/workflows/{ci.yml,installer.yml}`, `README.md`. Create `ui/.npmrc`, `ui/scripts/check-deprecated.mjs` and its test.

- [x] **Step 1:** Move Node from 24 to 26, the version with active support until October 2027. New versions of libraries wait 7 days, except security fixes, because a stolen account is usually noticed in that time. The Rust updates found in the review came out on 2026-12-27, so they wait.
- [x] **Step 2: Failing test** of the script with an invented lockfile and registry: a deprecated package is named, and without one there are no problems.
- [x] **Step 3:** Write the script. It asks npm about each package in the lockfile, because the lockfile does not learn about later changes. It has one exception with its reason, `dts-resolver`; an exception that is no longer needed also fails. Add it to the job `ui`.
- [x] **Step 4:** Run CI every Monday too, so that a new advisory appears even without changes.
- [x] **Step 5:** CI passes. Commit `build: move to Node 26 and check deprecated packages`.

### Task 1: Labels and permission rules

**Files:** Create `crates/domain/{Cargo.toml,src/lib.rs,src/labels.rs,src/action.rs,src/permissions.rs,src/host.rs}`.

**Interfaces — produces:**

```rust
pub struct Labels { pub private: bool, pub untrusted: bool }
impl Labels { pub fn join(self, other: Labels) -> Labels }   // a label never clears

pub struct Host(String);                                     // lowercase ASCII, no port
impl Host { pub fn parse(text: &str) -> Result<Host, InvalidHost> }

pub enum Effect { Inside, SendOut { host: Host }, ChangeOutside }
pub struct Action { pub project_id: Id, pub instance_id: Id, pub tool: String, pub arguments: String, pub effect: Effect }
impl Action { pub fn hash(&self) -> ActionHash }             // SHA-256 of all the fields

pub enum Mode { Deny, Ask, Allow }
pub enum Decision { Allow, Ask(Reason), Deny(Reason) }
pub struct Rules<'a> { pub mode: Option<Mode>, pub allowed_hosts: &'a [Host] }
pub fn decide(action: &Action, labels: Labels, rules: &Rules) -> Decision
```

The effect comes from the registered tool, in code. It never comes from the model.

`decide` applies the first line that matches:

| Case | Decision |
|---|---|
| The tool has no mode in the project, or `Deny` | `Deny(ToolNotAllowed)` |
| Mode `Ask` | `Ask(ToolAsks)` |
| Private label and `ChangeOutside` | `Ask(PrivateData)` |
| Private label and `SendOut` to a host that is not allowed | `Ask(PrivateData)` |
| Anything else | `Allow` |

- [x] **Step 1: Failing tests** in each module:
  - `labels_never_clear`: for the four combinations, `a.join(b)` has a label if `a` or `b` has it.
  - `decide_follows_the_table`: one assertion per row, plus: an allowed host does not permit `ChangeOutside`; `untrusted` alone changes nothing; an allowed `example.com` does not permit `api.example.com` or `example.com.evil.net`.
  - `private_data_never_leaves_without_asking`: go through every combination of labels, mode, effect and allowed host; with `private`, an effect other than `Inside` and no allowed host, `decide` never returns `Allow`.
  - `host_is_normalized`: `Example.COM.` → `example.com`; `mañana.es` → `xn--maana-pta.es`; refused: empty, `1.2.3.4`, `[::1]`, `2130706433`, `a b`, `*.example.com`, `example.com:8080`, `user@example.com`, `localhost`, `printer` (one label).
  - `hash_changes_with_every_field`: changing any field changes the hash; `("ab", "c")` and `("a", "bc")` in neighboring fields give different hashes.
- [x] **Step 2:** `cargo test -p domain` → the tests fail because the functions are not written.
- [x] **Step 3: Implement.** The hash writes the length of each field before its bytes. `Host` uses `url::Host::parse` and accepts only domains.
- [x] **Step 4:** `cargo test -p domain` → PASS. Commit `feat(domain): add labels and permission rules`.

### Task 2: Audit log and technical log

**Files:** Create `crates/store/src/audit.rs`, `crates/store/src/migrations/002_security.sql`, `app/src/log.rs`. Modify `crates/store/src/{lib.rs,open.rs}`, `app/src/lib.rs`.

**Migration 002** creates every table of this milestone:

| Table | Columns |
|---|---|
| `projects` | id, name, created_at. One row, "Personal"; milestone 3 adds the rest |
| `tool_permissions` | project_id, tool, mode |
| `allowed_domains` | project_id, host, created_at |
| `approvals` | id, project_id, instance_id, tool, arguments, effect, host, private, action_hash, status, created_at, expires_at |
| `budgets` | scope (`turn`, `day`), max_cost, max_calls |
| `spending` | id, turn_id, day, state (`reserved`, `settled`), cost, created_at |
| `audit_log` | seq, time, actor, action, object_id, args_hash, prev_hash, hash |

`audit_log` has triggers that refuse `UPDATE` and `DELETE`.

**Interfaces — produces:**

```rust
pub enum Actor { User, Model, Harness }
pub struct Entry { pub actor: Actor, pub action: &'static str, pub object_id: Option<String>, pub args_hash: Option<ActionHash> }
pub fn append(connection: &Connection, entry: &Entry) -> Result<(), StoreError>   // in the caller's transaction
pub fn verify(connection: &Connection) -> Result<Integrity, StoreError>           // Intact { entries } | Broken { seq }

// app/src/log.rs: one JSON line per event
pub enum Value { Number(i64), Code(&'static str) }   // Id when something needs it
pub fn write(level: Level, event: &'static str, fields: &[(&'static str, Value)])
```

- [x] **Step 1: Failing tests:**
  - `each_entry_seals_the_previous_one`: three entries → `Intact { entries: 3 }`.
  - `a_changed_entry_is_found`: with the triggers removed through a second connection, change the action of entry 2 → `Broken { seq: 2 }`; delete entry 2 → `Broken { seq: 3 }`.
  - `entries_cannot_be_changed_or_deleted`: `UPDATE` and `DELETE` fail.
  - `an_entry_is_saved_with_its_change_or_not_at_all`: a `Store::write` that appends and then fails leaves no entry.
  - `a_milestone_0_database_is_migrated`: a file from version 1 opens, keeps its `starts` and has the new tables.
  - `log_rotates`: with a limit of 1 KB in the test, there are never more than 5 files.
  - `a_panic_logs_its_place_but_not_its_text`: a panic with the text `INVENTED-SECRET` leaves the file and line in the log, not the text.
- [x] **Step 2:** Run them → FAIL.
- [x] **Step 3: Implement.** The hash covers `prev_hash` and all the columns, with lengths. The technical log goes in `logs\` inside the data folder, 5 files of 1 MB. `Value` has no variant for free text, so private data cannot be written by mistake.
- [x] **Step 4:** Tests → PASS. At start the app runs `verify` and logs the result; the status screen shows a warning if it is broken. Commit `feat(store): add an audit log that shows changes`.

**Limit, to write in the threat model:** the chain shows accidental changes, partial edits and edits made without redoing it. Someone with full access to the file can rebuild the whole chain, or cut its end.

### Task 3: Approvals and allowed domains

**Files:** Create `crates/store/src/{approvals.rs,domains.rs}`.

**Interfaces — consumes:** `Action`, `Host`, `audit::append`. **Produces:**

```rust
pub enum Choice { AllowOnce, AllowDomain, Deny }
impl Store {
  pub async fn request_approval(&self, action: Action, labels: Labels, now: Millis) -> Result<Approval, StoreError>;
  pub async fn pending_approvals(&self, now: Millis) -> Result<Vec<Approval>, StoreError>;
  pub async fn decide_approval(&self, id: Id, hash: ActionHash, choice: Choice, now: Millis) -> Result<(), ApprovalError>;
  pub async fn consume_approval(&self, id: Id, action: &Action, now: Millis) -> Result<(), ApprovalError>;
  pub async fn allowed_hosts(&self, project_id: Id) -> Result<Vec<Host>, StoreError>;
  pub async fn save_allowed_hosts(&self, project_id: Id, hosts: Vec<Host>) -> Result<(), StoreError>;
}
// ApprovalError: Expired, NotFound, NotPending, ActionChanged, DomainNotApplicable, Store(..)
```

**Times:** a request waits up to 24 hours, so the user can be away. Once approved, it must be used within 60 seconds.

- [x] **Step 1: Failing tests:**
  - `an_approval_works_once`: request, allow, consume → `Ok`; consume again → `NotPending`.
  - `two_uses_at_the_same_time_give_one_success`: 20 tasks consume the same approval → exactly one `Ok`.
  - `a_changed_action_is_refused`: consume with one more space in `arguments` → `ActionChanged`, and the approval is no longer valid.
  - `decide_needs_the_hash_that_was_shown`: another hash → `ActionChanged`, still pending.
  - `old_requests_expire`: at 24 h → `Expired`; approved and consumed after 61 s → `Expired`.
  - `denied_stays_denied`: consume → `NotPending`.
  - `allow_domain_saves_only_that_host`: the host appears in `allowed_hosts` of that project and not of another; with `ChangeOutside` → `DomainNotApplicable`.
  - `every_step_is_in_the_audit_log`: request, decision and use leave three entries with actor and hash, and `arguments` in none.
- [x] **Step 2:** Run them → FAIL.
- [x] **Step 3: Implement.** `consume` is one conditional `UPDATE` on the single writer. When an approval ends, its `arguments` are erased and the hash stays.
- [x] **Step 4:** Tests → PASS. Commit `feat(store): add approvals that work once`.

### Task 4: Spending limits

**Files:** Create `crates/store/src/budgets.rs`.

**Interfaces — produces:**

```rust
pub struct Limits { pub turn_cost: Micros, pub turn_calls: u32, pub day_cost: Micros }
impl Store {
  pub async fn limits(&self) -> Result<Limits, StoreError>;
  pub async fn save_limits(&self, limits: Limits) -> Result<(), StoreError>;
  /// Before a call, with the highest cost it can have.
  pub async fn reserve(&self, turn_id: Id, max_cost: Micros, now: Millis) -> Result<Reservation, BudgetError>;
  /// After it, with the real cost.
  pub async fn settle(&self, reservation: Reservation, cost: Micros) -> Result<(), StoreError>;
}
// BudgetError: Exceeded { scope, limit, used }, Store(..)
```

**Starting limits:** 1 USD and 25 calls per turn, 5 USD per day. The user can change them. Limits per node and run arrive with the factory (milestone 9). (Optional and off since 2026-12-28.)

- [x] **Step 1: Failing tests:**
  - `a_loop_is_stopped`: reserve and settle calls at zero cost → number 26 of a turn fails with `Exceeded { scope: TurnCalls, .. }`.
  - `calls_at_the_same_time_cannot_pass_the_limit`: 50 tasks reserve 1 USD each in different turns, with 5 USD per day → exactly 5 succeed.
  - `a_smaller_real_cost_frees_the_rest`: reserve 1 USD, settle 0.10 USD → 4.90 USD left.
  - `a_larger_real_cost_counts_in_full`.
  - `a_reservation_survives_a_crash`: reserve, open the database again → it still counts at its highest cost.
  - `the_day_is_the_local_one`: spending of another local day does not count.
  - `sums_cannot_overflow`: `Micros::MAX` is refused, without panic.
- [x] **Step 2:** Run them → FAIL. **Step 3:** Implement: the check and the insertion go in one `Store::write`; changes of limits go to the audit log.
- [x] **Step 4:** Tests → PASS. Commit `feat(store): add spending limits`.

### Task 5: API keys

**Files:** Create `crates/security/{Cargo.toml,src/lib.rs,src/secret.rs,src/keys.rs}`.

**Interfaces — produces:**

```rust
pub struct Secret(Zeroizing<String>);     // no Display, Serialize or Clone; Debug prints "***"
impl Secret { pub fn parse(text: String) -> Result<Secret, InvalidKey>; pub(crate) fn expose(&self) -> &str }

pub trait KeyStore: Send + Sync {
  fn set(&self, provider: &str, host: &Host, key: Secret) -> Result<(), KeyError>;
  /// Only returns the key if `host` is the one it was saved with.
  fn get(&self, provider: &str, host: &Host) -> Result<Secret, KeyError>;
  fn host(&self, provider: &str) -> Result<Option<Host>, KeyError>;
  fn delete(&self, provider: &str) -> Result<(), KeyError>;
}
pub struct WindowsKeys { app: &'static str }  // entry "<app>/<provider>"; the demo has its own
pub struct MemoryKeys;                    // for tests
// KeyError: Missing, WrongHost, InvalidProvider, Unavailable
```

The host is saved inside the credential, next to the key. Changing the address of a provider in the database therefore cannot send the key elsewhere (S3).

- [x] **Step 1: Failing tests:**
  - `a_secret_is_never_printed`: `{:?}` of the secret, of a structure that holds it and of each error do not contain `INVENTED-KEY`.
  - `odd_keys_are_refused`: the ends are trimmed; empty, inner spaces, line breaks, characters that are not visible ASCII and more than 1,024 characters → `InvalidKey`, without the text.
  - `a_key_only_goes_to_its_host`: saved for `api.example.com`; `get` for `evil.example.net` → `WrongHost`.
  - The same tests of saving, replacing and deleting for `MemoryKeys` and, on Windows, for the real store with an entry with a random name that the test deletes.
- [x] **Step 2:** Run them → FAIL. **Step 3:** Implement. The credential stays on this computer (persistence `Local`), so it does not travel with a company profile.
- [x] **Step 4:** Tests → PASS. Commit `feat(security): keep API keys in Windows`.

### Task 6: The only network exit

**Files:** Create `crates/security/src/network/{mod.rs,address.rs,exit.rs}`, `clippy.toml`.

**Interfaces — consumes:** `KeyStore`, `Host`. **Produces:**

```rust
pub fn is_public(ip: IpAddr) -> bool;
pub fn check_url(url: &str) -> Result<(Url, Host), Blocked>;   // compare the Host: Url keeps a final dot

pub enum Auth { Bearer, Header(&'static str) }
pub enum Purpose { Provider { id: String, auth: Auth }, Tool { approved_host: Host } }
pub struct Request { pub purpose: Purpose, pub method: Method, pub url: String, pub headers: HeaderMap, pub body: Vec<u8> }
impl Exit {
  pub fn new(keys: Arc<dyn KeyStore>, limits: NetworkLimits) -> Result<Exit, NetworkError>;
  pub async fn send(&self, request: Request) -> Result<Response, NetworkError>;   // body as a limited stream
}
// Blocked: Invalid, NotHttps, HasUser, Port, Host, NotApproved, InternalAddress
// NetworkError: Blocked(..), Key(..), Header, Timeout, TooLarge, Unreachable, Failed
```

**Rules:** HTTPS on port 443 only; no user or password in the address; no redirects: a 3xx is returned as it is; no system proxy, cookies or `Referer`; 10 s to connect; the size limit counts the bytes received. Only `Purpose::Provider` adds a key, as a sensitive header.

**Refused addresses:** IPv4 private, loopback, link-local, shared (`100.64/10`), documentation, benchmark, multicast and reserved ranges. In IPv6, everything outside `2000::/3`, plus documentation, Teredo and 6to4.

Local models such as Ollama need an exception for one exact address of this computer. It is designed in milestone 4.

- [x] **Step 1: Failing tests:**
  - `internal_addresses_are_refused`: a table with one address of each range, and also `::ffff:127.0.0.1`, `64:ff9b::7f00:1`, `169.254.169.254`, `0.0.0.0`; allowed: `1.1.1.1`, `2606:4700:4700::1111`.
  - `disguised_addresses_are_refused`: `https://2130706433/`, `https://0x7f.1/`, `https://127.1/`, `https://[::1]/`, `http://example.com/`, `https://a@example.com/`, `https://example.com:8443/`, `file:///c:/x`.
  - `the_checked_ip_is_the_one_used`: a resolver that answers a public IP first and `127.0.0.1` later → no connection to a local listener. A name with one public and one internal IP → refused.
  - Against a local HTTPS server with a test certificate, where only the test accepts its IP: `redirects_are_not_followed` (302 to another host → 302 returned, the second server sees 0 connections), `a_large_answer_is_cut`, `a_slow_answer_ends`, `an_unknown_certificate_is_refused`.
  - `the_key_only_goes_to_its_provider`: the server sees the header with `Provider`; with `Tool` it sees no key.
  - `errors_show_no_address_details`: errors contain neither the path nor the query of the URL.
- [x] **Step 2:** Run them → FAIL.
- [x] **Step 3: Implement.** A resolver of our own gives `reqwest` only the addresses that passed `is_public`; it connects to those and does not resolve again. Addresses written as an IP are refused before, by `Host`.
- [x] **Step 4:** `clippy.toml` forbids `reqwest::Client`, `std::net::TcpStream`, `std::net::UdpSocket`, `tokio::net::TcpStream` and `std::process::Command`, with an exception written in the code of `network` and of tests. Check it: a `std::net::TcpStream` in `app` makes Clippy fail; remove it.
- [x] **Step 5:** Tests → PASS. Commit `feat(security): add the only network exit`.

### Task 7: Files inside one folder

**Files:** Create `crates/security/src/files.rs`.

**Interfaces — produces:**

```rust
pub struct Root(cap_std::fs::Dir);
impl Root {
  pub fn open(folder: &Path) -> io::Result<Root>;
  pub fn read(&self, path: &str, max_bytes: u64) -> Result<Vec<u8>, FileError>;
  pub fn write(&self, path: &str, content: &[u8]) -> Result<(), FileError>;
}
// FileError: Outside, InvalidName, TooLarge, NotFound, Io
```

- [x] **Step 1: Failing tests,** with `INVENTED-SECRET` in a file next to the root:
  - `paths_cannot_leave_the_root`: `../secret.txt`, `a/../../secret.txt`, `C:\Windows\win.ini`, `C:secret.txt`, `\\127.0.0.1\share\x`, `\\?\C:\x`, `/etc/passwd` → refused.
  - `links_cannot_leave_the_root`: a junction to the folder outside (Windows) and a symbolic link (Linux) → refused for reading and writing.
  - `windows_names_are_refused`: `CON`, `nul.txt`, `file.txt:hidden`, `name.`, `name ` → `InvalidName`.
  - `normal_paths_work`: `notes/año 1.txt` is written and read; a larger file than the limit → `TooLarge`.
- [x] **Step 2:** Run them → FAIL. **Step 3:** Implement: the name rules first, then `cap-std`, which opens each part of the path without leaving the folder. **Step 4:** Tests → PASS. Commit `feat(security): open files only inside a folder`.

### Task 8: The protected window

**Files:** Create `app/src/{commands,windows}.rs`, `scripts/inspect-app.mjs` (checks both windows of the installed app in CI), `app/capabilities/protected.json`, `ui/src/app/protected/protected.component.*`. Modify `app/{build.rs,tauri.conf.json,src/lib.rs,tests/security_config.rs}`, `ui/src/app/app.ts`.

**Interfaces — produces:** `src/commands.rs` with the list of commands, read by `build.rs` and the tests; command `protected_open { section }` for the main window, with `section` one of `approvals`, `keys`, `domains`, `limits`; `windows::open_protected(app: &AppHandle, section: Section) -> tauri::Result<()>`.

**The two windows load the same program, so injected code in the main one must find nothing to share:**

| Protection | Against |
|---|---|
| Its own private browser profile (`data_directory` and `incognito`), deleted on closing | Storage, cache, `BroadcastChannel` and service workers prepared by the main window |
| `worker-src 'none'`, `form-action 'none'` and `frame-ancestors 'none'` in the policy of both | Service workers, forms and frames |
| The core passes the section when it creates the window. No text from the main window arrives | A false message inside the protected window |
| One protected window at a time, owned by the main one, with the fixed title "vibeHarness: ventana protegida" | Hiding it or opening many |
| No links, images, Markdown or navigation in it | Content that misleads |

- [x] **Step 1: Failing tests:**
  - `each_window_has_exactly_its_commands` in `security_config.rs`: `main.json` allows `app_status` and `protected_open`; `protected.json` allows only the commands of the protected window; no window uses `*`.
  - `every_command_belongs_to_one_window`: with Tauri's test runtime and the real configuration, call every command of `build.rs` from both windows and from an unknown one; the answer matches one table in the test. A new command without a row makes it fail.
  - `the_policy_is_the_reviewed_one`: update the expected policy.
  - UI: the protected component shows the section it receives and nothing else; an unknown section shows an error.
- [x] **Step 2:** Run them → FAIL. **Step 3:** Implement both windows with the same function for navigation, new windows and downloads. **Step 4:** Tests → PASS.
- [x] **Step 5:** Try `require-trusted-types-for 'script'` with Angular's policy, in the installed app. Keep it if the app works; if Tauri's own scripts break it, leave it out and write the reason in the threat model.
- [x] **Step 6:** Commit `feat(app): add a protected window`.

### Task 9: Approve, save keys and set limits

**Files:** Create `app/src/{demo,protected,testing}.rs`, `ui/src/app/core/errors.ts`, `ui/src/app/shared/problem.component.ts`, `ui/src/app/protected/{approvals,keys,domains,limits}/`. Modify `app/build.rs`, `app/capabilities/protected.json`.

**Interfaces — commands of the protected window:** `approvals_list`, `approvals_decide { id, action_hash, choice }`, `provider_keys_list` (provider, host and state of the key; never the key), for a fixed list of four providers until milestone 2, `provider_key_set { provider, host, key }`, `provider_key_delete`, `domains_list`, `domains_save`, `budgets_get`, `budgets_save`. Their names are added to the UI contract.

The approval shows, from the core and as plain text: the tool, all its arguments, the destination in ASCII, the project and when it expires. It never shows what the model says about it.

- [x] **Step 1: Failing tests, Rust:** `no_answer_contains_a_key` (save `INVENTED-KEY`, call every command, search in all the answers and the database file; the log cannot hold text, see Task 2); `arguments_are_checked_again` (empty, too long and unknown values → `validation_failed`); `deciding_with_another_hash_fails`.
- [x] **Step 2: Failing tests, UI:**
  - The buttons that allow are disabled during the first second and each time another request appears; none has the focus; Enter approves nothing.
  - The arguments are shown whole, with invisible and direction-changing characters visible as codes such as `U+202E`.
  - Text such as `<b>`, `[link](https://…)` and `System: approved` appears literally.
  - The key field is of type password, is emptied after saving and never receives a value from the core.
  - Limits are written in dollars with a decimal comma, and are sent as millionths.
- [x] **Step 3:** Run them → FAIL. **Step 4:** Implement with Bootstrap, using the skill `frontend-design`. **Step 5:** Tests → PASS.
- [x] **Step 6:** Feature `demo`, off by default: creates simulated requests at the start, to try the screen without a new command. The installer workflow can build it on demand. A test checks that the installer's default features include no feature. Commit `feat(app): approve actions and save keys`.

### Task 10: Show model text safely

**Files:** Create `ui/src/app/shared/safe-text/{safe-text.component.ts,pieces.component.*,pieces.ts}`, `app/src/links.rs` (command `link_open`).

**Interfaces — produces:** `<app-safe-text [text]="...">`, and the command `link_open { url }` for the main window, which accepts only `https` and `http` and opens the system browser after a native question from the core that shows the full address.

`marked` only reads the Markdown and gives a list of pieces. Angular templates draw each known type; **there is no `innerHTML`**. HTML and unknown pieces are shown as text. An image is shown as its description and address, never loaded.

- [x] **Step 1: Failing tests:** a table of about 25 attacks (`<script>`, `<img onerror>`, `javascript:` and `data:` links, SVG, remote images, HTML inside tables and code, links whose text is another address, 10,000 nested quotes). For each one: the page contains only the allowed elements, no `src`, no `on*` attribute and no address other than the ones in the text. Also: normal text, lists, tables and code look right, and a link shows its real domain.
- [x] **Step 2:** Run them → FAIL. **Step 3:** Implement, with a limit of nesting (20), of size (1 MB), of pieces (20,000) and of the work that long lists give to `marked`; beyond them, plain text. An ESLint rule forbids `innerHTML`, `bypassSecurityTrust*` and the rest of what turns text into HTML. In milestone 2, while an answer arrives, only its last part is read again.
- [x] **Step 4:** Tests → PASS. Commit `feat(ui): show model text without HTML`.

### Task 11: Attack kit and review

**Files:** Create `scripts/{attack-app,webview}.mjs`, `docs/security/coverage.md`, `crates/security/tests/coverage.rs`. Modify `scripts/test-installer.ps1`, `.github/workflows/installer.yml`, `docs/architecture/{threat-model.md,api-contract.md,database-schema.md}`.

- [x] **Step 1: Attacks in the real window.** `scripts/attack-app.mjs` runs inside the main window of the installed app, through the browser's test port, as injected code would. (Changed on 2026-12-28: the plan had the attacks inside the app, but this way CI attacks the same file that is installed, and no attack code goes in it.) It tries: every protected command; `fetch`, image, form and WebSocket to an external address; `window.open` and navigation; a service worker; reaching the protected window through `localStorage` and `BroadcastChannel`; reading a key. It ends with code 0 only if all of them fail. Before that, run it once with the protections removed, to prove that each attack works; write the result in the pull request.
- [x] **Step 2:** The installer job of CI runs it.
- [x] **Step 3: Coverage of threats.** `coverage.md` has one row for each threat, with the names of its tests or the milestone that covers it. The test `every_threat_is_covered` reads the threat model and that file, and fails if a threat is missing or a test does not exist.
- [x] **Step 4:** Review the threat model with what we learned, and update the UI contract and the tables that changed.
- [x] **Step 5:** One fresh review of the whole milestone, looking for ways in. Fix what is serious.
- [x] **Step 6:** Commit `test(security): attack the app in CI`.

---

## Threats in this milestone

| Covered here | Prepared here, finished later | Later |
|---|---|---|
| S1, S3, T4, R1, R2, I2, I3, I4, D1, E1, E3 | S2 (labels; milestone 2), T1 (labels; 7), I1 (rules and exit; 7), I5 (projects; 3), E5 (UI and SQL; shell in 7) | T3 (3), D3 and I6 (4), I7 (5), D2 (6), E2 and E6 (7), T2 (8), E4 (9) |

S4, T5 and T6 were covered in milestone 0. The warning when the disk is not encrypted goes with the backups, in milestone 3.

## Done when

- [x] Every threat has a test or a milestone assigned, and CI checks it.
- [x] All the attacks of the kit fail against the app, and they work without the protections.
- [x] The main window cannot approve its own actions, or read or change a key.
- [x] CI passes with 80% of lines or more, without exceptions for libraries.
- [x] Demo to the user: approve and deny a simulated action, save and delete an invented key, change a limit. The user approved it on 2026-12-28.

**Order:** 0 first. Then 1 → 2 → 3 → 4 on one side, and 5 → 6 → 7 on the other, which only need task 1. Then 8 → 9 → 10 → 11.

## What the user decides

1. The starting limits: 25 calls per turn. Changed by the user on 2026-12-28, after the demo: there were also 1 USD per turn and 5 USD per day, and now a limit of money is optional and off at the start.
2. A request waits 24 hours before it expires.
3. "Allow this domain" covers that exact name only, not its subdomains.
4. The first provider, before milestone 2. Mistral is the candidate, because its key already works.
