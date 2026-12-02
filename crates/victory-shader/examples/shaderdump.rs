//! Translates shader containers and writes what came of each, to study a
//! translation's cost: `<out>/<name>.dxil` (the host program, for
//! `dxc -dumpbin`), `<out>/<name>.sp3` (the console program as SP3 text) and
//! one line per container on stdout: the console program's instructions by
//! kind against the host program's size.
//!
//! `cargo run -p victory-shader --release --example shaderdump -- <out dir>
//! <container>...`. Set `VICTORY_HOST_WAVE`, `VICTORY_HOST_RDNA=1` on an AMD
//! card (and the other switches a run's
//! log names) as the run had them: translations differ with them.

use std::collections::BTreeMap;
use std::path::Path;

fn main() {
    let mut args = std::env::args().skip(1);
    let out = args.next().expect("usage: shaderdump <out dir> <container>...");
    std::fs::create_dir_all(&out).expect("no out dir");
    // As a run on an AMD card has it (`VICTORY_HOST_RDNA=1`).
    victory_shader::emit::set_host_rdna(std::env::var_os("VICTORY_HOST_RDNA").is_some_and(|v| v == "1"));
    for path in args {
        let bytes = std::fs::read(&path).expect("unreadable container");
        let name = Path::new(&path).file_stem().unwrap().to_string_lossy().into_owned();
        // The console program.
        let native = victory_shader::Container::parse(&bytes)
            .ok()
            .and_then(|c| c.part(victory_shader::FourCC::DXIL).or(c.part(victory_shader::FourCC::ACCC)).map(|p| p.data.to_vec()))
            .and_then(|d| victory_shader::native_programs(&d).ok())
            .and_then(|v| v.into_iter().next());
        let mut kinds: BTreeMap<&'static str, usize> = BTreeMap::new();
        let mut total = 0;
        if let Some(p) = &native
            && let Ok(code) = victory_shader::gfx10::decode(&p.code)
        {
            let mut text = String::new();
            for i in &code {
                let n = i.name().unwrap_or("?");
                let kind = match n.split('_').next().unwrap_or("") {
                    "s" => "scalar",
                    "v" if n.contains("interp") => "interp",
                    "v" => "vector",
                    "image" => "image",
                    "buffer" | "tbuffer" => "buffer",
                    "global" | "flat" | "scratch" => "global",
                    "ds" => "lds",
                    "exp" => "export",
                    _ => "other",
                };
                *kinds.entry(kind).or_default() += 1;
                total += 1;
                text.push_str(&format!("{:6x}  {}\n", i.offset, i.text(p.wave64)));
            }
            std::fs::write(format!("{out}/{name}.sp3"), text).expect("no sp3 written");
        }
        match victory_shader::emit::translate(&bytes) {
            Ok(host) => {
                std::fs::write(format!("{out}/{name}.dxil"), &host.dxil).expect("no dxil written");
                println!(
                    "{name}: console {total} instructions {kinds:?} code {} bytes (the key of VICTORY_KEEP_AT and VICTORY_PASS_AT) vgprs {} wave64 {}; host {} bytes",
                    native.as_ref().map_or(0, |p| p.code.len()),
                    native.as_ref().map_or(0, |p| p.vgprs),
                    native.as_ref().is_some_and(|p| p.wave64),
                    host.dxil.len()
                );
            }
            Err(e) => println!("{name}: console {total} instructions; not translated: {e}"),
        }
    }
}
