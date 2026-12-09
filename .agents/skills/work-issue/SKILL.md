---
name: work-issue
description: Take a Folio GitHub issue from the Folio Roadmap project to a ready-to-ship change, delegating tests and reviews to the project's specialist agents by area label. Use when asked to work on, implement, or pick up an issue.
---

Work issue `#<issue-number>` following `docs/AGENTS.md`. You are the lead: you own the
branch, the project status, commits, and local merge to `main`. Specialists only report back.

## 1. Read

```bash
gh issue view <issue-number> --json number,title,body,labels,milestone,state
gh api repos/naz013/folio-file-manager/issues/<issue-number>/dependencies/blocked_by --jq '.[] | {number,state}'
```

- If any blocker is open, stop and say which.
- Extract the acceptance criteria checkboxes; they are the contract for this issue.
- Read the docs the issue links (`docs/PRODUCT.md`, `docs/ROADMAP.md`, ADRs) only where the
  criteria need them.

## 2. Plan

- Pick specialists from the routing table in `docs/AGENTS.md` by the `area:` labels.
  `reviewer` always runs.
- For a `spike`, skip specialists: time-box it and end with an ADR draft in
  `docs/decisions/`.
- Move the project item to **In Progress** on the Folio Roadmap board (project #3):

  **Bash / sh:**

  ```bash
  ITEM=$(gh project item-list 3 --owner naz013 --format json --limit 200 --jq ".items[] | select(.content.number==<issue-number>) | .id")
  gh project item-edit --project-id PVT_kwHOABgows4Bpgn8 --id "$ITEM" --field-id PVTSSF_lAHOABgows4Bpgn8zhn79BA --single-select-option-id 47fc9ee4
  ```

  **PowerShell:**

  ```powershell
  $item = gh project item-list 3 --owner naz013 --format json --limit 200 --jq ".items[] | select(.content.number==<issue-number>) | .id"
  gh project item-edit --project-id PVT_kwHOABgows4Bpgn8 --id $item --field-id PVTSSF_lAHOABgows4Bpgn8zhn79BA --single-select-option-id 47fc9ee4
  ```

## 3. Build

- Branch `feature/<milestone-number>-<slug>` from `main` unless already on the issue's branch.
- Implement the feature yourself. Once the interfaces exist, brief `test-writer`
  (`.agents/agents/test-writer.md`) with the issue number, the criteria to cover, and the
  module paths; it can run in parallel while you finish.

## 4. Review

- Brief the routed specialists (from `.agents/agents/*.md`) in parallel — they only read.
  Each brief states: issue number, acceptance criteria in scope, and files changed.
- When your host agent supports subagents, launch each specialist with its prompt from
  `.agents/agents/<role>.md` (use a high-reasoning model for `safety-reviewer`). After
  fixing findings, follow up in the **same** specialist session rather than spawning a new
  one.
- When your host agent does not support subagents, execute each routed specialist's
  checklist yourself in a dedicated pass before reporting.

## 5. Report

Give a table of every acceptance criterion: **met** / **not met** / **not verified**, with
evidence (test name, `file:line`, or measurement). A specialist that failed leaves its
criteria as **not verified** — say so; don't drop them.

## 6. Ship

Once all acceptance criteria are **met**, `npm run lint` and `cargo test --manifest-path src-tauri/Cargo.toml` pass, and all routed specialists approve, commit and fast-forward `main` locally without waiting for an extra go-ahead (stop before committing if any criterion is **not met** or **not verified**):

- No PRs, and never push: the user pushes `main` themselves.
- Commit on the feature branch with `Closes #<issue-number>` in the message.
- Rebase onto `main` if it moved, re-run `npm run lint` and
  `cargo test --manifest-path src-tauri/Cargo.toml`, then fast-forward `main`
  (`git fetch . <branch>:main` works without checking it out).
- Delete the merged branch (and its worktree, if you made one).
- Leave the project status to the push: GitHub closes the issue from the commit
  message and the project moves closed issues to **Done**.
