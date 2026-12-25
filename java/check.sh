#!/bin/sh
set -eu
if [ $# -ne 3 ]; then
    echo "usage: $0 <client.jar> <lwjgl.jar> <lwjgl-sdl.jar>" >&2
    exit 2
fi

client=$(realpath "$1")
lwjgl=$(realpath "$2")
sdl=$(realpath "$3")
cd "$(dirname "$0")"
classes=$(mktemp -d)
trap 'rm -r "$classes"' EXIT
find src test -name '*.java' -exec javac --release 25 -Xlint:all -Werror -d "$classes" {} +
java -cp "$classes" kiri.headless.PatchCheck "$client" "$lwjgl" "$sdl"
