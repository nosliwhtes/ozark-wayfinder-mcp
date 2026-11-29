---
type: index
status: active
---
# nosliwhtes — Vault Index

This vault is a second brain: durable notes an AI agent reads on demand, and the rules that keep it trustworthy. Read this file first every session.

## Who this is about

- **Owner:** nosliwhtes
- **Vault root:** `/home/nosliwhtes/Projects/ozark-wayfinder-mcp/wayfinder-vault`
- **Created:** 2026-11-28

Fill in `entities/you.md` with what an assistant must know before helping: timezone, tools, current projects, preferences, what "done" means. Keep it short and keep it true.

## Vault map

| Folder | Holds | Trust |
|---|---|---|
| `00 - Inbox/` | Unprocessed captures, one line each | raw |
| `01 - Daily Notes/` | Append-only session log, one file per day | verbatim |
| `entities/` | People, machines, orgs, accounts — stable facts | curated |
| `concepts/` | How things work, definitions, methods | curated |
| `comparisons/` | Side-by-side decisions and their reasons | curated |
| `syntheses/` | Conclusions drawn from several notes | curated |
| `sources/` | Bulk imports quoted from elsewhere | candidate |
| `Resources/Jobs/` | Repeatable procedures with a boot chain | curated |
| `templates/` | Note shapes to copy | reference |

`entities/`, `concepts/`, `comparisons/`, `syntheses/` are curated and citable. `sources/` is bulk: a hit there is a lead, not an answer — verify before repeating it.

## How memory works

Two layers, both local:

1. **This vault** — the durable, inspectable record. Retrieved by the `recall` tool, which returns passages with `path:line` citations and content digests. Nothing is invented; if it is not in a file, it is not recalled.
2. **Episodic memory** — short facts saved with the `remember` tool (decisions, preferences, corrections) with an importance score. Retrieved by `memory_recall` and expired with `forget` when superseded.

The vault wins on conflict. Episodic memory is for what would otherwise be lost between sessions, not for things that deserve a note.

## Rules that do not lapse

1. **Evidence over recall.** Open the file or run the command before claiming state. "Probably" is a task, not an answer.
2. **Cite or abstain.** Every fact from memory comes with `path:line` or a memory id. No citation, no claim.
3. **Checkpoint, don't accrete.** When something durable changes: update the note that owns it, add a line to today's daily note, and `remember` the fact. Create a new note only when no note owns it. Read the write back.
4. **Propose, then write.** The agent proposes; you approve. The `checkpoint` tool never writes by itself.
5. **No secrets in notes.** Store where a credential lives, never the value.
6. **Verbatim daily notes.** Append; never tidy an older day.
7. **Locked decisions stay locked.** Contradicting a prior decision requires surfacing it first.
8. **Verify the date.** Check the system clock before writing a date; a session can cross midnight.

## Where to put things

New fact about a person, machine or account → `entities/<slug>.md` (copy `templates/entity.md`).
New decision with two viable options → `comparisons/<a>-vs-<b>.md`.
New conclusion from several notes → `syntheses/<claim>.md`.
New repeatable procedure → `Resources/Jobs/<job>.md` and a matching boot chain.
Unsure → one line in `00 - Inbox/`, promote later.

Keep every folder index in sync with its folder. An index that lies is worse than no index.

## Session start

1. Read this file.
2. Read today's daily note; check yesterday for unfinished threads.
3. `recall` the task before answering from memory.
4. If the task matches a Job, load that Job and its boot chain only.
