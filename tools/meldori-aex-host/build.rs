// Erzeugt einen Vorrat an Platzhalter-Funktionen: jede meldet ihren Aufruf (für unbekannte Host-Funktionen).
use std::fmt::Write;
fn main() {
    const N: usize = 2048;
    let mut s = format!("pub const N: usize = {N};\n");
    for i in 0..N {
        writeln!(s, "extern \"C\" fn s{i}(a: usize, b: usize, c: usize, d: usize, e: usize, f: usize) -> i32 {{ crate::host::stub_hit({i}, [a, b, c, d, e, f]) }}").unwrap();
    }
    s += "pub static STUBS: [extern \"C\" fn(usize, usize, usize, usize, usize, usize) -> i32; N] = [";
    for i in 0..N {
        write!(s, "s{i},").unwrap();
    }
    s += "];\n";
    std::fs::write(std::path::Path::new(&std::env::var("OUT_DIR").unwrap()).join("stubs.rs"), s).unwrap();
}
