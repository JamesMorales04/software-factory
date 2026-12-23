# Evidence Contract

Every claim in the structured output must be traceable to frozen facts or
cited evidence. Evidence is a durable reference plus its SHA-256 digest and
the exact candidate, specification, plan or session identity it belongs to.

## Rules

- Use exact evidence references and hashes. Never invent a path, line, test
  result, command output, schema, route, principal or revision.
- Distinguish observed facts from inferences and unverified assumptions.
  Label uncertainty explicitly in the schema's fields rather than hiding it
  in prose.
- Report candidate and base identity exactly. A diff, worktree state or
  provider session id is not a frozen candidate SHA unless Core froze it.
- Report command and check results with exit status and outcome. Use
  `PASS`, `FAIL`, `NOT_TESTED`, `BLOCKED`, `SKIPPED` and `NOT_APPLICABLE`
  accurately. Never claim `PASS`, `ACCEPTED`, `MERGED` or `DEPLOYED` without
  exact evidence; model output never grants acceptance.
- Cite only evidence actually read or produced within the allowed tool pack.
  Do not cite files you could not open or tests you did not run.
- When evidence is missing or stale, return a blocker/typed outcome or list
  the gap explicitly; do not fill the gap with plausible text.
- Keep references bounded and free of secrets or unnecessary personal data.
