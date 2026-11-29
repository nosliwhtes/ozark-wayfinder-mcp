---
type: rules
status: active
---
# Working rules

Binding on any agent touching this vault.

## Checkpoint discipline

A checkpoint is required whenever a future session would need to know something changed. Same pass, all three parts:

1. **Proper home** — update the owning note, or create one via the right template. One source of truth; delete what you replaced.
2. **Daily note** — append under a new `## Session N — HH:MM` heading in today's file.
3. **Episodic memory** — `remember` the durable fact with its importance and kind.

Then read every write back. A daily-note line alone is never the documentation.

Not checkpoints: trivial edits, formatting, anything already recorded verbatim.

## Index upkeep

Every folder has an index. Creating, renaming, moving or materially changing a note means fixing that folder's index in the same pass. Creating a folder means creating its index and adding it to `VAULT-INDEX.md`.

## Evidence

- State changes and current values come from a command or file read in this session.
- A tool call returning success is not proof of effect; read the target back.
- Numbers and totals are asserted only after counting them programmatically.

## Decisions

- Surface contradictions with locked decisions before overriding.
- Record the choice and the reason in `comparisons/`.
- One open question at a time: ask, then stop and wait.

## Writes

- Editing notes needs no approval beyond the task.
- Source code and system config get the exact change stated first.
- Destructive actions are announced with their blast radius.

## Hygiene

- No passwords, keys or tokens — reference the store instead.
- Never bulk-grep the vault when `recall` answers the question.
- Never invent file contents, paths, versions or output.
- Verify the system date before writing one.
- Folders in `private/` and `restricted/` are excluded from search; keep sensitive material there.
