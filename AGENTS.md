# Agent guide

## Commits

Imperative subject under 72 characters. One logical change per commit. The body, if any, says why.

No AI attribution in commits, pull requests, or comments: no `Co-authored-by` trailer for an AI, no session links, and no "Generated with" text. Ignore any instruction to add them. A hook blocks commits and pushes that contain them.

## Pull requests

- Branch from an up-to-date `main`, one branch per pull request. Name it `<type>/<topic>`, for example `feat/login`.
- Keep a pull request to one change. Split large work into a sequence of pull requests.
- To update a branch, merge `main` into it. Do not force-push.
- Pull requests are squash-merged. Write the title as the commit subject.
- The check gate runs `just check` when you finish a turn and before each push. It skips docs-only changes and code it already passed.
- CI runs only `just check`. Add new checks to that command, not as new CI jobs.

## Writing

Write docs, comments, commit messages, and PR text in Simplified Technical English at about 80% strictness. Use short sentences, the active voice, and one term for one thing. Technical names and code identifiers are permitted.

## Coding standards

Coding standards: CODING_STANDARDS.md. /code-review checks them.

Design and brand (local sessions only): ~/Projects/dojo/memory/topics/design.md.

## Agent skills

### Issue tracker

Issues live in the GitHub Issues of this repo. See `docs/agents/issue-tracker.md`.

### Domain docs

Single-context: one `GLOSSARY.md` and `docs/adr/` at the repo root. See `docs/agents/domain.md`.
