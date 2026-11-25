# Environment builder parity fixtures

These JSON files were generated from the former authoritative Python builder
before the 2026-11-25 Rust entrypoint cutover. They are now **frozen golden
files**: the generator (`generate.py`) and the Python `environment_builder`
package it imported were removed with the legacy implementation, so these files
must not be regenerated from a live builder.

They still let the Rust implementation compare exact wire shapes against the
retired reference. The `*.spaced.json` and `*.pretty.json` files are exact
output bytes, not just parsed values. They catch struct field order drifting
from Python's `sort_keys=True` output. `canonical.sample.*` covers nested
canonical JSON and its SHA-256.

`native/tests/environment_builder_parity.rs` compares the Rust helpers against
these fixtures. Those tests are development evidence; independent review,
Compose execution and a real Nix build remain separate gates.

To compare against the retired implementation again, use an external read-only
copy of the former Python package (for example the parity reference retained
under `/tmp/opencode` during the cutover); never add it back to the tracked
tree or the image.
