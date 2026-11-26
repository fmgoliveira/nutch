//! Settings app. The UI arrives in a later task.

fn main() {
    if std::env::args().skip(1).any(|a| a == "--version") {
        println!("nutch-settings {}", env!("CARGO_PKG_VERSION"));
    }
}
