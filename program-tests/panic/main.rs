mod maze;
use maze::*;

fn first(steps: &[i32]) -> i32 {
    steps[3]
}

fn count(steps: &[i32]) -> i32 {
    first(steps) + 1
}

fn main() {
    move_();
    println!("{}", count(&[1, 2]));
}
