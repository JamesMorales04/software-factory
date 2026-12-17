# Environment builder Rust entrypoint cutover — 2026-11-25

**Status:** implementer evidence under `TRUSTED_LOCAL`. This is not independent
acceptance, Quality Gate approval, PR/merge or deployment evidence. It records
the exact cutover from the former Python entrypoint to the Rust
`factory-environment-builder` binary.

**Base:** integration `70d233b377266c7610df73c0b21b98ba71c1368b` (tree
`a3d12196ad3d72b52e3ac7f379b6116b0bc90bcd`), branch
`factory/builder-cutover-v2-20261125`. The commit containing this record is the
candidate; the v1 branch is superseded.
**Owner authorization:** the Product Owner authorized the cutover, wrapper/image
parity and build.
**Security:** the builder runs `TRUSTED_LOCAL`; a container is not isolation
certification and no isolation is claimed.

## 0. Integration-bound final images (c0b9e3f5)

Final product images were rebuilt from the integration commit
`c0b9e3f54e65402d8808cc8491bc7d12e5a3df67` (tree
`4df4f523db02ef598b39755932f65af2d8fa1568`) in a detached worktree with
`dirty_count=0`:

| Image | Tag | Image ID | Build |
|---|---|---|---|
| Builder | `localhost/software-factory-environment-builder:cutover-c0b9e3f54e65` | `sha256:2d0144c9858d34298e9da7de37ab63843785c4787b6dc97b278b9ae92488b9a9` | exit 0 |
| Core | `localhost/software-factory-core:cutover-c0b9e3f54e65` | `sha256:9ce4b0036dbfff98adb1079436a66e39b808dff49d1dfca7909f7921bd1bc015` | exit 0 |

Logs:
`integration-c0b9e3f5-builder-image-20261125T192726Z.log` and
`integration-c0b9e3f5-core-image-20261125T193332Z.log`.

`descriptor` and `self-test` were byte-identical to the Python reference in
`/tmp/opencode/builder-python-ref`, and
`scripts/environment-builder.sh descriptor` passed. The builder image contains
`/usr/local/bin/factory-environment-builder`, has no
`/opt/factory-environment-builder` and keeps the Rust entrypoint. This tag
superseded `cutover-3bac33f3` for product use.

### Final product tag (95e6e173)

Integration advanced to `95e6e1734f39b1f26a8ff7379c53b363cdf09d90` (tree
`e77c25d7b4d2302d7916aef3d8a5f9261ece597e`) with a docs-only delta from
`c0b9e3f5`: `git diff --name-only c0b9e3f5 95e6e173` returns only
`docs/evidence/environment-builder-rust-cutover-2026-11-25/README.md`, and no
path copied by either Containerfile changed. The existing images were
retagged, not rebuilt; both tags resolve to the same IDs:

```text
builder cutover-c0b9e3f54e65 -> 2d0144c9858d…
builder cutover-95e6e173     -> 2d0144c9858d…
core    cutover-c0b9e3f54e65 -> 9ce4b0036dbf…
core    cutover-95e6e173     -> 9ce4b0036dbf…
```

`cutover-95e6e173` is the final product tag and is byte-identical to
`c0b9e3f5` because the delta is docs-only. `descriptor` exited 0 and
`scripts/environment-builder.sh descriptor` exited 0 with the final tag.
Log: `integration-95e6e173-retag-20261125T194907Z.log` and
`integration-95e6e173-descriptor-20261125T194916Z.log`.

## 1. Prior v3 candidate image (historical)

| Item | Value |
|---|---|
| Tag | `localhost/software-factory-environment-builder:cutover-3bac33f3` (prior candidate; superseded by §0) |
| Image ID | `sha256:5d48f8082ddfccf01718820b140b2165a8175b740f81800e1e63fa28b720d4c2` |
| Entrypoint | `["/usr/local/bin/factory-environment-builder"]` |
| User / workdir | `10001:10001` / `/cache` |
| Build | `podman build -f deploy/environment-builder/Containerfile -t <tag> .` (exit 0) |

