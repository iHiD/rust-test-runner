#!/usr/bin/env bash

# Synopsis:
# Build the program in a folder once, so bin/run-program.sh can run it any number of times.

# Arguments:
# $1: path to the folder that holds the program, with main.rs as its entry file

# Output:
# The compiler's output, error output and exit code.
# The built program is left in the folder as `program`.
# If a copy of main.rs with line-aware prints also compiles, that copy is the program, and it sends each print with its line.

# Example:
# ./bin/build-program.sh path/to/program/folder/

export RUSTUP_HOME=/usr/local/rustup
export CARGO_HOME=/usr/local/cargo
export PATH=/usr/local/cargo/bin:$PATH

if [ -z "$1" ]; then
    echo "usage: ./bin/build-program.sh path/to/program/folder/" >&2
    exit 1
fi

if [ -n "${INTEROP_CALLS:-}" ]; then
    printf '@launched\ttests.results_per_test\tprograms.stdout\tprograms.stdout_per_line\n' > "${INTEROP_CALLS}"
fi

runner_dir=$(cd "$(dirname "$0")/.." && pwd)

cd "$1" || exit 1
rm -rf .worlds .worlds-stdout

# The student's own code is compiled first, so its errors and warnings describe main.rs as they wrote it.
rustc --edition 2024 -C debuginfo=0 -o program main.rs || exit $?

# Builds a copy of main.rs in .worlds, beside links to the folder's other files, so `mod maze;` still finds maze.rs.
# One line added at the end replaces println! and print! with macros that send each print's line.
hook_prints() {
    mkdir .worlds || return 1
    for file in *; do
        case "${file}" in main.rs | program) ;; *) ln -s "../${file}" ".worlds/${file}" ;; esac
    done
    cp "${runner_dir}/stdout-per-line/worlds_stdout.rs" .worlds/ || return 1
    { cat main.rs && printf '\n#[path = "worlds_stdout.rs"] mod __worlds_stdout; use __worlds_stdout::{print, println};\n'; } > .worlds/main.rs
    # The remapped path makes the copy's debug info name main.rs in the program's folder, as the plain build's does.
    (cd .worlds && rustc --edition 2024 -C debuginfo=0 --remap-path-prefix "${PWD}=${PWD%/.worlds}" -o program main.rs > /dev/null 2>&1) || return 1
    mv .worlds/program program
}

# The run reads .worlds-stdout to know whether the program sends its prints.
if hook_prints; then
    touch .worlds-stdout
fi
rm -rf .worlds
exit 0
