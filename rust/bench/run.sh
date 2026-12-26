#!/bin/sh
# Times each benchmark script with one or more interpreters (best of 5 runs).
# Usage: run.sh <label>=<path-to-sqfvm> [...]
cd "$(dirname "$0")" || exit 1
for script in startup.sqf loop.sqf calls.sqf arrays.sqf strings.sqf; do
    for entry in "$@"; do
        label=${entry%%=*}
        exe=${entry#*=}
        best=
        i=0
        while [ $i -lt 5 ]; do
            start=$(date +%s%N)
            out=$("$exe" -a --no-execute-print --input-sqf "$script" 2>&1)
            end=$(date +%s%N)
            ms=$(( (end - start) / 1000000 ))
            if [ -z "$best" ] || [ $ms -lt "$best" ]; then best=$ms; fi
            i=$((i + 1))
        done
        last=$(printf '%s' "$out" | tail -n 1 | sed 's/.*\t//')
        printf '%-12s %-6s %7s ms   %s\n' "$script" "$label" "$best" "$last"
    done
done
