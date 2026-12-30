#!/usr/bin/env bash
# Test the same Linux release file on minimal userlands without installing packages.
set -euo pipefail
exe=$(realpath "$1")
if readelf -l "$exe" | grep 'INTERP'; then
    echo "Expected a self-contained Linux executable" >&2
    exit 1
fi
images=(debian:stable-slim fedora:latest alpine:latest)
if [[ $(uname -m) == x86_64 ]]; then
    images+=(archlinux:base)
fi
for image in "${images[@]}"; do
    echo "Checking $image"
    run=(docker run --rm --network none --read-only --cap-drop ALL
         --security-opt no-new-privileges --user 65534:65534
         -v "$exe:/mendlan:ro" "$image" /mendlan)
    [[ "$("${run[@]}" info)" == "linux $(uname -m)" ]]
    "${run[@]}" diagnose --hours 1 | python3 -c '
import json, sys
report = json.load(sys.stdin)
system = report["system"]
assert system["os"] and system["build"] and system["memory_bytes"]
assert system["cpu"] and isinstance(report["issues"], list)
print(system["os"], report["issues"])
'
done
