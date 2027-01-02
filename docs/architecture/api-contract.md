# UI Contract: Core ↔ Angular UI

**Status:** proposal, design phase. Rewritten 2026-12-27 because the product is a **desktop app**. References checked 2026-12-27.
**Scope:** how the Angular UI talks to the Rust core inside the app.
**Related:** [message-format.md](message-format.md), [database-schema.md](database-schema.md), [threat-model.md](threat-model.md).

## 1. Approach

| Option | For | Against |
|---|---|---|
| **Tauri 2** | The core is already Rust; the UI is Angular in the system's web view; no network port; permissions per window [1][2] | Depends on the system web view (WebView2 on Windows), updated by the system, not by us |
| Electron | Same browser engine everywhere, large community | Adds Node.js and a full browser next to our Rust core: more to install, update and protect |
| Local service opened in the browser | Reachable from other devices | Opens a local port that websites can try to reach; needs sign-in |

**Chosen:** Tauri 2, stable version 2.13. Version 3 is still alpha.

**What changes compared with the previous design**
- No HTTP server, port, sign-in, cookies or CORS. That whole group of attacks disappears.
- The UI calls the core with *commands* and receives news through a *channel*.
- The engine does not depend on Tauri. A local service could be added later without changing it.

**Principles**
1. The core holds the truth. The window can be closed or reloaded and work continues: closing it only hides it, and *Salir*, in the menu of the icon next to the clock, ends the app.
2. Long work never blocks a command. It returns at once, and progress arrives by the channel.
3. Sending something twice never runs it twice.
4. UI types are generated from the Rust types, so both sides cannot drift apart.

## 2. Security

The Rust core has full access to the computer; the web view only reaches what we expose [1]. The UI shows text written by models, so we assume it could be compromised.

- **Every command is declared.** By default Tauri exposes all app commands to all windows [2], so we list them explicitly and give each window only what it needs.
- **Two windows with different powers:**

| Window | Can do | Cannot do |
|---|---|---|
| Main | Conversations, projects, factory, statistics | Approve actions, set API keys, change allowed domains or spending limits |
| Protected | Exactly those sensitive actions | Show model text as anything other than plain text |

- Only the core opens the protected window. The main window can ask for one of its sections (`protected_open`), but no text of it arrives there. Injected code in the main window therefore cannot approve its own action.
- Only files packaged in the app are loaded. No remote pages, strict Content Security Policy, no network in the windows and no calls between computers (WebRTC), developer tools off in released versions.
- Links open in the system browser, after a click and showing the real address.
- The core checks every argument again. The UI is never trusted to validate.
- **Files:** the core opens the system file dialog and returns a file ID. The UI never sends paths.
- API keys can be set or replaced, never read.
- Nothing private is stored in the web view (`localStorage`, cache).

## 3. Conventions

| Topic | Rule |
|---|---|
| Command names | `area_action`, for example `messages_send` |
| IDs, times, money | Text UUIDv7, UTC milliseconds, integer millionths |
| Lists | `limit` and `cursor`; the response has `items` and `next_cursor` |
| Errors | `code`, `message`, `details`, `retryable` |
| Repeated sends | The UI creates the message ID. A second message with the same ID returns the first result |
| Edits | Send the version being edited. If it is old, error `version_conflict` with the current one |
| Limits | Maximum size per argument and per file |

**Main error codes:** `validation_failed`, `not_found`, `version_conflict`, `not_allowed`, `model_does_not_accept_file`, `model_not_available`, `provider_not_allowed`, `provider_key_missing`, `context_too_large`, `message_too_large`, `turn_running`, `turn_not_retryable`, `app_closing`, `budget_exceeded`, `approval_expired`, `approval_not_found`, `approval_not_pending`, `approval_changed`, `domain_not_applicable`, `key_store_unavailable`, `link_not_opened`, `question_busy`, `backup_folder_missing`, `backup_folder_not_writable`, `backup_not_found`, `backup_needs_recovery`, `backup_bad_recovery`, `backup_too_new`, `backup_damaged`, `backup_failed`, `backup_before_update_failed`, `restore_not_finished`, `queue_full`, `already_sent`, `last_project`, `text_too_long`, `fallback_not_allowed`, `local_server_closed`, `local_model_in_cloud`.

