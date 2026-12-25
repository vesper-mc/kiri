#!/bin/sh
set -eu
cd "$(dirname "$0")"
classes=$(mktemp -d)
trap 'rm -r "$classes"' EXIT
find src test -name '*.java' -exec javac --release 25 -Xlint:all -Werror -d "$classes" {} +
java -cp "$classes" kiri.headless.console.ConsoleTest
