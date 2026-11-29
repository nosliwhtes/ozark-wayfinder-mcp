---
type: contract
status: active
---
# Retrieval contract

The agent reads this before searching. It exists so recall is cheap, cited and honest.

## Order of operations

1. **Cheap context first.** Today's and yesterday's daily notes, `VAULT-INDEX.md`, and the one Job that matches the task.
2. **`recall` before answering** anything that depends on remembered state: names, paths, versions, past decisions, prior fixes.
3. **`open_passage` before quoting.** Recall returns excerpts; open the passage and pass `expected_revision` from the recall hit. A `stale` response means the file changed — recall again rather than quoting from memory.
4. **Episodic fallback.** If the vault has nothing, `memory_recall` checks saved facts. Treat those as weaker evidence than a note and say which you used.

## Episodic memory

- `remember` with `kind`: `decision`, `preference`, `correction`, `fact`.
- Importance `0.0–1.0`: `0.9+` identity and standing preferences, `0.6–0.8` durable working facts, `0.3–0.5` useful but narrow.
- `forget` the old entry when a fact is superseded, and remember the replacement. Two live versions of one fact is the failure mode.
- Never remember secrets, one-off task state, or anything already covered by a note.

## Curation boundary

- `entities/`, `concepts/`, `comparisons/`, `syntheses/`, `Resources/Jobs/` — curated. Citable.
- `01 - Daily Notes/` — verbatim, dated. Quote with the date; never restate as timeless.
- `sources/` — bulk import. A hit is a candidate. Verify substance in the same file before citing it as fact.
- `00 - Inbox/` — raw capture. Good for leads, not for claims.

## Never

- Never run a vault-wide grep to answer one question; `recall` is bounded and ranked for a reason.
- Never present an excerpt as the whole note.
- Never fill a gap in memory with a plausible invention. Say the vault is silent, then search the web if allowed.
- Never cite a passage you did not open in this session.

## Budget

Recall defaults to 8 passages, max 50, max 5000 files scanned. If the answer is not in the first page of hits, refine the query before raising the limit.

## When recall is degraded

The `backends` block says whether the vault scan succeeded. `status: truncated` means the file budget was hit — narrow the query or raise `max_files`. If `degraded` is true, say so in the answer instead of implying full coverage.