## 4. Commands

| Area | Commands |
|---|---|
| Projects | `projects_list`, `_create`, `_get`, `_update`, `_delete` |
| Instructions | `instructions_get`, `_save`, `_history` |
| Knowledge | `knowledge_list`, `_add`, `_mark_untrusted`, `_remove` |
| Memory | `memory_list`, `_edit`, `_delete`, `_review` (accept or reject pending) |
| Conversations | `instances_list`, `_create`, `_get`, `_update`, `_delete` |
| Messages | `messages_list`, `messages_send`, `queue_list`, `queue_edit`, `queue_remove`, `queue_send_now` |
| Turns | `turns_stop`, `turns_retry`, `calls_manifest` (what the model saw) |
| Files | `files_pick` |
| Models | `providers_list`, `_save`, `_test`, `models_list` |
| Factory | `factories_list`, `_save`, `_validate`, `runs_start`, `_get`, `_stop`, `_continue` |
| Control | `stats_query`, `audit_list` |
| Protected window | `protected_open` (from the main window) |
| Spending | `spending_today` |
| Live updates | `updates_open`, `updates_watch`, `updates_read` |
| Links | `link_open` (the core shows the whole address and asks) |
| **Protected window only** | `approvals_list`, `approvals_decide`, `provider_keys_list`, `provider_key_set`, `provider_key_delete`, `domains_list`, `domains_save`, `project_providers_get`, `project_providers_save`, `default_providers_get`, `default_providers_save`, `local_models_list`, `local_models_save`, `local_models_remove`, `budgets_get`, `budgets_save`, `backups_get`, `backups_create`, `backups_folder_pick` (system dialog), `backups_restore` (the core asks, and the app starts again), `backup_key_show`, `backup_key_saved`, `privacy_panel_open` (only the fixed address of each provider, with the same question) |

Changing a provider's address asks for its key again. Deletions run in the background.

**Built in milestone 2:** `models_list`, `instances_list`, `instances_create`, `messages_list`, `messages_send`, `turns_stop`, `turns_retry`, `spending_today`, `updates_open`, `updates_watch` and `updates_read`. Fields such as an origin or labels are ignored: the core sets them.

**Built in milestone 3.** Main window: `projects_list`, `projects_create`, `projects_update`, `projects_delete`, `instructions_get`, `instructions_save`, `instructions_history`, `instances_update` (the title), `instances_delete`, `instances_search`, `queue_list`, `queue_edit`, `queue_remove`, `queue_send_now` and `backups_notice` (what to do about the copies, without their folder or names). Protected window: `retention_get`, `retention_save`, `retention_preview` (how many conversations it would delete) and those of the copies.

- `instances_list` and `instances_create` take the project.
- `messages_send` answers with the turn, or with `null` if the message waits. Files are not built yet.
- What can be edited has a `version`. An edit sends the one that the user was seeing, and gets `version_conflict` if there is a newer one.
- `projects_delete` and `instances_delete` open a question of the core, one at a time, with the name and the notice about the copies. They answer `false` if the user says no.
- `backups_restore` is refused with `turn_running` while a reply is written: its end would be in no copy.

**Built in milestone 4.** Main window: `stats_query` (numbers by model and by day, never texts). Protected window: `project_providers_get`, `project_providers_save`, `default_providers_get`, `default_providers_save`, `local_models_list`, `local_models_save` and `local_models_remove`.

