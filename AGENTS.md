# Agent guide

Sticky Pad is a resident Markdown sticky note for Hyprland, written in Rust on
gpui-kit. [README.md](README.md) says what the pad does for users.
[GLOSSARY.md](GLOSSARY.md) holds the domain terms, and [docs/adr/](docs/adr/)
holds the decisions.

## Make a change

1. Branch from an up-to-date `main`. Name the branch `<type>/<topic>`, for
   example `fix/restore-slot`.
2. For a bug fix, first write a test that goes red on `main`. The fix turns it
   green.
3. Make the change. Follow [CODING_STANDARDS.md](CODING_STANDARDS.md).
4. If users will notice the change, add a line under `## Unreleased` in
   [CHANGELOG.md](CHANGELOG.md). Write it for the user, not for the code.
5. If the change needs a live Hyprland session to verify, add a step to
   [docs/manual-checks.md](docs/manual-checks.md).
6. Run `just check` until it is green.
7. Commit. The subject is imperative and under 72 characters. The body, if
   any, says why.
8. Open one pull request for one change. Its title is the commit subject,
   because pull requests are squash-merged.

The work is done when `just check` is green and the pull request is open. To
update a branch, merge `main` into it. History on a pushed branch stays as it
is.

## Rules

- **Note text is sacred.** The pad must never lose or overwrite text that the
  user typed. The "Notes on disk" section of
  [CODING_STANDARDS.md](CODING_STANDARDS.md) says how.
- **`just check` is the only gate.** The check gate runs it when a Claude Code
  turn ends and before each push. CI runs only `just check`, so add a new check
  to the `justfile`, not to CI.
- **Writing.** Write docs, comments, commit messages, and pull request text in
  Simplified Technical English: short sentences, active voice, one term for
  one thing. Code identifiers are permitted.
- **Authorship.** Commits, pull requests, and comments name only their human
  author. A hook blocks AI attribution, such as a `Co-authored-by` trailer for
  an AI or a "Generated with" line.
- **Issues** are in the GitHub Issues of this repository.
