#!/usr/bin/env bash
# check-gate.sh: run the repo check once for each state of the code.
#
# Usage:
#   check-gate.sh stop       Claude Code Stop hook. Reads the hook JSON on stdin.
#   check-gate.sh pre-push   git pre-push hook.
#   check-gate.sh            By hand. Same as stop, with no hook input.
#
# The gate fingerprints every change since the default branch, except docs
# (*.md, LICENSE). No change means no check. In a repo where Markdown is
# code (dojo: memory and skills), set DOJO_DOCS_FREE=0 to count docs too. A passed fingerprint is recorded,
# so the same code is never checked twice: a push right after a green turn
# costs about one second.
#
# Exit codes: 0 = pass or nothing to check. 2 = fail. For the Stop hook,
# exit 2 sends stderr back to Claude. For pre-push, any non-zero stops the push.
#
# Source of truth: dojo/skills/repo-rules/check-gate.sh. repo-rules copies it
# into each repo as .claude/hooks/check-gate.sh. Edit the dojo copy.
set -u

CHECK_CMD="${DOJO_CHECK:-just check}"
mode="${1:-stop}"

if [[ "$mode" == "stop" && ! -t 0 ]]; then
  input="$(cat)"
  active="$(printf '%s' "$input" | jq -r '.stop_hook_active // false' 2>/dev/null || echo false)"
  # A second stop in a row: do not block again, so the turn cannot loop.
  # The pre-push gate still catches a failing change.
  [[ "$active" == "true" ]] && exit 0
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
base="$(git merge-base HEAD "$default" 2>/dev/null)" || exit 0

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

# The fingerprint of the working tree, and of the committed state only.
# On a clean tree the two are the same, so a stop pass also covers the push.
work="$({
  gdiff "$base" -- "${paths[@]}"
  git ls-files --others --exclude-standard -z -- "${paths[@]}" | xargs -0r cat
} | hash)"
committed="$(gdiff "$base" HEAD -- "${paths[@]}" | hash)"

if [[ "$mode" == "pre-push" ]]; then
  fingerprint="$committed"
else
  fingerprint="$work"
fi
[[ "$fingerprint" == "$empty" ]] && exit 0

stamps="$(git rev-parse --git-common-dir)/dojo-check-passed"
grep -qx "$fingerprint" "$stamps" 2>/dev/null && exit 0

tool="${CHECK_CMD%% *}"
if ! command -v "$tool" >/dev/null 2>&1; then
  echo "'$tool' is not installed, so '$CHECK_CMD' cannot run. Install it, then try again." >&2
  exit 2
fi

if [[ "$mode" == "pre-push" && "$work" != "$committed" ]]; then
  echo "Note: uncommitted changes are in the tree. The check runs on the tree, not only on the pushed commits." >&2
fi

if bash -c "$CHECK_CMD" 1>&2; then
  # Record the pass only when the checked tree is the fingerprinted state.
  if [[ "$mode" != "pre-push" || "$work" == "$committed" ]]; then
    { tail -n 19 "$stamps" 2>/dev/null; echo "$fingerprint"; } >"$stamps.tmp" && mv "$stamps.tmp" "$stamps"
  fi
  exit 0
fi

echo "'$CHECK_CMD' failed. Fix the errors above, then try again." >&2
exit 2
