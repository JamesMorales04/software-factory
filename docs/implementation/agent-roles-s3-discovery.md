# Per-role agent runtime — S3 Explorer and Librarian

**Status:** Implemented as an internal-only runtime slice on branch
`factory/agent-roles-discovery-20261125`, rebased onto S2b base `daf45385`
(tree `38a0d2d2`). S2b's Campaign/API/Core runtime wiring is preserved. There is
still **no Explorer/Librarian production call-site**, no Office surface for
these packs and no real-provider run in this slice. Nothing here is independent
verification or Quality Gate acceptance.

**Authority:** [ADR-0049](../architecture/decisions/ADR-0049-per-role-agents-and-operation-supervision.md),
the [agent roles contract](../contracts/agent-roles.md) (§4, §6, §9) and the
S2 [runtime foundation](agent-roles-s2-runtime.md). This document records what
this lane implements and the exact remaining wiring. It is not a capability
claim.

## Implemented

### Independent roles

`native/src/agent_runtime/discovery.rs` adds two runners on the existing
`AgentRuntime`:

- `run_explorer` decodes and validates `factory.evidence_pack.v1`;
- `run_librarian` decodes and validates `factory.knowledge_pack.v1`.

Each runner requires its own `ExecutableAgentRoute` built from the role view
(`ExecutableAgentRoute::from_view`), its own active `agent_sessions` row,
provisioned principal, effective verified route and frozen handoff
(`explore`/`research`). `validate_context` rejects a session/principal,
campaign, operation or role mismatch before any provider call. The handoff must
be `DISPATCHED` or `RUNNING`, assigned to the role session, read-only and
carrying the exact frozen tool-pack revision.

The model call uses the existing `AgentProvider` seam, `ModelGateway`,
model-call reservation ledger and `role_usage` ledger. No paid inference,
credential or real provider ran in this slice; deterministic tests use
`FakeAgentProvider`.

The handoff `inputs` object is typed and closed:

- `explore`: `objective` (required), `paths` (optional, max 16) and `queries`
  (optional, max 8). Core validates every path against the frozen scope before
  reading it.
- `research`: `library` and `query` (required), `version` (optional) and
  `sourceRefs` (optional, max 32). When `sourceRefs` is absent, Core resolves
  the library; when present, Core reads those exact refs.

### Code-owned read-only tool packs

The persisted `ToolPack::Discovery` remains the coarse compile-time pack from
the role definition; an Owner route cannot change it. The exact tool identities
are code-owned in `discovery.rs`:

| Role | Pack id | Exact tools |
|---|---|---|
| `explorer` | `explorer-repository-evidence-v1` | `repository-read`, `search-read`, `evidence-read` |
| `librarian` | `librarian-external-knowledge-v1` | `context7-read`, `source-read` |

`ensure_discovery_route` requires `ToolPack::Discovery` in the definition,
`read_only=true`, `writes_artifacts=false`, verified structured output and tool
calls. A requested tool outside the exact pack is
`DISCOVERY_TOOL_FORBIDDEN`. No write, command, shell or repository-write tool is
exposed by either pack.

### Core-mediated source access

The model never calls an MCP server or fetches a URL. Core prefetches a bounded
bundle through a narrow port and the model only selects, cites and ranks:

- `RepositoryEvidencePort::read_file` / `search` for Explorer;
- `KnowledgeSourcePort::resolve_library` / `read_source` for Librarian.

A production adapter must be wired by Core (see gaps). The ports are the tool
gateway/read boundary; a role never receives a raw MCP connection or a direct
HTTP client. The model prompt contains only the bounded, already-read bundle.

### `factory.evidence_pack.v1`

Core validates after strict schema decode:

- output identity (`campaignId`, `operationId`, `explorerSessionId`);
- `summary`, evidence/claim/unknown counts and requested-tool pack membership;
- every evidence `path` is a safe relative path inside the handoff allowed
  scope and outside the frozen forbidden scope;
- every cited `sha256` is 64 lowercase hex and matches the content re-read
  through the port; `bytes` matches the resolved content;
- optional line ranges are within the resolved file and bounded;
- observed/inferred claims cite a known evidence id; `UNKNOWN` claims do not
  present evidence as fact;
- output bytes do not exceed the handoff `maxOutputBytes`;
- evidence ids, paths, source/claim/summary/unknown text and the prefetched
  repository content are scanned for credential material before they enter the
  prompt or an accepted pack;
- when the handoff allow-set is empty, Core loads the frozen campaign scope and
  applies the union of the handoff and campaign forbidden paths; admission
  rejects an empty allow-set that does not materialize the frozen forbidden
  paths.

### `factory.knowledge_pack.v1`

Core validates after strict schema decode:

