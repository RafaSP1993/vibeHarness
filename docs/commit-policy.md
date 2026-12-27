# Commit policy

In the repository: `docs/commit-policy.md`, summarized in `CLAUDE.md`.

## Rules

1. **RSP is the only author.** Every commit, including those made by agents, uses `RafaSP1993 <171046130+RafaSP1993@users.noreply.github.com>`. This private GitHub address links commits to the account without exposing a real email.
2. **No attribution.** No `Co-authored-by`, `Signed-off-by`, session links or "Generated with" lines, also in pull request descriptions.
3. **Brief message, in English.** `type(scope): summary`. Scope is optional.
   - Imperative, no final period, 72 characters at most.
   - Types: `feat`, `fix`, `refactor`, `perf`, `test`, `docs`, `build`, `ci`, `chore`.
4. **Body only when the reason is not obvious.** One to three lines on why, not what.
5. **One purpose per commit.** Never secrets.

```
feat(store): add single writer
fix(app): focus the open window on second launch
```

## Merging

- Squash only: one pull request becomes one commit on `main`. The pull request title is the commit message, so it follows rule 3.
- No bot pull requests (such as Dependabot): the bot would become an author. Dependency updates are normal tasks.

## Setup

**Each clone**, before the first commit:

```sh
git config user.name RafaSP1993
git config user.email 171046130+RafaSP1993@users.noreply.github.com
```

**Claude Code**, in `.claude/settings.json` of each clone [1]. The `.claude/` folder is not committed:

```json
{ "attribution": { "commit": "", "sessionUrl": false } }
```

**GitHub** repository settings: allow squash merging only, default message "Pull request title" [2]. The other options can copy branch commits or the pull request description into `main`.

**CI**, on pull requests: `scripts/check-commits.sh "$BASE_SHA..$HEAD_SHA"` with full history (`fetch-depth: 0`), and the same check of the title. On `main`, check the new commit.

## To verify

GitHub's documentation does not say who becomes the author of a squash commit. After the first merge, check the author, the absence of co-authors and the Contributors page. GitHub may appear as *committer* of a squash; that is not authorship.

## Sources

1. [Claude Code: hiding commit attribution](https://github.com/anthropics/claude-code/issues/77830)
2. [GitHub: configuring commit squashing](https://docs.github.com/en/repositories/configuring-branches-and-merges-in-your-repository/configuring-pull-request-merges/configuring-commit-squashing-for-pull-requests)
