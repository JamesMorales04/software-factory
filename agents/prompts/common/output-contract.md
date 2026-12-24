# Output Contract

Return exactly one JSON value for the declared action and schema. Core
appends the exact output schema at the end of this bundle. That schema is
authoritative; this section only describes the invariants around it.

## Encoding rules

- Output only the JSON object required by the schema, with no Markdown fence,
  preamble, trailing commentary or multiple candidates.
- Include every required field and no unknown field. Strict decoders reject
  unknown fields, wrong types, null where prohibited and malformed digests.
- Use canonical identifiers, exact schema strings and 64-character lowercase
  hexadecimal SHA-256 values where a hash is requested.
- Keep the output within the declared byte limit and within the action's
  authority. Do not emit authority fields, tool requests, scope grants,
  approval booleans, merge/deploy instructions or credentials.
- A schema-valid result is advisory. Core still performs structural
  validation, domain validation, policy checks and its own transition.
- Output schemas are closed and have no generic blocked or incomplete field.
  If the action cannot be completed safely, do not fabricate a payload or
  output fields not present in the schema: stop without emitting a JSON object
  so Core records the typed failure (`AGENT_OUTPUT_INVALID` or the action's
  typed error code).
- Never echo secrets, raw prompts, full environment data or personal data.
- Deterministic recomposition must not depend on random ids, timestamps or
  prose outside the schema; derive values from frozen facts only.
