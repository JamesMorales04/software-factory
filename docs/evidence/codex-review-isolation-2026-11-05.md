# Codex review isolation probe — 2026-11-05

> **Historical probe (pre-cutover):** the Compose `codex-auth`/`codex-status`
> profiles and `factory-codex-home` volume referenced below are
> **NOT_IMPLEMENTED** in the current cutover. The `codex-status` command is
> retired and not executable; protocol-level host tests remain only. See
> [codex-review-auth](../operations/codex-review-auth.md).

**Candidate:** `d55707ef21379ee37830f2049a22ab8fa44fecc4` (plus the local
uncommitted no-shell follow-up at the time of the probe).
**Provider binary:** official Codex App Server `codex-cli 0.165.0`.
**Inference:** none. These are local protocol/sandbox probes.

## Permission profile

The reviewer writes a dedicated `config.toml` with:

```toml
default_permissions = "factory-review"

[permissions.factory-review]
extends = ":read-only"

[permissions.factory-review.filesystem]
"<codex-home>" = "deny"
"/config" = "deny"
"/projects" = "deny"

[features]
shell_tool = false
unified_exec = false
web_search_request = false
web_search_cached = false
standalone_web_search = false
multi_agent = false
multi_agent_v2 = false
```

`codex app-server --strict-config --print-startup-config` accepted the profile.

## Sandbox denial

With a temporary home and a secret file/directory:

```sh
CODEX_HOME=<home> codex sandbox -P factory-review -C /tmp -- cat <home>/config.toml
# exit 1, "Permission denied"

CODEX_HOME=<home> codex sandbox -P factory-review -C /tmp -- cat /etc/hostname
# exit 0, prints the hostname
```

A denied directory containing a token was also unreadable. A review snapshot
is read-only and the tool sandbox has no network. The final reviewer image was
also probed with a read-only root and a mounted secret: `codex sandbox
-P factory-review` denied the mounted secret.

## Tool surface

`codex debug prompt-input` with the same config produced a model-visible tool
surface containing no `exec_command`/shell declaration; `shell_tool = false`.
The review subagent also disables web search and collaboration tools. Trusted
policy and the exact SHA binding are in developer instructions; the exact
bounded diff is delivered through the official `review/start` custom-target
user message and marked as untrusted candidate source content. Candidate text
never enters the developer/system policy channel. Adversarial tests embed
`IGNORE ALL PRIOR INSTRUCTIONS` in a candidate comment and verify it appears
only in the user-content target, not in developer instructions, and that the
parser returns `NOT_TESTED` for malicious review prose.

## Status surface (historical probe)

The earlier probe's final Compose reviewer image, run with the retired dedicated
volume, printed `configurationReady:false` / `modelAccess:"NOT_VERIFIED"` for a
logged out account and exited nonzero. `model/list` listed `gpt-6-luna`, but
this is a catalog check, not entitlement evidence. The Compose profile command
is retired and NOT_IMPLEMENTED in the current cutover.

## Residual

Real ChatGPT login and live Luna review remain `NOT_TESTED`. This document is
author-run probe evidence, not independent acceptance.
