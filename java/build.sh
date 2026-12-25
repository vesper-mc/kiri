#!/bin/sh
set -eu
cd "$(dirname "$0")"
classes=$(mktemp -d)
trap 'rm -r "$classes"' EXIT
javac --release 25 -Xlint:all -Werror -g:none -d "$classes" src/kiri/headless/*.java src/kiri/headless/console/*.java
printf 'Created-By: kiri\nPremain-Class: kiri.headless.Agent\n' > "$classes/manifest"
jar --create --file "${1:-headless.jar}" --manifest "$classes/manifest" --date 2026-01-01T00:00:00Z -C "$classes" kiri
