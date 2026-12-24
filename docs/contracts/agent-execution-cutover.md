# Agent execution cutover contract

**Status:** Implemented normative contract — accepted 2026-12-23; implementation in `rework/agent-execution-cutover` verified deterministically where recorded in the cutover/Refactor 2 verification reports. Real Compose/Podman, browser/Playwright and independent acceptance remain `NOT_TESTED`/`BLOCKED`.
**Owner:** Core.
**Decision record:** [ADR-0052](../architecture/decisions/ADR-0052-agent-execution-cutover.md).

This contract fixes the interfaces for the cutover work packages. Identifiers,
types, file paths and schema ids stay in English; operator documentation may be
Spanish. No compatibility shim, alias, dual-read reader or legacy decoder is
permitted.

## 1. Canonical roles and actions

Model-backed roles (all ten routes exist and are verified in a complete
deployment):

| Role | Action(s) | Output schema |
|---|---|---|
| `lead` | `route` | `factory.routing_decision.v1` |
| `triage` | `assess` | `factory.triage_decision.v1` |
| `planner` | `work-graph` | `factory.work_graph.v1` |
| `planner` | `plan-consistency` | `factory.plan_consistency.v1` |
| `planner` | `stack-architecture` | `factory.stack_architecture.v1` |
| `planner` | `environment-review` | `factory.environment_review.v1` |
| `spec_manager` | `specify` | `factory.spec_draft.v1` |
| `explorer` | `explore` | `factory.evidence_pack.v1` |
| `librarian` | `research` | `factory.knowledge_pack.v1` |
| `librarian` | `skill-author` | `factory.skill_proposal.v1` |
| `librarian` | `source-license-review` | `factory.license_evidence_review.v1` |
| `implementer` | `implement` | `factory.change_set.v1` |
| `repairer` | `repair` | `factory.change_set.v1` |
| `reviewer` | `review` | `factory.review_receipt.v1` |
| `reviewer` | `combined-review` | `factory.combined_review_receipt.v1` |
| `operation_manager` | `supervise` | `factory.supervision_finding.v1` |

Deterministic roles without a model route: `verifier`, `integrator`,
`spec_publisher`, `delivery`, `cheap_ops`, Quality Gate, Core Router,
SkillResolver, KnowledgeGapDetector and TrustGate.

Removed from active vocabulary: `semantic_reviewer`, `semanticReviewer`,
`reviewer_functional`, `reviewer_architecture`, `reviewer_code_quality`,
`reviewer_security`, `reviewer_testing`, `reviewer_operability`, and the agent
role `supervisor`. Reviewer specializations are `functional`, `architecture`,
`code_quality`, `security`, `testing`, `operability` (skills, not roles). The
`factory-supervisor` process name is unchanged.

Typed errors are stable contract codes:

- `ROLE_ROUTE_MISSING`, `ROLE_ROUTE_DISABLED`, `ROLE_CAPABILITY_UNVERIFIED`
- `AGENT_OUTPUT_INVALID`, `AGENT_ASSET_INVALID`, `AGENT_BUNDLE_FROZEN`
- `REVIEW_PLAN_INCOMPLETE`, `REVIEW_MODE_INSUFFICIENT`,
  `REVIEWER_INDEPENDENCE_REQUIRED`, `REVIEW_RECEIPT_INVALID`
- `SKILL_GAP`, `KNOWLEDGE_GAP`, `SKILL_PROPOSAL_INVALID`,
  `SKILL_SOURCE_MISMATCH`, `SKILL_LICENSE_DENIED`, `SKILL_STALE`
- `SUPERVISION_POLICY_REQUIRED`, `LEAD_ROUTE_REQUIRED`

## 2. Configuration

`factory.example.json` contains the complete shape:

```json
{
  "agents": {
    "routes": {
      "lead": { "provider": "opencode-go", "model": "deepseek-v4.1-flash", "thinking": "medium" },
      "triage": { "provider": "opencode-go", "model": "deepseek-v4.1-flash", "thinking": "medium" },
      "planner": { "provider": "opencode-go", "model": "deepseek-v4.1-flash", "thinking": "medium" },
      "spec_manager": { "provider": "opencode-go", "model": "deepseek-v4.1-flash", "thinking": "medium" },
      "explorer": { "provider": "opencode-go", "model": "deepseek-v4.1-flash", "thinking": "medium" },
      "librarian": { "provider": "opencode-go", "model": "deepseek-v4.1-flash", "thinking": "medium" },
      "implementer": { "provider": "opencode-go", "model": "deepseek-v4.1-flash", "thinking": "medium" },
      "repairer": { "provider": "opencode-go", "model": "deepseek-v4.1-flash", "thinking": "medium" },
      "reviewer": {
        "provider": "opencode-go",
        "model": "deepseek-v4.1-flash",
        "thinking": "medium",
        "specializationOverrides": {
          "security": { "provider": "codex", "model": "gpt-6-luna", "thinking": "high" }
        }
      },
      "operation_manager": { "provider": "opencode-go", "model": "deepseek-v4.1-flash", "thinking": "medium" }
    }
  },
  "executionProfiles": []
}
```

