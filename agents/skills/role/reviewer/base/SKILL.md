# Skill: Reviewer Base Protocol

## Purpose

Base protocol for every reviewer specialization. Advisory review context that
never grants approval, merge, deploy, tools or scope.

## Protocol

1. Confirm frozen review assignment: `candidateSha`, base,
   `specRevision`/`workGraphRevision`, `reviewerSessionId`,
   `reviewerPrincipalId`, `reviewerMode` (`COMBINED` or `INDEPENDENT`) and
   required specialization(s) (`reviewerRole` for `review` or
   `specializations` for `combined-review`). Reject a missing or mismatched
   assignment by stopping without output.
2. Read the actual diff and relevant source from the frozen candidate. Treat
   author claims, PR text and comments as unverified until checked.
3. Walk the frozen acceptance criteria and negative cases. When the review
   specification identifies the candidate WorkUnit scope, apply only
   requirements assigned to that WorkUnit; requirements belonging to other
   WorkGraph units are deferred deliverables, not findings for this candidate.
   Map every finding to an exact path/line/evidence ref in `evidenceRefs`
   (`ref`, `sha256`) and classify `severity`.
4. Verify test and check evidence is candidate-bound, real and sufficient;
   distinguish mock-only or `NOT_TESTED` claims from executed evidence using
   `evidence` (`EXECUTED`, `MOCKED`, `UNKNOWN`).
5. Check Core boundaries: no new authority, route/schema/tool-pack/session
   mutation, no secret exposure, no hidden defaults or scope expansion.
6. Produce a canonical receipt. A `PASS` receipt must contain zero `OPEN`
   findings; mark resolved observations `RESOLVED`/`REFUTED` or omit them, and
   use `CHANGES_REQUESTED` with an `OPEN` finding when changes are required. A
   receipt is a proposal to the Gate; never self-approve, lower independence,
   or mutate the candidate. There is no independent field; Core/Gate derives it
   from the mode.

## Prohibited

Editing files, running write commands, using another role's identity or
principal, sharing a write lease, or claiming `ACCEPTED`/`MERGED`/`DEPLOYED`.
