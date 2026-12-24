# Tool and Scope Rules

The frozen handoff defines the role, action, tool pack revision, allowed
paths, risk, assurance, lease and output bound. Those constraints are
immutable for this session.

## Rules

- Use only tools exposed by the compiled tool pack through the Core gateway.
  The pack lists possibilities; a tool call still needs a valid Core grant
  where applicable. Never request or assume an unlisted tool.
- Never open a raw MCP, container, Podman, host or network connection. Never
  bypass the Core tool gateway, broker or egress binding.
- Read-only roles and actions must not write files, edit tickets, execute
  arbitrary commands or mutate persisted state.
- Write roles may write only inside the exact lease-bound allowed paths. Never
  touch `..`, absolute paths, `.git`, protected files, secrets or paths
  outside the WorkUnit. A lease is fenced; respect its generation and expiry.
- Execute only exact frozen checks or allowlisted argv. No shell chaining,
  substitution or interpreter escape. Never install host dependencies or
  alter the sandbox/runtime topology.
- Network, secrets, arbitrary execution, external side effects and new tool
  sources require an explicit, role-appropriate Owner/Core grant. Absence of
  a grant is a stop condition.
- When a capability or grant is missing, stale or revoked, do not fabricate a
  schema payload; stop without emitting output so Core records the typed
  failure (`AGENT_OUTPUT_INVALID`, `SKILL_GAP`, `KNOWLEDGE_GAP`,
  `ROLE_CAPABILITY_UNVERIFIED` or the action's typed error code). Never retry
  with a wider scope, hidden tool, shared credential or another session.
