//! How mutated corpus models fare in the vetting:
//! `cargo run --release --example prune_stats -- [seeds]` – clean, pruned
//! (damage outside the shape removed) or left out.
use tr_3d::fuzz::{corpus, mutate, Rng, ALL};
use tr_3d::{p21, vet};

fn main() {
    let seeds: u64 = std::env::args()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(20);
    let (mut clean, mut pruned, mut out, mut unparsable) = (0, 0, 0, 0);
    for (name, text) in corpus() {
        for (k, mk) in ALL.iter().enumerate() {
            for s in 0..seeds {
                let t = mutate(
                    &text,
                    *mk,
                    &mut Rng::new(s * 1000 + k as u64 * 31 + name.len() as u64),
                );
                let Ok(f) = p21::parse(&t) else {
                    unparsable += 1;
                    continue;
                };
                match vet::prune(&f) {
                    Ok(None) => clean += 1,
                    Ok(Some(_)) => pruned += 1,
                    Err(_) => out += 1,
                }
            }
        }
    }
    println!("clean {clean}, pruned {pruned}, left out {out}, unparsable {unparsable}");
}
