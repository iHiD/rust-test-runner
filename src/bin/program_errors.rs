//! Sends a program's errors to the caller as `error_raised` and `error_frame_added` events,
//! on the pipe named by `INTEROP_CALLS`.
//!
//! `program_errors compile` reads rustc's JSON diagnostics on its input, writes the text of each
//! one to its error output as rustc would, and sends one event for each error.
//!
//! `program_errors panic <error-output-file>` writes the program's error output on without the
//! backtrace, and sends the panic, then the places in main.rs that were running.

use std::env;
use std::fs::{self, OpenOptions};
use std::io::{self, BufRead, Write};

use regex::Regex;
use serde::Deserialize;

const ENTRY_FILE: &str = "main.rs";

#[derive(Deserialize)]
struct Diagnostic {
    message: String,
    code: Option<Code>,
    level: String,
    spans: Vec<Span>,
    rendered: Option<String>,
}

#[derive(Deserialize)]
struct Code {
    code: String,
}

#[derive(Deserialize)]
struct Span {
    file_name: String,
    line_start: usize,
    line_end: usize,
    column_start: usize,
    column_end: usize,
    is_primary: bool,
}

fn escape(field: &str) -> String {
    field
        .replace('\\', "\\\\")
        .replace('\t', "\\t")
        .replace('\n', "\\n")
        .replace('\r', "\\r")
}

fn send(events: &[Vec<String>]) {
    let Ok(calls) = env::var("INTEROP_CALLS") else {
        return;
    };
    if events.is_empty() {
        return;
    }
    let Ok(mut pipe) = OpenOptions::new().write(true).open(calls) else {
        return;
    };
    let lines: String = events
        .iter()
        .map(|event| event.iter().map(|field| escape(field)).collect::<Vec<_>>().join("\t") + "\n")
        .collect();
    let _ = pipe.write_all(lines.as_bytes());
}

fn error_raised(kind: &str, line: Option<usize>, error_type: &str, message: &str, pairs: &[(&str, String)]) -> Vec<String> {
    let mut event = vec![
        "@error_raised".to_string(),
        kind.to_string(),
        line.map(|line| line.to_string()).unwrap_or_default(),
        error_type.to_string(),
        message.to_string(),
    ];
    for (name, value) in pairs {
        if !value.is_empty() {
            event.push(name.to_string());
            event.push(value.clone());
        }
    }
    event
}

fn compile() {
    let mut errors = vec![];
    let mut unplaced = vec![];
    let mut output = io::stderr().lock();
    for line in io::stdin().lock().lines().map_while(Result::ok) {
        let Ok(diagnostic) = serde_json::from_str::<Diagnostic>(&line) else {
            let _ = writeln!(output, "{line}");
            continue;
        };
        let rendered = diagnostic.rendered.unwrap_or_default();
        let _ = write!(output, "{rendered}");
        if diagnostic.level != "error" {
            continue;
        }

        let error_type = diagnostic.code.map(|code| code.code).unwrap_or_default();
        let raw = rendered.trim_end().to_string();
        match diagnostic.spans.iter().find(|span| span.is_primary) {
            Some(span) => errors.push(error_raised(
                "compile",
                Some(span.line_start),
                &error_type,
                &diagnostic.message,
                &[
                    ("file", span.file_name.clone()),
                    ("start_column", span.column_start.to_string()),
                    ("end_line", span.line_end.to_string()),
                    // rustc's end column is the one after the span.
                    ("end_column", span.column_end.saturating_sub(1).max(1).to_string()),
                    ("raw", raw),
                ],
            )),
            None => unplaced.push(error_raised("compile", None, &error_type, &diagnostic.message, &[("raw", raw)])),
        }
    }
    // rustc ends with a summary such as "aborting due to 2 previous errors", which has no place in the code.
    // That is only the error when there is no other.
    send(if errors.is_empty() { &unplaced } else { &errors });
}

fn panic(path: &str) {
    let output = fs::read_to_string(path).unwrap_or_default();
    let panicked = Regex::new(r"(?m)^thread '[^']*'(?: \(\d+\))? panicked at ([^:\n]+):(\d+):\d+:\n").unwrap();
    let overflowed = Regex::new(r"(?m)^thread '[^']*'(?: \(\d+\))? has overflowed its stack$").unwrap();
    let frame = Regex::new(r"^\s+\d+: (.+)\n\s+at (.+):(\d+):\d+$").unwrap();

    let (kept, backtrace) = match output.find("stack backtrace:\n") {
        Some(start) => {
            let rest = &output[start..];
            let end = rest
                .find("note: Some details are omitted")
                .map(|note| note + rest[note..].find('\n').map_or(rest.len() - note, |end| end + 1))
                .unwrap_or(rest.len());
            (format!("{}{}", &output[..start], &rest[end..]), &rest[..end])
        }
        None => (output.clone(), ""),
    };
    let _ = io::stderr().write_all(kept.as_bytes());

    let mut frames = vec![];
    let lines: Vec<&str> = backtrace.lines().collect();
    for pair in lines.windows(2) {
        let text = format!("{}\n{}", pair[0], pair[1]);
        if let Some(found) = frame.captures(&text) {
            let file = found[2].trim_start_matches("./");
            if file == ENTRY_FILE {
                let function = found[1].trim_start_matches("main::").to_string();
                frames.push((found[3].parse::<usize>().unwrap_or(0), function));
            }
        }
    }

    let mut events = vec![];
    if let Some(found) = panicked.captures(&output) {
        let start = found.get(0).unwrap().end();
        let message_end = ["\nstack backtrace:", "\nnote: run with `RUST_BACKTRACE"]
            .iter()
            .filter_map(|marker| output[start..].find(marker))
            .min()
            .unwrap_or(output.len() - start);
        let message = output[start..start + message_end].trim_end();
        let file = found[1].trim_start_matches("./");
        let line = if file == ENTRY_FILE { found[2].parse().ok() } else { frames.first().map(|(line, _)| *line) };
        let raw = format!("{}{}", found.get(0).unwrap().as_str(), message);
        events.push(error_raised("runtime", line, "panic", message, &[
            ("file", if line.is_some() { ENTRY_FILE.to_string() } else { String::new() }),
            ("raw", raw),
        ]));
    } else if let Some(found) = overflowed.captures(&output) {
        events.push(error_raised("runtime", None, "stack overflow", found.get(0).unwrap().as_str(), &[]));
        frames.clear();
    } else {
        return;
    }
    for (line, function) in frames {
        events.push(vec!["@error_frame_added".to_string(), line.to_string(), ENTRY_FILE.to_string(), function]);
    }
    send(&events);
}

fn main() {
    let args: Vec<String> = env::args().collect();
    match args.get(1).map(String::as_str) {
        Some("compile") => compile(),
        Some("panic") if args.len() > 2 => panic(&args[2]),
        _ => {
            eprintln!("usage: program_errors compile | program_errors panic <error-output-file>");
            std::process::exit(1);
        }
    }
}