- output identity (`campaignId`, `operationId`, `librarianSessionId`);
- source count `1..=32`, unique source ids and `sourceRef`s;
- each `sourceRef` resolves through the port and the model's `title`, `url`,
  `publisher`, `provenance`, `license`, `fetchedAt` and `sha256` match the Core
  resolution exactly;
- `rank` is exactly `1..=n` in output order;
- `provenance` is one of `OFFICIAL_DOCUMENTATION`, `OFFICIAL_CHANGELOG`,
  `STANDARD`, `COMPATIBILITY_DATA`, `CONTEXT7_CATALOG`;
- `license` is recorded (not empty/`unknown`/`none`);
- `fetchedAt`/`lastVerifiedAt` are RFC 3339 and not in the future;
  `reviewAfter` is after `lastVerifiedAt`;
- URLs are parsed with `url::Url`; the scheme must be HTTPS, and userinfo,
  invalid/zero ports, `localhost.`/`.localhost`, loopback, private,
  link-local, unspecified, multicast, broadcast, IPv4-mapped and IPv6
  unique-local/link-local addresses are rejected;
- the port `SourceDocument` carries `fetchedAt`, `lastVerifiedAt`,
  `reviewAfter`, `license` and content; the model must match those values
  exactly, and a `snippet` must be a literal substring of the resolved source
  content;
- source text, summary, unknowns and the resolved source content are scanned
  for credential material, including `Authorization`/`Bearer`, API-key and
  password headers;
- output bytes do not exceed the handoff `maxOutputBytes`.

Both schemas are generated from Rust with `schemars`, closed with
`additionalProperties: false`, and decoded with `jsonschema` plus strict serde.
Unknown write/authority fields are rejected; model output never grants
authority, tools or scope.

### Migration `0100_agent_discovery_roles.sql`

Migration 0089 seeded `explorer` and `librarian` with
`requires_structured_output = 0`, which is incompatible with their typed output
schemas. Migration 0100 is a code-owned definition correction: it drops and
recreates the immutability triggers around a single `UPDATE` that sets
`requires_structured_output = 1` for those two roles. It adds no table and does
not rewrite 0094–0099. Durable output/usage records continue to use the
existing `role_verdicts` and `role_usage` ledgers.

### Verdict validation and frozen paths

`validate_output_for_schema` now has explicit
`factory.evidence_pack.v1` and `factory.knowledge_pack.v1` branches, so Core
can record a VALID `role_verdict` and complete an `explore`/`research` handoff
without an `unsupported role output schema` error. The verdict pass re-applies
the strict schema, path/forbidden scope, tool-pack membership, claim/rank,
freshness, licence, URL and secret checks; the runner remains the pass that
re-resolves repository refs and knowledge sources through the ports.

When a handoff has an empty allow-set, admission requires it to materialize the
Core-frozen forbidden paths, and the Explorer runner also loads the campaign
scope and applies the union of campaign and handoff forbidden paths. An empty
allow-set therefore never means an unrestricted read.

### Decision mechanisms

| Mechanism | Use |
|---|---|
| `DETERMINISTIC` | route/tool-pack/handoff identity, scope, ref/hash/size resolution, bounds, ranking, freshness, licence, secret scan |
| `MODEL` | evidence selection/explanation and knowledge ranking |
| `HYBRID` | model proposal + Core validation; only the validated proposal is returned |

## Tests run (implementer self-test)

```sh
cargo fmt --all -- --check
cargo check --all-targets --features test-support
cargo clippy --all-targets --features test-support -- -D warnings
cargo test --lib agent_runtime::discovery
cargo test --lib db::agent_runtime
cargo test --lib
cargo test --test migration_agent_roles_legacy
cargo test --features test-support --bin factory-core agent_role
cargo test --features test-support --bin factory-core campaign
```

Results at this rebased candidate:

- 21 discovery tests pass;
- full library suite: 1512 passed, 4 ignored;
- `db::agent_runtime` tests: 17 passed;
- migration legacy tests: 4 passed (including S2b migration 0103);
- Core agent-role tests: 3 passed;
- Core campaign/API wiring tests: 7 passed;
- the canonical all-targets check uses `--features test-support`; a
  default-feature `cargo check --all-targets` does not compile the pre-existing
  test-support-gated targets, so it is not a supported lane.

The 21 discovery tests cover: distinct effective routes/packs/models for the
two roles; valid packs; a route with a wider code-owned pack; unresolvable refs;
hash and size mismatches; prohibited and out-of-scope paths without a port
read; oversized output; a tool outside the pack; write/authority fields; a
FAILED/UNVERIFIED capability with zero provider and port calls; handoff assigned
to another role; unbacked/unknown claims; unresolved sources and metadata
mismatch; unsorted ranks; missing/stale licence/freshness; stale sources claimed
as new; invented snippets; secret headers, ids and content; SSRF/private/
link-local/IPv6 URLs and invalid ports; explicit `sourceRef` reads; verdict
validation for both schemas; empty allow-set plus frozen forbidden paths;
closed read-only schemas; path control characters; `libraryId` token, control,
length and unsupported-character rejection; case-insensitive HTTPS/HTTP scheme
handling; and migration 0100.

