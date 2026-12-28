#!/usr/bin/env bash

# Synopsis:
# Build the program in a folder once, so bin/run-program.sh can run it any number of times.

# Arguments:
# $1: path to the folder that holds the program, with main.rs as its entry file

# Output:
# The compiler's output, error output and exit code.
# The built program is left in the folder as `program`.
# If a traced copy of main.rs also compiles, that copy is the program, and it sends each line it runs.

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
    printf '@launched\ttests.results_per_test\tprograms.stdout\tprograms.executed_lines\n' > "${INTEROP_CALLS}"
fi

runner_dir=$(cd "$(dirname "$0")/.." && pwd)

cd "$1" || exit 1
rm -rf .worlds .worlds-traced

# The student's own code is compiled first, so its errors and warnings describe main.rs as they wrote it.
rustc --edition 2024 -C debuginfo=0 -o program main.rs || exit $?

# Builds a traced copy of main.rs in .worlds, beside links to the folder's other files, so `mod maze;` still finds maze.rs.
# The copy keeps every line where it was, so the compiler names the same lines.
# The remapped path makes the copy's debug info name main.rs in the program's folder, as the plain build's does.
# If the copy fails to compile, the lines that failed are built again without tracing, once.
trace() {
    mkdir .worlds || return 1
    for file in *; do
        case "${file}" in main.rs | program) ;; *) ln -s "../${file}" ".worlds/${file}" ;; esac
    done
    cp "${runner_dir}/line-trace/worlds_trace.rs" .worlds/ || return 1

    local skip="" attempt errors
    for attempt in 1 2; do
        "${runner_dir}/bin/worlds_lines" --skip-lines "${skip}" main.rs > .worlds/main.rs || return 1
        if errors=$(cd .worlds && rustc --edition 2024 -C debuginfo=0 --remap-path-prefix "${PWD}=${PWD%/.worlds}" --error-format=json -o program main.rs 2>&1 > /dev/null); then
            mv .worlds/program program
            return 0
        fi
        skip=$(jq -R -r 'fromjson? | select(.level == "error") | .spans[] | select(.is_primary) | recurse(.expansion.span // empty) | select(.file_name == "main.rs") | .line_start' <<< "${errors}" | sort -un | paste -sd, -)
        [ -n "${skip}" ] || return 1
    done
    return 1
}

# The run reads .worlds-traced to know whether the program sends its lines.
if trace; then
    touch .worlds-traced
fi
rm -rf .worlds
exit 0
