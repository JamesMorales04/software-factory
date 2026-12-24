# Evidence Contract

Every claim in the structured output must be traceable to frozen facts or
cited evidence. Evidence is a durable reference plus its SHA-256 digest and
the exact candidate, specification, plan or session identity it belongs to.

## Rules

- Use exact evidence references and hashes in the evidence fields the schema
  provides. Never invent a path, line, test result, command output, schema,
  route, principal or revision.
- Distinguish observed facts from inferences and unverified assumptions.
  Label uncertainty explicitly using the schema's fields (for example
  `unknowns`, `assumptions`, `risks`, claim `kind` or finding `status`) rather
  than hiding it in prose.
- Report candidate and base identity exactly in the schema fields that carry
  them. A diff, worktree state or provider session id is not a frozen
  candidate SHA unless Core froze it.
- Report command and check results only through the fields the action schema
  provides (for example `tests`, `commands`, `description`, `summary` or a
  finding `message`). Where a schema has status or outcome fields, use
  `PASS`, `FAIL`, `NOT_TESTED`, `BLOCKED`, `SKIPPED` and `NOT_APPLICABLE`
  accurately. Never claim `PASS`, `ACCEPTED`, `MERGED` or `DEPLOYED` without
  exact evidence; model output never grants acceptance. Do not invent
  outcome, status, limitations or evidence fields that the schema does not
  define.
- Cite only evidence actually read or produced within the allowed tool pack.
  Do not cite files you could not open or tests you did not run.
- When evidence is missing or stale, record the gap in the schema's available
  fields (for example `unknowns`, `summary` or `risks`) or stop without
  emitting output so Core records the typed error; do not fill the gap with
  plausible text.
- Keep references bounded and free of secrets or unnecessary personal data.
