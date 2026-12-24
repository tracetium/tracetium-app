//! `cargo run --release --example fuzz_dump -- <model> <Mutation> <seed> <stack> <out>`: write one mutated corpus file
//! (same seed formula as fuzz_run).
use tr_3d::fuzz::{corpus, mutate, Rng, ALL};
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let (name, mk, s, stack) = (
        &a[1],
        &a[2],
        a[3].parse::<u64>().unwrap(),
        a[4].parse::<usize>().unwrap(),
    );
    let (_, text) = corpus().into_iter().find(|(n, _)| n == name).unwrap();
    let k = ALL.iter().position(|m| format!("{m:?}") == *mk).unwrap();
    let mut rng = Rng::new(s * 1000 + k as u64 * 7 + name.len() as u64);
    let mut t = mutate(&text, ALL[k], &mut rng);
    for _ in 0..stack {
        let extra = ALL[rng.below(ALL.len())];
        if extra != tr_3d::fuzz::Mutation::Truncate {
            t = mutate(&t, extra, &mut rng);
        }
    }
    std::fs::write(&a[5], t).unwrap();
}
