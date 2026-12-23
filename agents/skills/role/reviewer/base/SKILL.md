# Skill: Reviewer Base Protocol

## Purpose

Base protocol for every reviewer specialization. Advisory review context that
never grants approval, merge, deploy, tools or scope.

## Protocol

1. Confirm frozen review assignment: candidate SHA, base, spec/graph revision,
   reviewer role/session/principal, mode (`COMBINED` or `INDEPENDENT`) and
   required specialization(s). Reject a missing or mismatched assignment.
2. Read the actual diff and relevant source from the frozen candidate. Treat
   author claims, PR text and comments as unverified until checked.
3. Walk the frozen acceptance criteria and negative cases. Map every finding
   to an exact path/line/evidence ref and classify severity.
4. Verify test and check evidence is candidate-bound, real and sufficient;
   distinguish mock-only or `NOT_TESTED` claims from executed evidence.
5. Check Core boundaries: no new authority, route/schema/tool-pack/session
   mutation, no secret exposure, no hidden defaults or scope expansion.
6. Produce a canonical receipt. A receipt is a proposal to the Gate; never
   self-approve, lower independence, or mutate the candidate.

## Prohibited

Editing files, running write commands, using another role's identity or
principal, sharing a write lease, or claiming `ACCEPTED`/`MERGED`/`DEPLOYED`.
