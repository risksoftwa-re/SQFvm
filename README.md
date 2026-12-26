# SQF-VM (RISK Software fork)

SQF-VM runs SQF, the scripting language of the Arma games, without the game. Use it to test scripts and
functions from the command line, in CI or inside another program.

This is a modified fork of [SQFvm/runtime](https://github.com/SQFvm/runtime) by the SQF-VM contributors,
under the same licence ([LGPL-3.0](LICENSE)). It adds the Arma 3 2.x language (HashMaps and HashMap
objects, `break` and `continue`, regular expressions, JSON and more), accepts almost every engine command, and
keeps a small world model so object scripts have something to talk to. [FORK.md](FORK.md) lists every
change.

- [Command reference](docs/COMMANDS.md): every command and whether SQF-VM runs or only simulates it
- [Differences from the engine](docs/DIFFERENCES.md): read this before trusting a result
- [Event handlers](docs/event-handlers.md)
- [Contributing, testing and releases](CONTRIBUTING.md)

## Get it

**Release archives.** [Releases](https://github.com/risksoftwa-re/SQFvm/releases) have Linux (GCC and
Clang) and Windows (x64 and Win32) builds. macOS is not supported.

**Container image.** Each release is also pushed to `ghcr.io/risksoftwa-re/sqfvm`, tagged with the
release tag and `latest`:

```sh
docker run --rm ghcr.io/risksoftwa-re/sqfvm --sqf 'diag_log (1 + 2)'
docker run --rm -v "$PWD:/work" -w /work ghcr.io/risksoftwa-re/sqfvm --input-sqf test.sqf
```

The image runs as `nobody` and already passes `--automated --suppress-welcome --no-execute-print`.

**Build it.** You need CMake, a C++17 compiler and git (Boost.Regex is fetched at configure time).

```sh
git clone https://github.com/risksoftwa-re/SQFvm.git
cd SQFvm
cmake -B build -DCMAKE_BUILD_TYPE=Release
cmake --build build --config Release --parallel
```

With GCC 13 or newer add `-DCMAKE_CXX_FLAGS=-Wno-changes-meaning`. On Windows the program is
`build\Release\sqfvm.exe`, elsewhere `build/sqfvm`. To build the image yourself:
`docker build -f docker/Dockerfile -t sqfvm .`

## Command line

```sh
sqfvm -a --suppress-welcome --input-sqf script.sqf      # run a file, scheduled
sqfvm -a --suppress-welcome --sqf 'diag_log (1 + 2)'    # run code
sqfvm -a --suppress-welcome -E script.sqf               # preprocess only
sqfvm -a --suppress-welcome --parse-only --input-sqf script.sqf
```

`-a` (`--automated`) stops SQF-VM from prompting for code. `sqfvm --help` lists every option. The ones
you will need most:

| Option | Meaning |
| --- | --- |
| `--input-config FILE` | Load a config (`config.cpp`, `description.ext` contents) before the scripts. |
| `-v "PHYSICAL\|VIRTUAL"` | Map a folder to a game path, for example `-v "addons\|\x\mod\addons"`. |
| `--use-cfg-functions` | Compile the functions declared in `CfgFunctions`. |
| `--check-classnames` | Fail on class names that are not in the loaded config. |
| `-D NAME=VALUE` | Preprocessor definition. |
| `-m MILLISECONDS` | Stop after this long. |
| `--cli-file FILE` | Read the arguments from a file, one per line, without a trailing newline. |

Output is the log: `diag_log` lines are tagged `[DIAG_LOG]`, errors `[ERR]` and `[FAT]`.

**Exit codes.** `0` when the run ends, also after a script error or a runtime limit; `255` when an input
file cannot be loaded or parsed. To fail a CI job, look for `[ERR]` or `[FAT]` in the output, or end the
script with the SQF-VM command `exitcode__`:

```sqf
private _result = [1, 2] call { params ["_a", "_b"]; _a + _b };
if (_result != 3) then { exitcode__ 1 };
```

**Testing a function library.** With this `config.cpp` next to a `functions` folder:

```cpp
class CfgFunctions { class TAG { class cat { class greet { file = "\my\mod\functions\fn_greet.sqf"; }; }; }; };
```

```sh
sqfvm -a --suppress-welcome -v '.|\my\mod' --input-config config.cpp --use-cfg-functions --sqf '[] call TAG_fnc_greet'
```

SQF-VM does not include the BI function library (`BIS_fnc_*`).

**What a command does here.** `help__ "name"` (lower case) prints the syntaxes; `cmds__` lists
everything.

## Interactive mode and debugging

`sqfvm --interactive` runs the VM in a second thread and takes commands on the console: `cmds` lists
them, `run` starts, `halt` stops, `cs` shows the call stack, `vars` the locals, `e EXPRESSION` evaluates
and `exit` quits.

There is **no language server (LSP) or debug adapter (DAP) in this repository.** Upstream added the
runtime hooks such tools need (preprocessor and include callbacks, path mapping, cooperative pause and
step control) for programs that embed the VM. The protocol notes under `docs/Debugger` are upstream's
and no command-line option serves them.

## Embedding

The build also produces the shared and static libraries (`libsqfvm`, `slibsqfvm`). The C interface is
declared in [src/export/sqfvm.h](src/export/sqfvm.h).

## Credits

SQF-VM is written by X39 and the SQF-VM contributors ([upstream](https://github.com/SQFvm/runtime),
[Discord](https://discord.gg/vpdwJtG)). This fork is maintained by RISK Software. Report problems with
the fork in [this repository](https://github.com/risksoftwa-re/SQFvm/issues), not upstream.

Regular expressions use [Boost.Regex](https://github.com/boostorg/regex) (Boost Software License).
Command names and argument types of the simulated commands come from
[acemod/arma3-wiki](https://github.com/acemod/arma3-wiki).
