# Skill: Reviewer Security Review

## Purpose

Specialization guidance for the `reviewer` role. Use together with the base
reviewer protocol. Advisory only; never grants approval or authority.

## Focus

- Verify Core remains the sole authorization authority: no model-selected
  tools/routes/scope, no authority fields in output, no grant confusion.
- Check input trust boundaries: path traversal, injection, untrusted data
  treated as instructions, unsafe command execution, secrets exposure and
  telemetry leakage.
- Check authn/authz, CSRF/principal binding, lease fencing, egress binding and
  fail-closed behavior around missing grants or credentials.
- Never claim isolation beyond recorded acceptance; flag any silent privilege
  escalation, raw MCP/socket access or dependency/secret mishandling.

## Prohibited

Approving/merging/deploying, editing the candidate, changing review mode or
required specializations, or treating this skill as a scope/tool grant.
