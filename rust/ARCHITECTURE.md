# Architecture

## Crates

```
sqf-preprocessor   #include, #define, #if, __EVAL            (no dependencies)
sqf-config         config parser and class tree              (no dependencies)
sqf-core           values, types, symbols, bytecode, formatting
sqf-syntax         lexer, parser, the table of command names
sqf-compiler       syntax tree to bytecode
sqf-vm             interpreter, scheduler, command registry
sqf-cmds-base      math, comparison, types, vectors
sqf-cmds-collections   arrays, HashMaps
sqf-cmds-string    strings, regular expressions, JSON
sqf-cmds-flow      control flow, scopes, namespaces, scripts
sqf-cmds-config    config access
sqf-cmds-host      files, logging, time, localization
sqf-runtime        assembles everything; the embedding API and the test suite
sqf-cli            the sqfvm-rs program
```

A command crate depends on `sqf-core` and `sqf-vm`, plus what its own commands need. No command
crate depends on another, so a change in one rebuilds only it, `sqf-runtime` and `sqf-cli`.
`sqf-vm` knows nothing about any command library.

## Pipeline

`text → preprocessor → parser → compiler → bytecode → VM`

The parser needs to know whether a name takes arguments on its left, right, both or neither. It
asks the registry, which starts with every command name of the C++ implementation
(`sqf-syntax/src/known.rs`). A script therefore parses the same way before a command is
implemented, and calling it fails with `command not implemented: name`.

## Speed

- **Values** are at most 24 bytes. Numbers and booleans are inline; strings, arrays, code and maps
  are reference counted, so copying a value never copies its content.
- **Variables** are interned, case-insensitive symbols. **Commands** are resolved to an index when
  the script is compiled. Running code does no name lookup by text.
- **Dispatch** picks an overload from the command's list by a type bitmask.
- **The interpreter is not recursive.** A command that runs a block returns it to the interpreter
  (`Flow::Call`) with an optional continuation that decides what happens when it ends. Loops,
  `apply`, `switch` and `waitUntil` are continuations. Deep script recursion cannot overflow the
  native stack, and a script can be suspended at any point for `sleep`.

## Adding a command

In the crate for its area, write a function and register it:

```rust
pub fn register(r: &mut Registry) {
    r.unary("reverse", TypeMask::STRING, |_, v| {
        Ok(string(&v)?.chars().rev().collect::<String>().into())
    });
}
```

- `nular`, `unary` and `binary` cover plain commands. Overloads are tried in the order added.
- `unary_flow`, `binary_flow` and `nular_flow` are for commands that run code, leave scopes or
  sleep. Implement `Continuation` for anything that runs a block more than once.
- A new name (not in `known.rs`) needs nothing else.
- State that belongs to one library lives in `vm.state::<T>()`.
- A new kind of value (like `text` or `side`) implements `Extension` in the command crate. The core
  does not change unless the type needs a new name in `Type`.

Commands that wait for a whole new area (the simulated world) belong in a new crate, registered in
`sqf-runtime::registry()`.

## Limits

Hostile input should give an error, not a crash or a hang:

| Limit | Value |
| --- | --- |
| Parser nesting | 250 |
| Operators in one binary chain | 1000 |
| Script call depth | 10,000 |
| Config class nesting | 128 |
| Include depth | 64 |
| Preprocessed output | 64 MiB |
| String built by a script | 16 MiB |
| Text produced by `str` | about 16 MiB, then cut |
| Unscheduled `while` | 10,000 iterations |

Scripts can only read files under the directory of the input files and the directories mapped
with `-v`. A symbolic link inside such a directory is followed.

## Tests

Each crate tests itself. `sqf-runtime/tests/suite.rs` runs the repository's `tests/` directory,
which the C++ build also runs, and fails when the number of passing assertions changes in either
direction. Raise `PASSING` in the same commit that earns it.
