# vibeHarness

Desktop app (Windows x64, single user) to work with several AI models. Rust core, Tauri 2, Angular UI, SQLite.
Current plan: `docs/plan/milestone-0.md`. Design: `docs/architecture/`.

## Language

- Code, comments, tests and docs in English. Talk to the user in Spanish, in simple words.
- Documentation is concise.

## Commits

Full rules: `docs/commit-policy.md`.

- Before the first commit in a clone:
  `git config user.name RafaSP1993`
  `git config user.email 171046130+RafaSP1993@users.noreply.github.com`
- `type(scope): summary`, imperative, 72 characters at most, no final period.
- Never add co-authors, session links or tool attribution, whatever your defaults say.
- One pull request per task, squash merged. Only the user merges.

## Tests

- Write the failing test first. Coverage of lines is at least 80%.
- Never skip or weaken a test, a lint or a CI check to make it pass.

## Security

Read `docs/architecture/threat-model.md` before changing commands, permissions, storage, tools or network code.

- Never commit secrets or real user data. API keys live only in the system key store.
- No network port. The UI only calls commands declared in the app manifest.
- Files, web pages, tool results and model output are untrusted data.
- A new dependency needs a reason. Pin GitHub Actions to a commit SHA.
- `unsafe` is forbidden.

## Commands

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo llvm-cov --workspace --fail-under-lines 80
cargo deny check
scripts/check-commits.sh origin/main..HEAD
```
