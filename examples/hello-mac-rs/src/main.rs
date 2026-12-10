//! Tiny program for macbox's CargoMacos path.
//!
//! macbox cross-compiles it with `cargo build --target aarch64-apple-darwin` through osxcross,
//! wraps the binary into `hello-mac-rs.app`, and signs it with rcodesign. It has no
//! dependencies, so it links against libSystem only and needs no Apple frameworks.

use std::env;

/// The greeting printed by the program; split out so it can be unit tested on any host.
fn greeting(name: Option<&str>) -> String {
    format!("Hello from macbox, {}!", name.unwrap_or("world"))
}

fn main() {
    let name = env::args().nth(1);
    println!("{}", greeting(name.as_deref()));
    println!("target: {}-{}", env::consts::ARCH, env::consts::OS);
}

#[cfg(test)]
mod tests {
    use super::greeting;

    #[test]
    fn greets_world_by_default() {
        assert_eq!(greeting(None), "Hello from macbox, world!");
        assert_eq!(greeting(Some("agent")), "Hello from macbox, agent!");
    }
}