- `models_list` takes the project. For each model it gives its price of today and `ready`, `no_key` or `not_allowed`, and nothing else about the key.
- `turns_retry` can take a model. The conversation goes on with it.
- `messages_list` says which model should have answered, if another one replaced it.
- `project_providers_save` sends the `version` of the project.
- `local_models_save` checks with Ollama that the model runs on this computer and that the context fits in it.

**Sending a message**

```json
messages_send {
  "id": "0198...", "instance_id": "0198...",
  "text": "Review this function",
  "quotes": [{ "message_id": "0198...", "start": 10, "end": 84 }],
  "files": ["sha256:..."],
  "model_id": "optional, only to change it"
}
→ "0198..." (the turn), or null if it waits
```

- `start` and `end` count characters of all the texts of the stored message. The UI finds them from the shown words; if it cannot, it quotes the whole block.
- The core copies quoted text from the stored message. The UI sends only the position, so a quote cannot be forged.
- **Files the model does not accept:** the UI warns when the file is attached. If it is sent anyway, the core answers `model_does_not_accept_file` before calling the model, so no tokens are spent. When the user changes model and older files are affected, the response carries a warning.

**Writing while the model is working** (same behavior as the Claude desktop app and Claude Code)

| Situation | What happens |
|---|---|
| The model is running tools | The message waits, and the model reads it as soon as those tools finish, in the same turn |
| The model is only writing | The message waits until the reply ends, then is sent |
| Several messages wait | They are sent in the order they were written |
| **Send now** | Stops the current reply, keeps what was written, and sends the message next |
| **Stop** | Stops the reply. Waiting messages are then sent at once |
| The app closes or crashes | Waiting messages are kept, and are not sent until the user confirms |

- A waiting message that no longer fits in the model stays in the queue, where the user can change it.
- A waiting message can be edited or removed until the model has read it. Up to 10 can wait.
- A waiting message that changes the model is held until the turn ends.
- While an approval is pending, messages wait too. *Send now* cancels the pending action.
- If a tool with outside effects is cut off, its result is recorded as "may have happened" and it is never repeated automatically.

*Sources and limits:* Claude Code documents the waiting, the delivery between tools, the order, *send now* and stop [5]. The desktop app's changelog documents *Send now* and keeping messages after a crash [6]. Editing a waiting message comes from a user report [7]. We found no public documentation for the claude.ai website, so it may differ. In Claude Code, *send now* moves some running tools to the background; v1 has no background tools, so it stops them.

