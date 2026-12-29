mod maze;
use maze::*;

fn main() {
    println!("one");
    let x = 5;
    print!("x={}\t", x);
    move_();
    println!(
        "{x:>3} {}",
        "two"
    );
    println!();
    inner::go();
}

mod inner {
    pub fn go() {
        println!("from a module");
    }
}
