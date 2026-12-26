# Contributing

Open pull requests against `master` of [risksoftwa-re/SQFvm](https://github.com/risksoftwa-re/SQFvm).

## Rules

- Copy the engine's behaviour. Cite the Bohemia Community Wiki page or a test in the game. When the wiki
  is unclear, leave the command simulated and list it in [docs/DIFFERENCES.md](docs/DIFFERENCES.md)
  rather than guessing.
- Every change gets a test.
- No fuzz, soak or stress tests.
- The licence is LGPL-3.0. Keep existing copyright and attribution.

## Adding a command

1. Implement it in the matching `src/operators/ops_*.cpp` and register it there.
2. Register each syntax once: the VM asserts on a duplicate. The generated simulated handlers in
   `ops_simulated.cpp` load last and step aside by themselves.
3. Add a test in `tests/sqf/` (a new file needs `cmake -B build` again).
4. Regenerate the command reference and commit it, or CI fails:

   ```sh
   sh tools/generate_command_reference.sh build/sqfvm
   ```

`tools/generate_simulated_ops.py` rebuilds `ops_simulated.cpp` from the `dist` branch of
[acemod/arma3-wiki](https://github.com/acemod/arma3-wiki); its header says how.

After changing a `parser.y` grammar, regenerate the parsers with the pinned Bison container
(`tools/regenerate-parsers.ps1`, or the two `docker` commands of the `parser-regeneration` job in
`.github/workflows/ci.yml`). Do not edit generated files by hand.

## Testing

```sh
cmake -B build
cmake --build build --parallel
(cd build && ctest --output-on-failure)        # add -C Release with Visual Studio
PATH="$PWD/build:$PATH" python3 tests/cba/cba_a3.py
```

The second run clones [CBA_A3](https://github.com/CBATeam/CBA_A3) into `tests/cba/cba_a3` and runs its
tests. A few fail because they need game features (349 pass, 6 fail at the time of writing); the script
fails only when no test ran, so compare the numbers when you change the preprocessor or core commands.

Tests in `tests/sqf/` use `tests/framework.sqf`; see [tests/ReadMe.md](tests/ReadMe.md).

## Releases

Every push to `master` is a release, so **merging a pull request publishes one**. The `CI` workflow:

1. checks the generated parsers and builds and tests Linux (GCC and Clang), macOS and Windows (x64 and
   Win32);
2. creates the GitHub release `v<date>-<short commit>` with one zip per build;
3. builds `docker/Dockerfile` and pushes `ghcr.io/risksoftwa-re/sqfvm` with that tag and `latest`.

`Container image` can also be run by hand from the Actions tab; it pushes only `latest`. A new package
on GitHub starts private: make it public once in the package settings.

The repository allows only GitHub-owned and verified actions, pinned to a full commit. Anything else
makes the whole workflow fail at startup.
