//! proto APP.bin        -> fingerprints after each call, then speed
use proto::work::{Bench, NAMES};
use std::time::Instant;

fn main() {
    let image = std::fs::read(std::env::args().nth(1).expect("APP.bin")).unwrap();
    let mut b = Bench::new(&image);
    for round in 0..3 {
        for (k, name) in NAMES.iter().enumerate() {
            let before = (b.cpu.count, b.cpu.io.writes);
            if !b.one(k) {
                println!("{name}: STOPPED {:x?} at pc {:08x}", b.cpu.bad, b.cpu.r[15]);
                std::process::exit(1);
            }
            let (r0, ram, io) = b.fingerprint();
            println!("check {round} {k} r0={r0:08x} ram={ram:016x} io={io:016x}");
            eprintln!("  {name}: {} instructions, {} peripheral writes", b.cpu.count - before.0, b.cpu.io.writes - before.1);
        }
    }
    for (k, name) in NAMES.iter().enumerate() {
        let (start, t) = (b.cpu.count, Instant::now());
        while t.elapsed().as_secs_f64() < 1.0 {
            for _ in 0..50 {
                assert!(b.one(k));
            }
        }
        println!("speed {name}: {:.0} M instructions/s", (b.cpu.count - start) as f64 / t.elapsed().as_secs_f64() / 1e6);
    }
}
