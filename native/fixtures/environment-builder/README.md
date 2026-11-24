# Environment builder parity fixtures

These JSON files are generated from the authoritative Python builder, not from
the Rust implementation. They let the Rust port compare exact wire shapes while
the Python entrypoint remains the container runtime.

Regenerate from the repository root:

```bash
python3 native/fixtures/environment-builder/generate.py
```

The generator imports `deploy/environment-builder/environment_builder` and
patches only the non-deterministic receipt id and timestamp. It does not run
Nix, Podman or a container, and it is not acceptance evidence.

`native/tests/environment_builder_parity.rs` compares the Rust helpers against
these fixtures. Those tests are development evidence; independent review,
Compose execution and a real Nix build remain separate gates.
