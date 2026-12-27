use std::env;
use std::fmt::Display;
use std::fs::{File, OpenOptions};
use std::io::{self, BufRead, BufReader, Write};
use std::panic::Location;
use std::process;
use std::sync::Mutex;

struct Pipes {
    calls: File,
    replies: BufReader<File>,
}

static PIPES: Mutex<Option<Pipes>> = Mutex::new(None);

/// Sends a call with the line of the student's code that made it, and returns the reply's value.
#[track_caller]
pub fn exec(name: &str, args: &[&dyn Display]) -> String {
    send(name, Location::caller().line(), args)
}

fn send(name: &str, line: u32, args: &[&dyn Display]) -> String {
    let mut pipes = PIPES.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let pipes = pipes.get_or_insert_with(open);

    let mut call = format!("{name}\t{line}");
    for arg in args {
        call.push_str(&format!("\t{arg}"));
    }
    call.push('\n');

    let mut reply = String::new();
    if pipes.calls.write_all(call.as_bytes()).is_err() || pipes.replies.read_line(&mut reply).is_err() {
        stop(1);
    }

    let reply = reply.trim_end_matches('\n');
    let (status, value) = reply.split_once('\t').unwrap_or((reply, ""));
    match status {
        "ok" => value.to_string(),
        "done" => stop(0),
        _ => stop(1),
    }
}

fn open() -> Pipes {
    let pipes = env::var("INTEROP_CALLS")
        .and_then(|calls| Ok((calls, env::var("INTEROP_REPLIES")?)))
        .ok()
        .and_then(|(calls, replies)| {
            Some(Pipes {
                calls: OpenOptions::new().write(true).open(calls).ok()?,
                replies: BufReader::new(File::open(replies).ok()?),
            })
        });
    let Some(mut pipes) = pipes else {
        eprintln!("INTEROP_CALLS and INTEROP_REPLIES must name the two pipes.");
        process::exit(1);
    };

    let mut reply = String::new();
    if pipes.calls.write_all(b"program_started\t0\n").is_err() || pipes.replies.read_line(&mut reply).is_err() {
        stop(1);
    }
    pipes
}

// process::exit doesn't unwind, so the student's code can't catch it.
fn stop(code: i32) -> ! {
    let _ = io::stdout().flush();
    process::exit(code)
}
