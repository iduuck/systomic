# Agent Instructions

## Changesets

Every PR that changes published package behavior (`src/`, `configs/`, rule behavior, options, annotations, autofixes, or Stylelint rules) **must** include a changeset file in `.changeset/<descriptive-name>.md`:

```md
---
"systomic": minor # or patch / major
---

Short, user-facing summary of the change.
```

- Use `minor` for new rules, new options, or backwards-compatible feature additions.
- Use `patch` for bug fixes, false-positive/false-negative fixes, or internal improvements affecting lint output.
- Use `major` for breaking changes.
- Skip a changeset only for docs-only, site-only, test-only, or repo-chore PRs that do not affect the published `systomic` package.

## Verification

Before opening or updating a PR, run:

- `pnpm test`
- `pnpm typecheck`
- `pnpm lint`
- `pnpm examples`