These are implementer self-tests only. They are not independent verification,
acceptance, a real provider run or Office acceptance.

## Rebase onto S2b

The S3 branch was rebased from `24ea78f4` onto `daf45385` (S2b tree
`38a0d2d2`). The only textual conflict was in
`native/src/db/agent_runtime.rs`: S2b added
`agent_latest_work_graph_revision` at the same insertion point as S3's
`agent_campaign_path_scope`. Both methods are retained; no S2b campaign/API or
Core method was dropped. Migrations 0094–0103 were not rewritten. S2b's
Campaign, API, Core wiring and supervisor policy tests remain green.

## Review repairs in this candidate

- Replaced the ad-hoc HTTPS check with `url::Url` plus IPv4/IPv6 address
  classification: loopback, RFC1918 private, link-local, unspecified,
  multicast, broadcast, IPv6 unique-local/link-local, IPv4-mapped equivalents,
  `localhost.`/`.localhost`, userinfo and invalid/zero ports are rejected. The
  scheme is matched case-insensitively after `url` normalization (`HTTPS://`
  is accepted; `HTTP://` reports `must use HTTPS`, not `no host`), while a raw
  empty-authority check rejects `https:///...`.
- Extended the credential detector to `Authorization`/`Bearer`,
  `X-API-Key`/`API-Key`, `password`/`passwd`, `access_token` and normalized
  variants, and applied it to evidence/source ids, `sourceRef`, paths,
  repository content, resolved source content and output text.
- Added `lastVerifiedAt`/`reviewAfter` to the `SourceDocument` port and require
  exact model matches; a `snippet` must be a literal substring of the resolved
  content. Old sources cannot be relabelled as freshly verified and snippets
  cannot be invented.
- Added evidence/knowledge branches to `validate_output_for_schema` for verdict
  and `COMPLETED` recording without an unsupported-schema failure.
- Validated the resolved Context7 `libraryId` with the same bounded identifier
  rules (control characters, unsupported characters, secret material and
  length) before it enters the prompt.
- Materialized frozen forbidden paths for an empty allow-set in both admission
  and the Explorer runner.
- Added a migration test that asserts exactly the two discovery rows changed,
  the other role flags are unchanged, and the 0100 immutability triggers reject
  update/delete.

## Exact gaps / remaining wiring

1. **Core production call-site.** `native/src/bin/core.rs` is unchanged. No
   campaign currently creates Explorer/Librarian sessions or emits `explore` /
   `research` handoffs, prefetches inputs, invokes these runners, records a
   `role_verdict` or transitions the handoff to `COMPLETED`. The verdict
   validator now accepts both discovery schemas, but the call site that uses it
   is not wired. The old path is retained until parity and the S6 removal gate.
2. **Production source ports.** `RepositoryEvidencePort` needs a Core adapter
   over the existing exact-commit `project_files::read_project_file` plus
   bounded search; `KnowledgeSourcePort` needs a Core adapter over the existing
   tool gateway (`context7.resolve-library-id`, `context7.query-docs`) with
   provenance/licence/freshness metadata from a Core catalog. Neither adapter
   exists in this slice; there is no raw MCP fallback.
3. **Office.** No role matrix row, evidence-pack projection, knowledge-pack
   projection, source/provenance panel or controls exist. Per the lane
   instruction, `docs/product/capabilities.yaml`,
   `docs/product/office-parity.json` and `docs/roadmap/ROADMAP.md` were not
   changed.
4. **Route configuration.** Explorer/Librarian routes remain disabled and
   unconfigured by default (0089). An Owner must persist an exact enabled
   verified route before dispatch; 0100 changes only the code-owned structured
   output flag.
5. **Provider-native tool loop.** This slice uses one bounded completion and
   Core-side prefetch. The model receives no provider-native tool definitions;
   `requestedTools` is an audit/validation signal only. If the target
   architecture requires the model itself to invoke tools, a separate bounded
   tool loop with the same pack/scope checks is still needed.
6. **Real provider/UAT.** No paid inference, credential, Compose run or UAT.
   The gateway adapter compiles but is not exercised with a real provider here.
7. **Fallback/scheduler/backpressure.** No per-role fallback, queue integration
   or scheduler wiring for these runners; the S2 gaps remain.

Until items 1, 2 and 3 land, this lane is **implemented but not complete** and
must not be described as a delivered user-facing discovery capability.