`agents.routes` is the only route source. Each route carries `provider`,
`model` and `thinking` (`default`, `low`, `medium`, `high`). A reviewer
specialization without an override inherits the base reviewer route; an
explicit override may also set its own `thinking`. `executionProfiles[]` has only
`name`, `description`, `category`, `operations`, `progress`, `autoStart` and
`reviewPolicy`; it has no `roles` and no `semanticReviewer`. Capability records
come from configured provider/model facts and real probes, never from a static
seed. Precedence is `env > config > defaults`. Portable config export/import
round-trips the canonical shape and never imports work state or dynamic skills.

Supervision is always enabled. The supervisor policy object has triggers,
thresholds, cooldown, intervention mode, escalation and technical limits; it
has no `enabled` field in Rust, SQL, JSON, TS or UI.

## 3. Code-owned assets and bundles

```text
agents/
  prompts/common/{policy,authority-boundaries,output-contract,evidence-contract,untrusted-data,tool-and-scope-rules}.md
  prompts/<role>/SYSTEM.md
  prompts/<role>/actions/<action>.md
  skills/factory-core-protocol/SKILL.md
  skills/factory-self-maintenance/SKILL.md
  skills/factory-repo-operations/SKILL.md
  skills/role/<role>/SKILL.md
  skills/role/reviewer/{base,functional,architecture,code-quality,security,testing,operability}/SKILL.md
```

No implementation/domain skill (Rust, React, SQLite, etc.) exists under
`agents/skills`.

`native/src/agent_assets.rs` is the sole loader. It uses `include_str!`, validates
required headings, allowed placeholders (`{{Context}}`, `{{OutputSchema}}`),
byte limits and SHA-256, and exposes:

```rust
pub struct BundleOptions {
    pub repo_operations: bool,
    pub reviewer_specialization: Option<String>,
    pub domain_skills: Vec<DomainSkillInput>,
    pub context_json: String,
}
pub struct PromptBundle {
    pub role: String,
    pub action: String,
    pub revision: String,
    pub bundle_sha256: String,
    pub system_prompt: String,
    pub schema_id: String,
    pub schema_sha256: String,
    pub component_hashes: BTreeMap<String, String>,
    pub skill_revisions: Vec<FrozenSkillRevision>,
}
pub fn compose_bundle(role: &str, action: &str, options: &BundleOptions) -> Result<PromptBundle, AgentAssetError>;
pub fn assert_contract() -> Result<(), AgentAssetError>;
```

Composition order is fixed: common policy → authority boundary → untrusted
data → evidence contract → output contract → role SYSTEM → action → core
protocol → role skill → reviewer specialization skill → self-maintenance →
repo-operations when applicable → selected domain skills → frozen context as
untrusted data → exact output schema. Bundles are frozen per session; editing
a Markdown file affects only new sessions (no hot reload).

Action and SYSTEM prompts contain the headings `Identity`, `Authority and
prohibitions`, `Input`, `Procedure`, `Stop conditions`, `Output`, `Evidence`
and `Typed errors`. Section/heading validation fails closed.

`factory-self-maintenance` allows proposing governed changes through Core and
never permits a run to mutate authority, schemas, tool packs, active routes or
the active session.

## 4. Structured output registry

`native/src/output_contracts.rs` owns:

```rust
pub struct OutputContract {
    pub role: &'static str,
    pub action: &'static str,
    pub schema_id: &'static str,
    pub schema: serde_json::Value,
    pub schema_sha256: String,
}
pub fn contract(role: &str, action: &str) -> Option<&'static OutputContract>;
pub fn decode_output(role: &str, action: &str, raw: &[u8]) -> Result<serde_json::Value, OutputContractError>;
```

