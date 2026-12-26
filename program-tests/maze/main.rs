mod maze;
use maze::*;

fn main() {
    move_();
    turn_left();
    if can_move() {
        move_();
    }
    println!("Finished");
}
