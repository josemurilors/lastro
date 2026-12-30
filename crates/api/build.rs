// `migrate!` não percebe arquivo novo sozinho.
fn main() {
    println!("cargo:rerun-if-changed=../../migrations");
}
