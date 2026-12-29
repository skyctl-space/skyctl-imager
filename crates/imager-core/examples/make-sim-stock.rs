//! Writes a synthetic "stock CM4" disk file for dry runs with `--sim-disks`: the 8 MiB stock-shaped
//! disk (see `synth::stock_cm4`) followed by zeros up to the size asked for, as a sparse file.
//! Nothing real is read or written; the file is made from nothing.
//!
//!   cargo run --release -p skyctl-imager-core --example make-sim-stock -- OUT.img [SIZE_GIB]
use std::io::Write;

fn main() {
    let mut a = std::env::args().skip(1);
    let out = a.next().expect("usage: make-sim-stock OUT.img [SIZE_GIB]");
    let gib: u64 = a.next().map(|s| s.parse().expect("SIZE_GIB")).unwrap_or(8);
    let stock = skyctl_imager_core::synth::stock_cm4(&Default::default());
    let mut f = std::fs::File::create(&out).expect("create");
    f.write_all(&stock).expect("write");
    f.set_len(gib << 30).expect("set_len");
}
