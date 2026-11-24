# `git_adapter_parity` integration target

**Status:** implementer self-test evidence; not independent verification or
acceptance.

## Candidate

| Field | Value |
|---|---|
| Code candidate | `4d74d2dc8462968641d5b6ce63b8374d163783ef` |
| Candidate tree | `f948f693f943a0e2492eb7a2a4d9393f831952a4` |
| Export | read-only `git archive 4d74d2dc…` (same export as `core-dedup/`) |
| Image ID / digest | `43cebaa1…` / `sha256:284c5815…` |
| Rust / Cargo | 1.90.0 / 1.90.0 |
| Command | `cargo test --locked -p factory-native --test git_adapter_parity` |
| Run | 2026-11-24T22:15:51Z–22:17:18Z |

No `git-adapter` feature is required at base `ac5a26a7`: `gix` is a normal
dependency there. The target was run from the exact read-only candidate export,
not from the workspace.

## Result

```
running 13 tests
...
test result: ok. 13 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
exit=0
```

Raw output: `git-adapter-parity.log`.

This closes the Review98 B1 gap: the earlier 1204-test `--lib` lane does not
execute the `tests/git_adapter_parity.rs` integration target. No external
"89 PASS" claim is used as evidence.

The independent reviewer must still review this candidate and evidence; no
PASS/ACCEPTED or merge authorization is claimed.
