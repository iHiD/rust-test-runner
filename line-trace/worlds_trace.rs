// The tracer, which worlds_lines adds to the end of a traced copy of main.rs as `mod __worlds_trace`.
//
// It sends each line as it starts, and each change to a variable, on the pipe that carries
// the program's calls. It writes each event with one unbuffered write, so the caller reads
// lines, changes and calls in the order they happened, and nothing is lost if the program
// panics or the library ends it with process::exit.
#![allow(dead_code)]

use std::cell::{Cell, RefCell};
use std::fmt::Debug;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

const LINE_LIMIT: usize = 10_000;
const VALUE_LIMIT: usize = 100;

static PIPE: OnceLock<Option<File>> = OnceLock::new();
static LINES: AtomicUsize = AtomicUsize::new(0);
static STOPPED: AtomicBool = AtomicBool::new(false);

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
    // Set while a value is being formatted. Its Debug may be the student's traced code,
    // which must not send lines of its own in the middle of another event.
    static FORMATTING: Cell<bool> = const { Cell::new(false) };
}

#[derive(Default)]
struct State {
    frames: Vec<Frame>,
    next_frame: u64,
    // The frame and the line of the last event, when that event started a line.
    last_line: Option<(u64, u32)>,
}

// One call of one of the student's functions or closures.
struct Frame {
    id: u64,
    // The text last sent for each variable.
    values: Vec<(&'static str, String)>,
}

impl State {
    fn frame_id(&self) -> u64 {
        self.frames.last().map_or(0, |frame| frame.id)
    }
}

fn pipe() -> Option<&'static File> {
    PIPE.get_or_init(|| {
        let path = std::env::var_os("INTEROP_CALLS")?;
        OpenOptions::new().write(true).open(path).ok()
    })
    .as_ref()
}

fn send(event: String) {
    if let Some(mut pipe) = pipe() {
        let _ = pipe.write_all(event.as_bytes());
    }
}

fn escape(text: &str) -> String {
    text.replace('\\', "\\\\").replace('\t', "\\t").replace('\n', "\\n").replace('\r', "\\r")
}

fn quiet() -> bool {
    STOPPED.load(Ordering::Relaxed) || FORMATTING.with(Cell::get)
}

// Returned by enter() at the start of each function, and dropped when the function returns or unwinds.
pub struct FrameGuard(());

pub fn enter() -> FrameGuard {
    STATE.with(|state| {
        if let Ok(mut state) = state.try_borrow_mut() {
            state.next_frame += 1;
            let id = state.next_frame;
            state.frames.push(Frame { id, values: vec![] });
        }
    });
    FrameGuard(())
}

impl Drop for FrameGuard {
    fn drop(&mut self) {
        STATE.with(|state| {
            if let Ok(mut state) = state.try_borrow_mut() {
                state.frames.pop();
            }
        });
    }
}

// A statement on this line is about to run.
pub fn line(line: u32) {
    start(line, false);
}

// A loop is going round, or checking its condition, on this line. The first time round,
// the loop's own statement has only just sent the line, so it isn't sent again.
pub fn again(line: u32) {
    start(line, true);
}

fn start(line: u32, again: bool) {
    if quiet() {
        return;
    }
    STATE.with(|state| {
        let Ok(mut state) = state.try_borrow_mut() else { return };
        let here = (state.frame_id(), line);
        if again && state.last_line == Some(here) {
            return;
        }
        if LINES.fetch_add(1, Ordering::Relaxed) >= LINE_LIMIT {
            if !STOPPED.swap(true, Ordering::Relaxed) {
                send(format!("@lines_stopped\t{line}\n"));
            }
            return;
        }
        state.last_line = Some(here);
        send(format!("@line_started\t{line}\n"));
    });
}

// The line set the variable. When `always` is false, an unchanged value isn't sent.
pub fn changed(line: u32, name: &'static str, always: bool, format: &dyn Fn() -> String) {
    if quiet() {
        return;
    }
    FORMATTING.with(|formatting| formatting.set(true));
    let mut text = format();
    FORMATTING.with(|formatting| formatting.set(false));
    if let Some((cut, _)) = text.char_indices().nth(VALUE_LIMIT) {
        text.truncate(cut);
        text.push_str("...");
    }

    STATE.with(|state| {
        let Ok(mut state) = state.try_borrow_mut() else { return };
        state.last_line = None;
        if let Some(frame) = state.frames.last_mut() {
            match frame.values.iter_mut().find(|(seen, _)| *seen == name) {
                Some((_, old)) if *old == text && !always => return,
                Some((_, old)) => *old = text.clone(),
                None => frame.values.push((name, text.clone())),
            }
        }
        send(format!("@variable_changed\t{line}\t{name}\t{}\n", escape(&text)));
    });
}

// Picks Debug when the variable's type has it, and a placeholder when it doesn't. The
// choice is made at compile time, so the rewriter needs no types.
// Read https://github.com/dtolnay/case-studies/blob/master/autoref-specialization/README.md for how.
pub struct Value<'a, T: ?Sized>(pub &'a T);

pub trait ViaDebug {
    fn worlds_text(&self) -> String;
}

impl<T: Debug + ?Sized> ViaDebug for Value<'_, T> {
    fn worlds_text(&self) -> String {
        format!("{:?}", self.0)
    }
}

pub trait ViaNothing {
    fn worlds_text(&self) -> String;
}

impl<T: ?Sized> ViaNothing for &Value<'_, T> {
    fn worlds_text(&self) -> String {
        "<value>".to_string()
    }
}

// set!(line, "name", name) sends the variable's value. update! sends it only if it has changed.
macro_rules! __worlds_set {
    ($line:expr, $name:expr, $var:ident) => {
        crate::__worlds_trace::changed($line, $name, true, &|| {
            #[allow(unused_imports)]
            use crate::__worlds_trace::{ViaDebug as _, ViaNothing as _};
            (&crate::__worlds_trace::Value(&$var)).worlds_text()
        })
    };
}

macro_rules! __worlds_update {
    ($line:expr, $name:expr, $var:ident) => {
        crate::__worlds_trace::changed($line, $name, false, &|| {
            #[allow(unused_imports)]
            use crate::__worlds_trace::{ViaDebug as _, ViaNothing as _};
            (&crate::__worlds_trace::Value(&$var)).worlds_text()
        })
    };
}

pub(crate) use __worlds_set as set;
pub(crate) use __worlds_update as update;
