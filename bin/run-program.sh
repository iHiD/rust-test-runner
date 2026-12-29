#!/usr/bin/env bash

# Synopsis:
# Run the program in a folder once, after bin/build-program.sh has built it.

# Arguments:
# $1: path to the folder that holds the program

# Environment:
# INTEROP_CALLS and INTEROP_REPLIES are the paths of two named pipes, set by the caller.
# The program inherits them, and its library uses them to talk to the caller.

# Output:
# The program's output, error output and exit code.
# If the program panics, the script also sends an error_raised event to the caller,
# then an error_frame_added event for each place in main.rs that was running.

# Example:
# INTEROP_CALLS=/tmp/calls INTEROP_REPLIES=/tmp/replies ./bin/run-program.sh path/to/program/folder/

if [ -z "$1" ]; then
    echo "usage: ./bin/run-program.sh path/to/program/folder/" >&2
    exit 1
fi

# The program inherits this open end of the calls pipe, so a caller that reads
# the pipe until it closes also reads the program's calls.
# A program built from a traced copy of main.rs sends each line it runs, and one built with line-aware prints sends each print.
if [ -n "${INTEROP_CALLS:-}" ]; then
    exec 9> "${INTEROP_CALLS}"
    features='tests.results_per_test\tprograms.stdout\tprograms.structured_errors'
    if [ -e "$1/.worlds-traced" ]; then features+='\tprograms.executed_lines'; fi
    if [ -e "$1/.worlds-stdout" ]; then features+='\tprograms.stdout_per_line'; fi
    printf "@launched\t${features}\n" >&9
fi

runner_dir=$(cd "$(dirname "$0")/.." && pwd)

cd "$1" || exit 1

if [ ! -x program ]; then
    echo "$1 has no built program. Run bin/build-program.sh first." >&2
    exit 1
fi

# The program's error output goes through a file, so a panic's backtrace can be read and left out of it.
# Only the end of a long error output is kept. When the caller stops the program with TERM,
# this script and the tail outlive it, so what the program wrote still reaches the error output.
error_output=$(mktemp)
trap true TERM
# The braces keep bash's own report of a program that a signal ended, such as "Aborted", out of the error output.
{ RUST_BACKTRACE=1 ./program 2> >(trap '' TERM; exec tail -c 1048576 > "${error_output}"); } 2> /dev/null
exit_code=$?
wait $!

if (( exit_code == 101 || exit_code == 134 )); then
    "${runner_dir}/bin/program_errors" panic "${error_output}"
else
    cat "${error_output}" >&2
fi
rm "${error_output}"
exit "${exit_code}"
