// The build adds this file to a copy of main.rs, with this line at the end:
//
//     #[path = "worlds_stdout.rs"] mod __worlds_stdout; use __worlds_stdout::{print, println};
//
// The `use` replaces the standard println! and print! in main.rs with the macros below,
// which pass the line of each print. Items in Rust can come in any order, so the added
// line moves no line of the student's code.
//
// Each print is sent as `@stdout_written<TAB>line<TAB>text`, with one unbuffered write,
// on the pipe that carries the program's calls, so it arrives in order with the calls.
#![allow(dead_code)]

use std::fmt::Arguments;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::sync::OnceLock;

static PIPE: OnceLock<Option<File>> = OnceLock::new();

fn pipe() -> Option<&'static File> {
    PIPE.get_or_init(|| {
        let path = std::env::var_os("INTEROP_CALLS")?;
        OpenOptions::new().write(true).open(path).ok()
    })
    .as_ref()
}

fn escape(text: &str) -> String {
    text.replace('\\', "\\\\").replace('\t', "\\t").replace('\n', "\\n").replace('\r', "\\r")
}

pub fn write(line: u32, args: Arguments) {
    let text = std::fmt::format(args);
    match pipe() {
        Some(mut pipe) => {
            let _ = pipe.write_all(format!("@stdout_written\t{line}\t{}\n", escape(&text)).as_bytes());
        }
        // With nobody listening, the text goes to stdout as usual.
        None => {
            let _ = std::io::stdout().write_all(text.as_bytes());
        }
    }
}

macro_rules! __worlds_println {
    () => {
        $crate::__worlds_stdout::write(line!(), format_args!("\n"))
    };
    ($($arg:tt)*) => {
        $crate::__worlds_stdout::write(line!(), format_args!("{}\n", format_args!($($arg)*)))
    };
}

macro_rules! __worlds_print {
    ($($arg:tt)*) => {
        $crate::__worlds_stdout::write(line!(), format_args!($($arg)*))
    };
}

pub(crate) use __worlds_print as print;
pub(crate) use __worlds_println as println;
