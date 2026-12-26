# Differences from the Arma 3 engine

A script that passes in SQF-VM can still behave differently in the game. These are the known reasons.

## Simulated commands

Commands that need the game (rendering, UI, sound, AI, physics, network, editor) are **simulated**: they
check the argument types and return a default value of the documented type. The first call logs
`[SIMULATED]`. A test that depends on such a result proves nothing. [COMMANDS.md](COMMANDS.md) says which
syntaxes are simulated.

## World

- One machine, which is server and client. `publicVariable` and friends do nothing.
- The world is flat at height 0, without terrain objects, water or physics.
- Weapons do no damage, AI does not move, containers have no load capacity.
- Classes, weapons and items come from the config you load. There is no game config.
- Objects and groups keep the state that scripts set; see [FORK.md](../FORK.md).
- `typeOf` and `configOf` know a class only when it is in the loaded config.

## Scripting

- Scheduling is not the engine's: there is no 3 ms frame budget, and frame numbers and rates are nominal
  (60 per second). Do not rely on the order in which scheduled scripts interleave.
- A script error is logged and ends that script; the process still exits with code 0.
- Event handlers: the engine raises many events that SQF-VM never does. See
  [event-handlers.md](event-handlers.md).
- `#delete` and `#str` of HashMap objects are not run.
- HashMap iteration order differs.
- Seeded `random` and `hashValue` are deterministic but their values differ from the game's.
- String commands work on bytes, not Unicode characters. `toLowerANSI` and `toUpperANSI` treat bytes as
  ISO-8859-1, so they damage non-ASCII UTF-8 text.
- `__has_include` with a missing file also logs a file lookup error.
- `__GAME_VER__` and `productVersion` report SQF-VM's version, not a game version.
- `compileScript` does not read `.sqfc` bytecode files.

## Not implemented

These are language or scripting features that are still simulated or missing. Most were left because the
game's behaviour is not documented well enough to copy, or depends on multiplayer or the engine:

| Feature | Why |
| --- | --- |
| `remoteExec`, `remoteExecCall`, `isRemoteExecuted`, `remoteExecutedOwner` | Targets, ownership, JIP and `CfgRemoteExec` depend on multiplayer. |
| `addPlayerScores`, player IDs and UIDs, `getUserInfo`, `owner`, `clientOwner` | Multiplayer. |
| `setAccTime`, `accTime`, `skipTime`, `setTimeMultiplier`, `serverTime`, `dayTime` | No mission clock. |
| `loadConfig`, `configSourceAddonList`, `diag_mergeConfigFile`, `diag_exportConfig` | No addon or PBO config model. |
| `supportInfo`, `diag_scope` | Output format depends on engine internals. |
| `getGraphValues` | Interpolation details are not documented. |
| `exec`, `execFSM`, `goto`, `exit`, `completedFSM`, `getFSMVariable`, `setFSMVariable` | SQS and FSM runtimes are not implemented. |
| `callExtension` family, `allExtensions`, `freeExtension`, `webRequest` | No extensions or network access, on purpose. |
| `pylonAction` (2.22), `ctrlSetProperty` (2.24) | Not registered: newer than the command data the handlers were generated from, and they need vehicles and UI. Regenerating today would also lose some return types, so check the diff. |