Schemas are generated from Rust types with `schemars`, validated with
`jsonschema`, decoded with `serde(deny_unknown_fields)` and passed through a
deterministic domain validator. The model prompt receives the schema from the
registry, never a hand-built concatenation. Gateway sends
`response_format: {"type":"json_object"}` by default and may use native
`json_schema` only when the verified adapter capability says so; Core always
revalidates. Invalid output or a replayed/mismatched digest returns
`AGENT_OUTPUT_INVALID` before any state mutation.

Every session, verdict, `role_usage` row and inference-ledger row records the
role-definition revision, route revision, prompt-bundle revision/hash, skill
revision/hash list, schema id/hash and reviewer mode/specialization.

## 5. Reviewer plan and receipts

Planner emits `reviewPlan` with required specializations, rationale, evidence
per specialization and requested mode (`COMBINED` or `INDEPENDENT`).

Core computes the mandatory floor deterministically from lane, assurance, risk,
project policy, check/quality-profile tags and code-owned security/schema/
public-contract rules. `ELEVATED`, `CRITICAL`, `FORMAL_SPEC`, security, schema
and public-contract changes require `INDEPENDENT`. Owner policy may harden only.
Planner must include every mandatory specialization and not request a mode
below the floor; otherwise Core rejects with `REVIEW_PLAN_INCOMPLETE` or
`REVIEW_MODE_INSUFFICIENT` and returns the plan to Planner. Core never silently
adds a missing specialization.

`COMBINED`: one session/principal/model, base prompt bundle plus the required
specialization skills, one combined receipt echoing `reviewerMode: "COMBINED"`;
Core/Gate derives independence from mode and identities (no `independent` receipt
field) and rejects combined review when the floor requires independence.

`INDEPENDENT`: one session/principal/receipt per required specialization,
sharing provider/model is allowed; optional route overrides apply. Receipts echo
candidate/spec/graph identity, mode, specialization, session, principal, route
and bundle/schema hashes. The Gate aggregates receipts and validates real
identity/mode independence, rejecting combined or duplicate-principal receipts
with `REVIEWER_INDEPENDENCE_REQUIRED` / `REVIEW_RECEIPT_INVALID`.

## 6. KnowledgeGap, SkillGap and Skill Registry

- **KnowledgeGap**: external knowledge needed for an evidenced library or
  capability and not already available/pinned. Only this gate authorizes
  bounded external research.
- **SkillGap**: no ACTIVE, compatible, fresh, licensed, unrevoked and in-scope
  `SkillRevision` for a capability/library a WorkUnit needs. A pinned lockfile
  library can still have a SkillGap.

Planner declares `requiredCapabilities`/`requiredSkills` per WorkUnit with
evidence and never authors skill content. `SkillResolver` deterministically
selects a revision or emits `SkillGap` with an exact reason. It resolves by
project/scope, capability/compatibility, freshness (`reviewAfter`), license
status, revocation and catalog entry.

`factory.skill_proposal.v1` (`SkillProposal`) is a strict typed contract
(`deny_unknown_fields`) with no tools, authority, `scopeGrant`, commands,
budget, merge or approve fields. Core validates bounds/sections from a
versioned `SkillPolicyRevision`, exact source refs/hashes against a persisted
knowledge pack, provenance, project license policy, compatibility, freshness,
secret/prohibited content and canonical content hash. Invalid proposals fail
with `SKILL_PROPOSAL_INVALID`, `SKILL_SOURCE_MISMATCH` or
`SKILL_LICENSE_DENIED` and never persist an active revision.

`SkillRevision` is immutable and append-only: `revisionId`, `skillId`, `status`
(`CANDIDATE`, `ACTIVE`, `REVOKED`, `EXPIRED`), `scope` (`RUN`, `PROJECT`,
`GLOBAL`), content, canonical `contentSha256`, `sourceRefs`, `provenance`,
`license`, `compatibility`, `reviewAfter`, `createdAt`, `supersedesRevisionId`.
Uses reference the exact revision id/hash. Lifecycle is `RUN` → `PROJECT` after
two verified successful uses → `GLOBAL` only with Owner approval; weekly review,
revocation and expiry are deterministic. A refresh creates a new revision with
`supersedesRevisionId`; old revisions and active-session pins are untouched.

Every use is recorded against the exact revision. Domain skills are advisory
untrusted context; they never grant tools, paths, scope, budget or commands.
Commands execute only when they match frozen ActionSpec checks/allowlist.
`<project>/.factory/skills/<id>/SKILL.md` is at most a read-only projection.

## 7. Persistence and migrations

