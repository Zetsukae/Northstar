//! `victory.exe` is linked with high-entropy address randomisation off
//! (`/HIGHENTROPYVA:NO`). With it on, the driver maps the card's memory for
//! the CPU (GPU upload heaps, `victory_gpu`'s card pools) above 2^40, outside
//! the title's address window; with it off, low. The SandBar fork found the
//! same (`notes/Rewrite.md`, route 2).

fn main() {
    let target = std::env::var("TARGET").unwrap_or_default();
    if target.contains("windows-msvc") {
        println!("cargo:rustc-link-arg-bins=/HIGHENTROPYVA:NO");
    }
    println!("cargo:rerun-if-changed=build.rs");
}
