#!/usr/bin/env bash

# Synopsis:
# Build the program in a folder once, so bin/run-program.sh can run it any number of times.

# Arguments:
# $1: path to the folder that holds the program, with main.rs as its entry file

# Output:
# The compiler's output, error output and exit code.
# The built program is left in the folder as `program`.
# If the program doesn't compile, the script also sends an error_raised event to the caller for each error.
# If a traced copy of main.rs with line-aware prints also compiles, that copy is the program,
# and it sends each line it runs and each print with its line.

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
    printf '@launched\ttests.results_per_test\tprograms.stdout\tprograms.structured_errors\tprograms.executed_lines\tprograms.stdout_per_line\n' > "${INTEROP_CALLS}"
fi

runner_dir=$(cd "$(dirname "$0")/.." && pwd)

cd "$1" || exit 1
rm -rf .worlds .worlds-traced .worlds-stdout

# The line tables let a panic's backtrace name the lines of main.rs.
rustc_flags=(--edition 2024 -C debuginfo=line-tables-only)

# The student's own code is compiled first, so its errors and warnings describe main.rs as they wrote it.
# rustc writes its errors as JSON, which program_errors turns back into rustc's usual text and into events.
{
    rustc "${rustc_flags[@]}" --error-format=json -o program main.rs 2>&1 1>&3 3>&- |
        "${runner_dir}/bin/program_errors" compile
} 3>&1
status=${PIPESTATUS[0]}
if (( status != 0 )); then
    exit "${status}"
fi

# Builds a copy of main.rs in .worlds, beside links to the folder's other files, so `mod maze;` still finds maze.rs.
# With `trace`, the copy has calls to the tracer inside existing lines, so the compiler names the same lines.
# The remapped path makes the copy's debug info name main.rs in the program's folder, so a panic's frames name main.rs.
# Either way, one line added at the end replaces println! and print! with macros that send each print's line.
# If the traced copy fails to compile, the lines that failed are built again without tracing, once.
# $1: trace or plain
build_copy() {
    rm -rf .worlds
    mkdir .worlds || return 1
    for file in *; do
        case "${file}" in main.rs | program) ;; *) ln -s "../${file}" ".worlds/${file}" ;; esac
    done
    cp "${runner_dir}/line-trace/worlds_trace.rs" "${runner_dir}/stdout-per-line/worlds_stdout.rs" .worlds/ || return 1

    local skip="" attempt errors
    for attempt in 1 2; do
        if [ "$1" = trace ]; then
            "${runner_dir}/bin/worlds_lines" --skip-lines "${skip}" main.rs > .worlds/main.rs || return 1
        else
            cp main.rs .worlds/main.rs
        fi
        printf '\n#[path = "worlds_stdout.rs"] mod __worlds_stdout; use __worlds_stdout::{print, println};\n' >> .worlds/main.rs
        if errors=$(cd .worlds && rustc "${rustc_flags[@]}" --remap-path-prefix "${PWD}=${PWD%/.worlds}" --error-format=json -o program main.rs 2>&1 > /dev/null); then
            mv .worlds/program program
            return 0
        fi
        [ "$1" = trace ] || return 1
        skip=$(jq -R -r 'fromjson? | select(.level == "error") | .spans[] | select(.is_primary) | recurse(.expansion.span // empty) | select(.file_name == "main.rs") | .line_start' <<< "${errors}" | sort -un | paste -sd, -)
        [ -n "${skip}" ] || return 1
    done
    return 1
}

# The run reads .worlds-traced and .worlds-stdout to know whether the program sends its lines and its prints.
if build_copy trace; then
    touch .worlds-traced .worlds-stdout
elif build_copy plain; then
    touch .worlds-stdout
fi
rm -rf .worlds
exit 0
