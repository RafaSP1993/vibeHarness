#!/usr/bin/env bash
# Fails if a commit or pull request title breaks docs/commit-policy.md.
# Usage: check-commits.sh <git-range> | check-commits.sh --title <title>
set -euo pipefail

email='171046130+RafaSP1993@users.noreply.github.com'
subject_re='^(feat|fix|refactor|perf|test|docs|build|ci|chore)(\([a-z0-9-]+\))?: [^ ].*[^. ]$'
banned_re='^[[:space:]]*(co-authored-by|signed-off-by|claude-session|generated[ -](with|by))|claude\.(ai|com)/|noreply@anthropic\.com'
failed=0
fail() { echo "$1: $2" >&2; failed=1; }

check_subject() { # <label> <subject>
  local subject=$2
  # GitHub adds " (#12)" to squash commits.
  [[ "$subject" =~ ^(.*)\ \(#[0-9]+\)$ ]] && subject=${BASH_REMATCH[1]}
  [ "${#subject}" -le 72 ] || fail "$1" 'subject is over 72 characters'
  [[ "$subject" =~ $subject_re ]] || fail "$1" 'subject is not "type(scope): summary"'
}

if [ "$1" = '--title' ]; then
  check_subject 'title' "$2"
  exit "$failed"
fi

commits=$(git rev-list "$1")
[ -n "$commits" ] || { echo 'No commits in range' >&2; exit 1; }
for sha in $commits; do
  label=${sha:0:8}
  message=$(git show -s --format=%B "$sha")
  [ "$(git show -s --format=%ae "$sha")" = "$email" ] || fail "$label" 'author is not RafaSP1993'
  check_subject "$label" "$(git show -s --format=%s "$sha")"
  if grep -qiE "$banned_re" <<<"$message"; then fail "$label" 'attribution or session line'; fi
done
exit "$failed"
