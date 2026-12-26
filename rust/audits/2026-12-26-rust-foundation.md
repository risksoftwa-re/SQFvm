# Audit: foundation of the Rust rewrite

Date: 2026-12-26 · Commit: `355dca2` · Scope: `rust/`, `.github/workflows/rust.yml`

| Area | Verdict | Evidence |
| --- | --- | --- |
| Feature | PASS | The foundation asked for is there; parity with C++ is partial (862 of 1015), see below |
| Functionality | PASS | CI run 52021115882 green on ubuntu-latest and windows-latest (format, clippy, 33 tests) |
| Performance | PASS | Five benchmarks against the C++ release, Rust faster on each |
| Security | PASS | No critical or high finding; OSV reports nothing for the 8 dependencies; secretlint clean |
| Scalability | PASS | Debug build from clean 6 s, one command crate rebuilt in 1.5 s; limits on script input |

## Requirements

| Requirement | State | Where |
| --- | --- | --- |
| New branch, pushed to `origin` only, no PR | done | `rewrite/rust` |
| Modular workspace, cheap new commands | done | `ARCHITECTURE.md`, `crates/` |
| Speed by design, measured against C++ | done | `README.md#benchmarks` |
| Tests per crate | partial | Command crates have no tests of their own; `tests/` and `sqf-runtime/tests/` cover them |
| CI for Rust, fast incremental builds | done | `.github/workflows/rust.yml` |
| Run SQF from the CLI | done | `crates/sqf-cli` |
| Run the existing suite, parity as a number | done | `crates/sqf-runtime/tests/suite.rs` |
| CBA_A3 suite | missing | not run |
| Licence, no wiki text, no AI credits, no macOS | done | `Cargo.toml`, search of `rust/` |

## Findings

- **Medium, `tests/`:** 153 of 1015 assertions do not pass. Most need the simulated world, which is
  not written. The C++ build stays the one to use.
- **Low, `crates/sqf-cmds-collections/src/array.rs` (`check_cycle`):** an indirect cycle
  (`a` holds `b`, `b` holds `a`) is accepted and never freed. Documented.
- **Low, value comparison, copy and hashing:** arrays sharing sub-arrays many levels deep can take
  exponential time inside one command, which `-m` cannot interrupt. Documented.
- **Low, `crates/sqf-cmds-host/src/files.rs`:** a symbolic link inside a readable directory is
  followed. Documented.
- **Fixed during the audit, `crates/sqf-core/src/format.rs`:** `str` of such a shared array had no
  size limit; it now stops at about 16 MiB (`shared_arrays_cannot_print_without_end`).

## Not checked

- CBA_A3 tests.
- Speed on Linux; memory use of either implementation.
- Long-running behaviour: no fuzz, soak or stress runs, on purpose.
- A dedicated security scan (`claude-security`). Semgrep and Gitleaks run only on pull requests
  and weekly on the default branch, so they have not seen this branch.
- Binary size, and behaviour against the game itself.

## Commands run

| Command | Result |
| --- | --- |
| `cargo fmt --all --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings` | exit 0 |
| `cargo test --workspace --locked` | 33 passed, 0 failed |
| GitHub Actions `Rust`, run 52021115882 | success on both systems |
| `sqfvm -a --input-config config.cpp -i runTests.sqf` (C++ release) | 1011 of 1015 |
| `bench/run.sh cpp=... rust=...` | see `README.md` |
| OSV `querybatch` for the dependencies in `Cargo.lock` | no advisories |
| `secretlint` over the new files | exit 0 |
| Adversarial scripts: deep nesting, cycles, oversized values, reads outside the roots | errors, no crash |
