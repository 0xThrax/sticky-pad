#!/usr/bin/env bash
# check-gate.sh: run the repo check once for each state of the code.
#
# Usage:
#   check-gate.sh stop       Claude Code Stop hook. Reads the hook JSON on stdin.
#   check-gate.sh pre-push   git pre-push hook.
#   check-gate.sh            By hand. Same as stop, but does not read stdin.
#
# The gate fingerprints every change since the default branch, except docs
# (*.md, LICENSE), together with the merge base, so a merge of main counts as
# new code. No change means no check. In a repo where Markdown is code (dojo:
# memory and skills), set DOJO_DOCS_FREE=0 to count docs too. A passed
# fingerprint is recorded, so the same code is never checked twice: a push
# right after a green turn costs about one second.
#
# Pre-push checks each pushed commit, from the ref lines git sends on stdin.
# The check runs on the working tree, so a pushed commit that is not HEAD, or
# a HEAD with uncommitted code, blocks the push unless that commit already
# passed.
#
# Exit codes: 0 = pass or nothing to check. 2 = fail. For the Stop hook,
# exit 2 sends stderr back to Claude. For pre-push, any non-zero stops the push.
#
# Source of truth: dojo/skills/repo-rules/check-gate.sh. repo-rules copies it
# into each repo as .claude/hooks/check-gate.sh. Edit the dojo copy.
set -u

CHECK_CMD="${DOJO_CHECK:-just check}"
mode="${1:-stop}"

# Read stdin only when the Stop hook calls the gate. A run by hand can have
# an open stdin that never closes (an agent shell), so a read would hang.
if [[ "${1:-}" == "stop" && ! -t 0 ]]; then
  input="$(cat)"
  active="$(printf '%s' "$input" | jq -r '.stop_hook_active // false' 2>/dev/null || echo false)"
  # A second stop in a row: do not block again, so the turn cannot loop.
  # The pre-push gate still catches a failing change.
  [[ "$active" == "true" ]] && exit 0
fi

# git gives a pre-push hook one line per ref:
# <local ref> <local sha> <remote ref> <remote sha>. A run by hand has none.
pushed=()
if [[ "$mode" == "pre-push" && ! -t 0 ]]; then
  while read -r -t 5 local_ref local_sha _ _; do
    # An all-zero sha deletes the remote ref: nothing to check.
    [[ -z "${local_sha:-}" || "$local_sha" =~ ^0+$ ]] && continue
    pushed+=("$local_sha ${local_ref#refs/heads/}")
  done
fi

cd "${CLAUDE_PROJECT_DIR:-$(git rev-parse --show-toplevel 2>/dev/null || echo .)}" || exit 0
# git sets GIT_DIR and similar variables for a hook. Clear them, so the gate
# and the check find the repo from the folder. Otherwise a check that runs git
# in a temp repo (a test) writes into this repo instead.
# shellcheck disable=SC2046 # one variable name for each word
unset $(git rev-parse --local-env-vars)
git rev-parse --git-dir >/dev/null 2>&1 || exit 0

# The default branch: origin/HEAD if set, else origin/main, else origin/master.
default="$(git symbolic-ref --short refs/remotes/origin/HEAD 2>/dev/null)"
if [[ -z "$default" ]]; then
  for b in origin/main origin/master; do
    git rev-parse --verify -q "$b" >/dev/null && { default="$b"; break; }
  done
fi
[[ -n "$default" ]] || exit 0

if [[ "${DOJO_DOCS_FREE:-1}" == "0" ]]; then
  paths=(.)
else
  paths=(. ':(exclude,glob)**/*.md' ':(exclude)LICENSE')
fi
hash() { sha1sum | cut -d' ' -f1; }
# Fixed diff options, so user git config (prefixes, color, external tools)
# cannot change the fingerprint of the same code.
gdiff() { git diff --no-ext-diff --no-color --no-prefix --no-renames "$@"; }
empty="$(printf '' | hash)"
stamps="$(git rev-parse --git-common-dir)/dojo-check-passed"

# fingerprint <base> <diff hash>: the key a pass is recorded under.
fingerprint() { printf '%s %s\n' "$1" "$2" | hash; }
passed() { grep -qx "$1" "$stamps" 2>/dev/null; }
record() {
  { tail -n 19 "$stamps" 2>/dev/null; echo "$1"; } >"$stamps.tmp" && mv "$stamps.tmp" "$stamps"
}
run_check() {
  local tool="${CHECK_CMD%% *}"
  if ! command -v "$tool" >/dev/null 2>&1; then
    echo "'$tool' is not installed, so '$CHECK_CMD' cannot run. Install it, then try again." >&2
    return 2
  fi
  if bash -c "$CHECK_CMD" 1>&2; then
    return 0
  fi
  echo "'$CHECK_CMD' failed. Fix the errors above, then try again." >&2
  return 2
}

head="$(git rev-parse HEAD)"
head_base="$(git merge-base HEAD "$default" 2>/dev/null)" || exit 0
# The diff of the working tree, and of the committed state only. On a clean
# tree the two are the same, so a stop pass also covers the push.
work="$({
  gdiff "$head_base" -- "${paths[@]}"
  git ls-files --others --exclude-standard -z -- "${paths[@]}" | xargs -0r cat
} | hash)"

if [[ "$mode" != "pre-push" ]]; then
  [[ "$work" == "$empty" ]] && exit 0
  key="$(fingerprint "$head_base" "$work")"
  passed "$key" && exit 0
  run_check || exit 2
  record "$key"
  exit 0
fi

((${#pushed[@]})) || pushed=("$head HEAD")
status=0
for entry in "${pushed[@]}"; do
  sha="${entry%% *}"
  name="${entry#* }"
  base="$(git merge-base "$sha" "$default" 2>/dev/null)" || continue
  committed="$(gdiff "$base" "$sha" -- "${paths[@]}" | hash)"
  [[ "$committed" == "$empty" ]] && continue
  key="$(fingerprint "$base" "$committed")"
  passed "$key" && continue
  if [[ "$sha" != "$head" ]]; then
    echo "The push includes $name, which is not checked out and has not passed '$CHECK_CMD'. Check it out, let the check pass, then push again." >&2
    status=2
    continue
  fi
  if [[ "$work" != "$committed" ]]; then
    echo "Uncommitted code changes are in the tree, so '$CHECK_CMD' would not test the pushed commits. Commit or stash them, then push again." >&2
    status=2
    continue
  fi
  if run_check; then
    record "$key"
  else
    status=2
  fi
done
exit "$status"