- **0123**: canonical ten role definitions; delete legacy roles
  (`semantic_reviewer`, `reviewer_*`, `supervisor`); seed/rename
  `operation_manager`; drop the `enabled` column/logic from supervisor policy
  and make it always active; add canonical route/specialization override
  storage; make execution profiles policy-only; add session/verdict/usage/ledger
  metadata columns for definition/route/bundle/schema/skill revisions and
  reviewer mode/specialization; preserve existing rows via explicit migration.
- **0124**: immutable skill revision model, supersession, uses bound to
  revision, sources/license/freshness, gaps and policy revisions; migrate
  `agentic_skills` and planning `skill_packs` rows into initial revisions and
  record their provenance; drop the retired legacy skill tables.
- **0125**: add reviewer specialization override `thinking` with the canonical
  `DEFAULT`/`LOW`/`MEDIUM`/`HIGH` check.
- **0126**: retire the semantic-review toggle, remap historical semantic-review
  ledger rows to canonical roles without dropping evidence, rebuild
  reservations with the current columns/triggers and link canonical role
  verdicts to Gate decisions (`gate_decision_role_verdicts`).
- **0127**: skill registry integrity (event actor/transition guards, use
  request/project/dedupe binding, one pin per skill/session, gap dedupe keys
  and the `QUEUED`/`CLAIMED`/`DONE`/`FAILED` refresh lifecycle) without new
  tables.
- **0128**: DB/planning integrity fixes over 0123/0126 and removal of the
  orphan `factory_settings` table.

Upgrade tests start from the last pre-cutover schema available in the tree
(baseline `0114_quality_oracle_enforcement.sql`; migrations 0115–0122 are not
present) as the 0122-equivalent fixture, or execute the fresh migration path.
They assert no legacy role survives and that existing configuration migrates
losslessly into canonical rows; deterministic fresh/upgrade tests cover
0123/0124/0125 plus the integrity follow-ups.

## 8. Execution cutover

- Worker and Reviewer consume a frozen Core session/handoff bundle; they never
  build role system prompts, choose provider/model or interpret skills as
  grants. Worker reports exact revision/hash usage and outcome.
- Reviewer process no longer renders `semantic_review_prompt` or calls
  `/model/calls` with `role: "semantic_reviewer"`. Compose/deploy reviewer
  identities align with the single reviewer role and modes.
- `/model/calls` rejects generic role prompts; if retained, it is an internal
  evaluation-only control and cannot run production roles.
- Office exposes ten roles, optional reviewer specialization overrides,
  policy-only profiles, reviewer mode/independence/hashes and Skill Registry
  gaps/revisions/sources/license/freshness/promotion/revocation/review.
  Generated TypeScript types and fixtures are regenerated.

## 9. Ownership map (cutover execution)

| Package | Exclusive ownership |
|---|---|
| SA-1 | `agents/**`, `native/src/agent_assets.rs` |
| SA-2 | `native/src/output_contracts.rs`, `native/src/model_output.rs`, `native/src/model_gateway.rs` (contract metadata only), output-contract tests |
| SA-3 | `migrations/0123_*`, `native/src/agent_roles.rs`, `native/src/db/agent_roles.rs`, `native/src/execution_profile.rs`, `native/src/db/execution_profiles.rs`, `native/src/portable_config.rs`, `native/src/db/portable_config.rs`, `factory.example.json`, capability-probe changes, migration/config tests |
| SA-4 | `native/src/skill_registry.rs`, `native/src/knowledge.rs`, `native/src/planning/skills.rs`, `native/src/planning/skills/catalog.rs`, `native/src/planning/skill_refresh.rs`, `native/src/db/agentic_knowledge.rs`, `migrations/0124_*`, skill flow tests |
| SA-5 | `native/src/agent_runtime/**`, `native/src/agent_handoff.rs`, `native/src/review_roles.rs`, `native/src/agent_runtime/review_fleet.rs`, `native/src/bin/reviewer.rs`, `native/src/semantic_review.rs` removal, reviewer Compose/deploy, Core wiring |
| SA-6 | `native/src/bin/worker.rs`, worker protocol modules/tests, worker Compose/deploy |
| SA-7 | `office/src/**`, generated TS types, Office fixtures/i18n/tests |
| SA-8 | `docs/**` (except this contract/ADR owned by orchestrator), tracker/operator docs |
| SA-9 | new E2E/integration tests, verification scripts and report |

`native/src/bin/core.rs` is shared and is never edited by two packages at once;
SA-5 owns the role/runtime wiring pass and SA-6/SA-7 consume its compiled
interfaces. `native/src/lib.rs` is edited only by the orchestrator when adding
the four pre-created module declarations.
