#![allow(dead_code)]

#[path = "interop.rs"]
mod interop;

/// Moves the character one cell forward.
#[track_caller]
pub fn move_() {
    interop::exec("move", &[]);
}

/// Turns the character 90 degrees to its left.
#[track_caller]
pub fn turn_left() {
    interop::exec("turn_left", &[]);
}

/// Turns the character 90 degrees to its right.
#[track_caller]
pub fn turn_right() {
    interop::exec("turn_right", &[]);
}

/// Says whether the cell ahead of the character is free.
#[track_caller]
pub fn can_move() -> bool {
    interop::exec("can_move", &[]) == "true"
}

/// Says whether the cell to the character's left is free.
#[track_caller]
pub fn can_turn_left() -> bool {
    interop::exec("can_turn_left", &[]) == "true"
}

/// Says whether the cell to the character's right is free.
#[track_caller]
pub fn can_turn_right() -> bool {
    interop::exec("can_turn_right", &[]) == "true"
}