**Approvals.** The decision includes `action_hash`, so it only approves the exact action shown. Options: `allow_once`, `allow_domain` (adds it to the project's list) and `deny`.

## 5. Live updates

The UI opens one Tauri *channel* per window. Channels are fast and keep the order; Tauri's *events* are not meant for high volume [3].

**Built in milestone 2** (`ChatUpdate`): `reset`; `changed` (a conversation has news, read it again); `limit_warning`; `retrying` (the problem and the wait); `part_started` and `part_delta`. **Milestone 3** adds `queue_changed`, and `open` (the user clicked the notification of this conversation). The table below is the whole design.

**Two levels of detail:**
- State changes arrive for **all** conversations: running, waiting for approval, finished, failed.
- Text fragments arrive only for conversations open on screen, chosen with `updates_watch`.

| Update | Content |
|---|---|
| `reset` | "Reload what you are showing" |
| `queue.changed` | Waiting messages of a conversation |
| `turn.changed` | Status: running, waiting_approval, completed, failed, stopped, interrupted |
| `call.started`, `call.finished`, `call.failed` | Model, usage, cost, stop reason, error |
| `part.started`, `part.delta`, `part.finished` | Message, part position, fragment number, text |
| `tool.changed` | Tool, status, duration |
| `approval.requested`, `approval.resolved` | The approval |
| `memory.changed`, `instructions.changed`, `knowledge.changed` | Project and new version |
| `run.changed`, `node.changed` | Factory progress |
| `budget.warning`, `provider.changed` | Limit reached at 80% or 100%; provider down or recovered |

- When the UI starts, reloads or opens a running reply, it first gets the text so far and the next fragment number. Fragments with a lower number are ignored, so text is neither lost nor repeated.
- **Order that the UI must follow**, because the answers of the commands and the channel have no order between them:
  1. Wait for `updates_open`, then for `updates_watch`, and only then call `messages_list`.
  2. Keep the fragments that arrive before that answer.
  3. Replace the text of the message with `live`. Then apply only the fragments from `next_fragment` on, and only the new parts whose position is not there yet.
  4. If a fragment is missing, read again.
  5. Without `live`, never add fragments to a message of `items`.
  6. If `changed` or `reset` arrives during a read, read again when it ends.
- The UI confirms with `updates_read` how many updates it has read. With 200 pending the core stops sending, and its own queue, of 1,000, ends in `reset`.
- Fragments are grouped every 30–50 ms, so 100 active agents do not overload the window. If the window cannot keep up, the core sends `reset` instead of using unlimited memory.

## 6. The app on Windows

- **Closing the window** keeps work running, with an icon next to the clock. **Quit** warns if something is running.
- **One copy at a time:** opening it again shows the existing window. This also protects the single database writer.
- **Notifications** when a reply ends or an approval is waiting.
- **Installer:** for the current user, without administrator rights [4]. It installs WebView2 if it is missing.
- **Signature:** without a code-signing certificate, Windows may warn about a downloaded installer, and Smart App Control on Windows 11 can block it [8]. For personal use, building it on the same computer avoids the download warning, but not Smart App Control.
- **Updates in v1:** install the new version over the old one. Automatic updates are v1.1; Tauri always requires them to be signed [9].

## 7. Generated types

- `ts-rs` 12 (stable) generates TypeScript types from Rust. A thin Angular service wraps the commands.
- `tauri-specta` would also generate the commands, but its version for Tauri 2 is still a release candidate.
- CI fails if the generated types are out of date.
- The UI ignores unknown fields and updates, so new ones can be added safely.

## 8. What the UI must respect

- Model text is untrusted: sanitized Markdown, no automatic remote images.
- The protected window shows the real action and arguments from the core, never the model's description.
- Text from the model, tools and quotes is visually different from the user's text.

## 9. Essential tests

- The main window cannot run any protected command, and code injected in it cannot send anything out (`scripts/attack-app.mjs`).
- Each command rejects invalid arguments, unknown IDs and data from another project.
- Sending the same message twice creates one turn only.
- Waiting messages: delivered between tools, in order, never lost or sent twice; *send now* and *stop* behave as in section 4.
- Reload the window in the middle of a reply: the final text is identical.
- Close the core during a reply: the turn shows as interrupted and the UI recovers.
- 100 active conversations keep the window responsive.
- An approval with a changed action or an expired time is rejected.
- No response ever contains an API key.

## 10. Decisions

- Agreed 2026-12-26: messages sent while the model is working are handled as the Claude app does (section 4).
- Agreed 2026-12-27: the product is a desktop app. Tauri 2 and the protected window were approved with the roadmap.

**Next step:** [../plan/roadmap.md](../plan/roadmap.md).

## Sources

1. [Tauri: security](https://v2.tauri.app/security/)
2. [Tauri: capabilities](https://v2.tauri.app/security/capabilities/)
3. [Tauri: calling the frontend from Rust](https://v2.tauri.app/develop/calling-frontend/)
4. [Tauri: Windows installer](https://v2.tauri.app/distribute/windows-installer/)
5. [Claude Code: queue messages while Claude works](https://code.claude.com/docs/en/interactive-mode)
6. [Claude desktop app changelog](https://claude.com/docs/cowork/changelog), versions 1.52386.0 and 3.1623.0
7. [User report on queued messages](https://github.com/anthropics/claude-code/issues/119222)
8. [Tauri: Windows code signing](https://v2.tauri.app/distribute/sign/windows/)
9. [Tauri: updater](https://v2.tauri.app/plugin/updater/)