The `rust-build` stage uses the nixpkgs-patched Rustup wrapper (the upstream
`rustup-init` binary cannot execute on NixOS because there is no FHS loader) and
installs Rust 1.90.0. The toolchain and Cargo tree are discarded from the final
stage.

Both images were built from the code tree at `4614bdc6`; the final candidate
`3bac33f3` differs only in documentation (`git diff --stat 4614bdc6..3bac33f3`
touches four docs files). The tags were therefore retagged factually to the
final candidate, and the image IDs are byte-identical:

```text
localhost/software-factory-environment-builder:cutover-4614bdc6 -> 5d48f808…
localhost/software-factory-environment-builder:cutover-3bac33f3 -> 5d48f808…
localhost/software-factory-core:cutover-4614bdc6              -> 4629d265…
localhost/software-factory-core:cutover-3bac33f3              -> 4629d265…
```

That was the product tag before the integration binding; §0 supersedes it.

The Core image was also built to prove the moved policy assets and the
pre-existing `deploy/evidence` embed still resolve:
`localhost/software-factory-core:cutover-3bac33f3`, ID
`sha256:4629d265d1947771f6512f21a463842f50689092f327e138e5249ee95ada6502`
(exit 0). This required copying
`deploy/evidence` in `deploy/Containerfile.core`; without it the base tree could
not build `factory-core` because `native/src/bin/core.rs` embeds
`deploy/evidence/ed-1.21.1-source-proof.json`.

`.containerignore` re-includes only `deploy/evidence/README.md` and
`deploy/evidence/ed-1.21.1-source-proof.json`; a context-only build proved that
temporary `deploy/evidence/.env`, `build.token` and `master.key` files did not
enter the context while those two files did.

## 2. Real descriptor/self-test parity

The Rust entrypoint and the former Python reference were run in the same image
with identical environment:

```text
FACTORY_ENVIRONMENT_BUILDER_IMAGE=localhost/software-factory-environment-builder:cutover-3bac33f3
FACTORY_ENVIRONMENT_BUILDER_DIGEST=sha256:5d48f8082ddfccf01718820b140b2165a8175b740f81800e1e63fa28b720d4c2
FACTORY_ENVIRONMENT_BUILDER_PLATFORM=x86_64-linux
FACTORY_ENVIRONMENT_BUILDER_POLICY_REVISION=nix-devenv-environment-v1
FACTORY_ENVIRONMENT_NIX_VERSION=2.28.3
FACTORY_ENVIRONMENT_DEVENV_VERSION=1.11.2
```

The Python reference was mounted read-only at `/ref` and invoked with
`--entrypoint python3 <image> /ref/entrypoint.py <command>`.

`descriptor` (both commands exited 0; byte-identical):

```json
{"digest": "sha256:5d48f8082ddfccf01718820b140b2165a8175b740f81800e1e63fa28b720d4c2", "image": "localhost/software-factory-environment-builder:cutover-3bac33f3", "platform": "x86_64-linux", "policyRevision": "nix-devenv-environment-v1", "status": "READY"}
```

`self-test` (both commands exited 0; byte-identical):

```json
{"builderPolicyRevision": "nix-devenv-environment-v1", "descriptor": {"digest": "sha256:5d48f8082ddfccf01718820b140b2165a8175b740f81800e1e63fa28b720d4c2", "image": "localhost/software-factory-environment-builder:cutover-3bac33f3", "platform": "x86_64-linux", "policyRevision": "nix-devenv-environment-v1", "status": "READY"}, "devenvVersion": "1.11.2", "nixVersion": "2.28.3", "schemaVersion": 1}
```

Normalized JSON diffs are empty (`0` bytes for both `descriptor.diff` and
`self-test.diff`). The host wrapper
`scripts/environment-builder.sh descriptor` also exited 0 with
`FACTORY_ENVIRONMENT_BUILDER_IMAGE` and `FACTORY_ENVIRONMENT_BUILDER_DIGEST`
set to the values above.

Raw outputs and diffs:
`/home/james/.local/share/software-factory/identity-facts-evidence-20261119/round-20261125-deepseek/builder-cutover-v3-final-parity-20261125T191914Z/`.

## 3. Deterministic checks

Run in the container-native dev image, isolated target `/target/cutover`, under
`flock /tmp/sf-cargo-window.lock`:

