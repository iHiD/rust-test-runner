#!/usr/bin/env bash

# Synopsis:
# Build and run the program in a folder once.

# Arguments:
# $1: path to the folder that holds the program, with main.rs as its entry file

# Environment:
# INTEROP_CALLS and INTEROP_REPLIES are the paths of two named pipes, set by the caller.
# The program inherits them, and its library uses them to talk to the caller.

# Output:
# The program's output, error output and exit code.
# If the program doesn't compile, the error output and exit code are the compiler's.

# Example:
# INTEROP_CALLS=/tmp/calls INTEROP_REPLIES=/tmp/replies ./bin/run-program.sh path/to/program/folder/

export RUSTUP_HOME=/usr/local/rustup
export CARGO_HOME=/usr/local/cargo
export PATH=/usr/local/cargo/bin:$PATH

if [ -z "$1" ]; then
    echo "usage: ./bin/run-program.sh path/to/program/folder/" >&2
    exit 1
fi

cd "$1" || exit 1

# Build in a folder of our own, so nothing is written to the program's folder.
build_dir=$(mktemp -d) || exit 1

rustc --edition 2024 -C debuginfo=0 -o "${build_dir}/program" main.rs
exit_code=$?

if [ ${exit_code} -eq 0 ]; then
    "${build_dir}/program"
    exit_code=$?
fi

rm -r "${build_dir}"
exit ${exit_code}
