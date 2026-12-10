#!/usr/bin/env bash
# Claude Code PreToolUse hook (Bash): block AI attribution in commits and PRs.
# Exit 2 blocks the tool call and sends stderr back to Claude.
#
# Source of truth: dojo/skills/repo-rules/no-attribution.sh. repo-rules copies
# it into each repo as .claude/hooks/no-attribution.sh. Edit the dojo copy.
set -u
pattern='Co-authored-by:.*(Claude|anthropic)|Claude-Session:|Generated with \[?Claude'

cmd=$(jq -r '.tool_input.command // empty')
[ -z "$cmd" ] && exit 0
project="${CLAUDE_PROJECT_DIR:-.}"

block() {
  echo "Blocked: $1 Remove the attribution and run the command again." >&2
  exit 2
}

# unquote <word>: the word without one pair of surrounding quotes.
unquote() {
  local word="$1"
  word="${word#\'}"; word="${word%\'}"; word="${word#\"}"; word="${word%\"}"
  printf '%s' "$word"
}

# in_project <path>: an absolute path, with a relative one read from the
# project folder.
in_project() {
  case "$1" in
    /*) printf '%s' "$1" ;;
    *) printf '%s/%s' "$project" "$1" ;;
  esac
}

writes_text() {
  printf '%s' "$cmd" | grep -Eq '(git( [^;&|]*)? (commit|notes|tag)|gh (pr|issue|release) |gh api)'
}

# Commit messages and PR text written inline in the command.
if writes_text && printf '%s' "$cmd" | grep -Eiq "$pattern"; then
  block "the command adds AI attribution."
fi

# Commit messages and PR text read from a file: --body-file, -F, --file,
# --notes-file.
if writes_text; then
  while IFS= read -r file; do
    file="$(unquote "$file")"
    [ -n "$file" ] && [ "$file" != "-" ] || continue
    path="$(in_project "$file")"
    if [ -f "$path" ] && grep -Eiq "$pattern" "$path"; then
      block "$file has AI attribution."
    fi
  done < <(printf '%s' "$cmd" |
    grep -oE '(--body-file|--notes-file|--file|-F)( +|=)[^ ;&|]+' |
    sed -E 's/^(--body-file|--notes-file|--file|-F)( +|=)//')
fi

# Commits made by any route are checked before they leave the machine. This
# matches `git push`, `git -C dir push`, and other options before `push`, and
# scans every unpushed commit on every branch, so the pushed ref is covered
# whichever one it is.
if printf '%s' "$cmd" | grep -Eq '(^|[;&|(] *)git( +-[^ ;&|]+( +[^- ;&|][^ ;&|]*)?)* +push( |$)'; then
  dir="$project"
  target=$(printf '%s' "$cmd" | grep -oE 'git +-C +[^ ;&|]+' | head -1 | sed -E 's/^git +-C +//')
  [ -n "$target" ] && dir="$(in_project "$(unquote "$target")")"
  bad=$(git -C "$dir" log --format='%h %s%n%b' --branches --not --remotes 2>/dev/null |
    grep -Eic "$pattern")
  if [ "${bad:-0}" -gt 0 ]; then
    block "unpushed commits have AI attribution trailers. Reword them (git rebase), then push again."
  fi
fi
exit 0
