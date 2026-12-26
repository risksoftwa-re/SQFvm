# SQF-VM in Rust

A rewrite of SQF-VM in Rust, in progress. **It does not replace the C++ implementation yet.** It is
a derivative of [SQF-VM](https://github.com/SQFvm/runtime) under the same licence, the GNU Lesser
General Public License v3 (see [`../LICENSE`](../LICENSE)).

Windows and Linux are supported. How it is built up: [ARCHITECTURE.md](ARCHITECTURE.md).

## Use

```sh
cd rust
cargo build --release
./target/release/sqfvm-rs --sqf '[1, 2, 3] apply { _x * 2 }'
./target/release/sqfvm-rs --input-config ../tests/config.cpp -i ../tests/runTests.sqf
cargo test --workspace
```

`sqfvm-rs --help` lists the options. As in the C++ program, a script error is logged and the exit
code stays 0; a file that cannot be loaded, preprocessed or parsed exits with 1.

## State

Measured on 26 December 2026 against the C++ release `v2026.12.26-931cdea` on Windows.

| | |
| --- | --- |
| Assertions in `tests/` | **862 of 1015** (C++: 1011 of 1015) |
| Command names with an implementation | 251 of 2785 |
| Preprocessor tests | fails the same 4 files as the C++ build |
| CBA_A3 tests (`tests/cba`) | not run |

A command with an implementation does not necessarily have all of its syntaxes.

The 10 assertions of `events.sqf` count as failed: the file stops at the first missing command.
Almost everything else that fails needs the simulated world.

**Works:** the preprocessor, config files and config access, the control structures, scopes and
namespaces, scheduled scripts (`spawn`, `sleep`, `waitUntil`, `terminate`), arrays, HashMaps and
HashMap objects, strings, regular expressions, JSON, math and vectors, localization and file
loading.

**Missing:**

- The simulated world: objects, groups, units, markers, positions on objects, inventory, event
  handlers. `objNull`, `player`, `createVehicle` and their relatives are not implemented.
- Simulated UI, sound and other engine commands.
- SQC, the language server, the debugger, the coverage tools and `--interactive`.
- PBO access and the C API for embedding.

**Differs from the C++ implementation:**

- String lengths and positions count characters; the C++ implementation counts bytes.
- Regular expressions use the Rust `regex` crate: no backreferences or lookaround.
- `systemTime` is UTC.
- An array cannot be added to itself, but an indirect cycle (`a` holds `b`, `b` holds `a`) is
  possible and is never freed.
- Copying, comparing or hashing arrays that share the same sub-arrays many levels deep can take
  very long, and `-m` does not interrupt a single command.
- The limits listed in [ARCHITECTURE.md](ARCHITECTURE.md#limits).

## Benchmarks

Best of 5 runs on one Windows 11 machine, both release builds, same output from both. Times include
program start. These are five small scripts, not a general claim.

| Script | C++ | Rust |
| --- | --- | --- |
| start and print | 58 ms | 48 ms |
| 1,000,000 loop iterations | 1167 ms | 165 ms |
| 200,000 function calls | 730 ms | 174 ms |
| array building and searching | 1978 ms | 99 ms |
| string building | 362 ms | 123 ms |

To repeat: `bench/run.sh cpp=<path to sqfvm> rust=<path to sqfvm-rs>`.

On the same machine a clean debug build takes about 6 seconds, and rebuilding after touching one
command crate about 2.

## Plan

1. **World** (`sqf-cmds-world`): object, group, side and marker values; positions; crews; event
   handlers; `isNull` and friends. This covers most of the failing assertions.
2. **Inventory and the rest of the suite**, then CBA_A3.
3. **Simulated commands:** generate them from the same data as `tools/generate_simulated_ops.py`.
4. **Tooling:** coverage, interactive mode, language server and debugger hooks, C API, PBO.
5. **Replace:** release the Rust binary next to the C++ one, then retire C++ when both suites pass.