| Check | Result |
|---|---|
| `cargo fmt --all -- --check` | passed |
| `cargo test --locked -p factory-native --lib environment_builder::` | 78 passed |
| `cargo test --locked -p factory-native --lib planning::license_policy` | 11 passed |
| `cargo test --locked -p factory-native --lib planning::license_decision` | 21 passed |
| `cargo test --locked -p factory-native --lib planning::identity_facts` | 15 passed |
| `cargo test --locked -p factory-native --test environment_builder_parity` | 10 passed |
| `cargo check --locked -p factory-native --bin factory-runtime-broker` | passed |
| `cargo clippy --locked -p factory-native --lib --test environment_builder_parity -- -D warnings` | passed |
| `python3 -m unittest test_wrapper.py test_paths.py test_disk.py` | 11 passed |
| `scripts/environment-check-reproduce.sh` against the image | PASS (empty → 254; worktree/plain → 0), both fallback and `FACTORY_ENVIRONMENT_BUILDER_PYTHON_REF` legacy modes |

The new Rust check tests cover: non-zero exit and preserved stdout/stderr,
requested working directory, typed timeout, offline npm/network denial, and
candidate-workspace copy with `.git`/local-file exclusion and stale build-state
removal. The broker compile check covers the updated environment-builder
`podman import` entrypoint. No Compose stack, provider or paid inference was
used.

Logs (final candidate):
`builder-cutover-v3-final-fmt-20261125T191841Z.log`,
`builder-cutover-v3-final-clippy-20261125T191854Z.log`,
`builder-cutover-v3-final-host-tests-20261125T191905Z.log` and
`builder-cutover-v3-final-check-reproduce-20261125T191943Z.log` in
`/home/james/.local/share/software-factory/identity-facts-evidence-20261119/round-20261125-deepseek/`.

## 4. Negative retirement evidence

- `podman image inspect` reports
  `entrypoint=["/usr/local/bin/factory-environment-builder"]`.
- The image contains `/usr/local/bin/factory-environment-builder` and no
  `/opt/factory-environment-builder` directory.
- `python3 -c 'import environment_builder'` inside the image exits 1 with
  `ModuleNotFoundError`.
- `podman run <image> descriptor` exits 0 with the ready descriptor.
- Repository grep found no live reference to
  `deploy/environment-builder/environment_builder/` or
  `deploy/environment-builder/entrypoint.py`; historical evidence records and
  the retired generation notes are explicitly marked as provenance.
- glibc linkage: `readelf -l` reports
  `[Requesting program interpreter: /nix/store/i3ibgfskl99qd8rslafbpaa1dmxdzh1z-glibc-2.40-66/lib/ld-linux-x86-64.so.2]`;
  `readelf -d` reports `RUNPATH` to the image's glibc and gcc-lib store paths
  and `NEEDED` `libgcc_s.so.1`, `libc.so.6` and `ld-linux-x86-64.so.2`; the
  binary runs `--help` inside the image.
- `.containerignore` context test: temporary `deploy/evidence/.env`,
  `build.token` and `master.key` did not enter the context; only `README.md`
  and `ed-1.21.1-source-proof.json` did.

Logs:
`builder-cutover-v3-final-negative-20261125T191934Z/` (includes the glibc
`readelf` evidence and wrapper descriptor) and
`builder-cutover-v3-final-containerignore-20261125T191923Z.log`.

## 5. Limits

- Real Nix/devenv `resolve`, `build`, `fetch` and `check` in the new image were
  **NOT_TESTED**. The last real Nix build/check evidence used the Python
  entrypoint.
- Compose builder-bundle export, broker `podman import` and a full environment
  run were **NOT_TESTED**; the entrypoint change is compile-checked.
- The continuous in-process disk sampler from the Python builder is not ported.
  The Rust builder measures after each bounded command and at phase boundaries;
  a single long command can exceed the bound between samples. The wrapper's
  pre/post checks still fail the phase closed.
- The Python parity reference lived only in `/tmp/opencode` and is not tracked.
- Independent verification, Quality Gate, PR, merge and deployment remain
  separate and are not claimed.
