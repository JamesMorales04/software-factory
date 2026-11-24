# Vendored `faster-hex` patch

**Upstream:** `faster-hex` 0.10.1, crates.io source
`https://crates.io/api/v1/crates/faster-hex/0.10.1/download`
**Published crate SHA-256:** `04839bdf9d8c10f66806fad16b852fc72aab80873aebc3cb69d85b4fa41543ed`
**License:** MIT (`LICENSE` preserved from the published crate)
**Patch scope:** manifest/feature metadata only; alloc-path Rust behavior is unchanged.

## Why

`faster-hex` 0.10.1 declares `heapless` 0.8 for its no-alloc path. Cargo resolves
that target dependency even when the `std`/`alloc` path is selected, and
`heapless` 0.8.0 has RUSTSEC-2026-0574 through RUSTSEC-2026-0582. `faster-hex`
2.0.0 fixes this by making `heapless` 0.9.4 optional behind the `heapless-09`
feature, but 2.0.0 declares Rust 1.95 while this workspace is pinned to 1.90.0.

This vendor patch backports only that 2.0.0 feature split. The default
`std`/`alloc` build no longer compiles `heapless`; consumers that explicitly
need the no-alloc string helpers enable `heapless-09`.

## Exact changes

- `Cargo.toml` / `Cargo.toml.orig`: remove the unconditional
  `target.'cfg(not(feature = "alloc"))'.dependencies.heapless = "0.8"` entry
  and the target-specific `defmt-03 = ["dep:defmt", "heapless/defmt-03"]`
  entry; add optional `heapless = "0.9.4"` and
  `heapless-09 = ["dep:heapless"]`; forward `defmt` through
  `heapless?/defmt`. The handwritten `Cargo.toml.orig` is edited to match the
  generated manifest.
- `src/encode.rs`: gate the heapless import and no-alloc `hex_string` helpers on
  `all(not(feature = "alloc"), feature = "heapless-09")`. The alloc versions are
  unchanged.
- `src/lib.rs`: export `hex_string`/`hex_string_upper` only when `alloc` or
  `heapless-09` is enabled.

No encoding, decoding, SIMD, error or public alloc-path behavior is changed.

## Upstream diff

```diff
--- a/Cargo.toml
+++ b/Cargo.toml
@@
-defmt-03 = ["dep:defmt"]
+defmt-03 = [
+    "dep:defmt",
+    "heapless?/defmt",
+]
+heapless-09 = ["dep:heapless"]
@@
+[dependencies.heapless]
+version = "0.9.4"
+optional = true
+default-features = false
+
@@
-[target.'cfg(not(feature = "alloc"))'.dependencies.heapless]
-version = "0.8"
```

`Cargo.toml.orig` also removes:

```diff
-[target.'cfg(not(feature = "alloc"))'.features]
-defmt-03 = ["dep:defmt", "heapless/defmt-03"]
```

```diff
--- a/src/encode.rs
+++ b/src/encode.rs
@@
-#[cfg(not(feature = "alloc"))]
+#[cfg(all(not(feature = "alloc"), feature = "heapless-09"))]
 use heapless::{String, Vec};
@@
-#[cfg(not(feature = "alloc"))]
+#[cfg(all(not(feature = "alloc"), feature = "heapless-09"))]
 fn hex_string_custom_case<const N: usize>(src: &[u8], upper_case: bool) -> String<N> {
@@
-#[cfg(not(feature = "alloc"))]
+#[cfg(all(not(feature = "alloc"), feature = "heapless-09"))]
 pub fn hex_string<const N: usize>(src: &[u8]) -> String<N> {
@@
-#[cfg(not(feature = "alloc"))]
+#[cfg(all(not(feature = "alloc"), feature = "heapless-09"))]
 pub fn hex_string_upper<const N: usize>(src: &[u8]) -> String<N> {
```

```diff
--- a/src/lib.rs
+++ b/src/lib.rs
@@
 pub use crate::encode::{
-    hex_encode, hex_encode_fallback, hex_encode_upper, hex_encode_upper_fallback, hex_string,
-    hex_string_upper,
+    hex_encode, hex_encode_fallback, hex_encode_upper, hex_encode_upper_fallback,
 };
+#[cfg(any(feature = "alloc", feature = "heapless-09"))]
+pub use crate::encode::{hex_string, hex_string_upper};
```

## Verification

```sh
cargo test --locked --features git-adapter -p factory-native --test git_adapter_parity
cargo audit --file Cargo.lock
cargo deny --locked --features git-adapter check licenses bans sources
```

The focused Git/CIDR lane compiles `faster-hex` with `std`/`alloc`; it does not
compile the gated no-alloc path. Reviewer89 additionally compiled the vendor
tree with `--no-default-features`, `alloc` only, `heapless-09` only and
`alloc + heapless-09`; all succeeded. That matrix is reviewer evidence, not a
substitute for the focused Compose lane.

## Removal condition

Remove `vendor/faster-hex` and the `[patch.crates-io]` entry when a published
`faster-hex` release (0.10.x or later) has the optional `heapless-09` feature and
an MSRV at or below the workspace toolchain (currently 1.90.0). Re-run the
focused Git tests, `cargo audit`, `cargo deny` and the transitive MSRV check
before removing it.
