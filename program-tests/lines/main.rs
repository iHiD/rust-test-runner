mod maze;
use maze::*;

fn walk(steps: i32) -> i32 {
    let mut done = 0;
    for _ in 0..steps {
        move_();
        done += 1;
    }
    done
}

fn main() {
    let walked = walk(2);
    turn_left(); turn_left();
    let mut path = vec![walked];
    path.push(3);
    let text = String::from("a\tb");
    text.into_bytes();
    if can_move() { move_(); }
}
