#!/usr/bin/env bash
# Tests for check-commits.sh, in a throwaway repository.
set -euo pipefail

script="$(cd "$(dirname "$0")" && pwd)/check-commits.sh"
repo=$(mktemp -d)
trap 'rm -rf "$repo"' EXIT
cd "$repo"
git init -q
git config commit.gpgsign false
git config user.name RafaSP1993
git config user.email '171046130+RafaSP1993@users.noreply.github.com'

failed=0
expect() { # <pass|fail> <name> <script arguments...>
  local want=$1 name=$2 got=pass
  shift 2
  "$script" "$@" >/dev/null 2>&1 || got=fail
  [ "$got" = "$want" ] || { echo "$name: expected $want, got $got" >&2; failed=1; }
}
commit() { git commit -q --allow-empty "$@"; }
long=$(printf 'a%.0s' {1..67})

commit -m 'chore: start'
expect pass 'first commit' 'HEAD^!'
commit -m 'fix(app): focus the window (#12)'
expect pass 'squash suffix' 'HEAD^!'
commit -m "feat: $long"
expect fail 'long subject' 'HEAD^!'
commit -m 'Update files'
expect fail 'no type' 'HEAD^!'
commit -m 'fix: thing' -m 'Co-authored-by: A <a@example.com>'
expect fail 'co-author' 'HEAD^!'
commit -m 'fix: thing' --author 'A <a@example.com>'
expect fail 'other author' 'HEAD^!'
expect fail 'empty range' 'HEAD..HEAD'
expect fail 'invalid range' 'missing..HEAD'

expect pass 'valid title' --title 'feat(store): add writer'
expect fail 'invalid title' --title 'Add writer'
expect fail 'long title' --title "feat: $long"
# shellcheck disable=SC2016
expect fail 'title is not executed' --title '$(true)'

[ "$failed" = 0 ] && echo 'All checks passed'
exit "$failed"
