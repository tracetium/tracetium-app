//! Robustness of the model's own text readers: the assembly file, the harness library and harness files, JSON with limits,
//! our IDs, query expressions, rule records and scopes never panic on truncated or random input.

use tr_model::assembly::Assembly;
use tr_model::harness::Harness;
use tr_model::harness_lib::HarnessLibrary;
use tr_model::rule_record::{extras_of, kind_of, parse_length, parse_scope, view};
use tr_model::{mm, our_id, our_json, query, Stackup};

struct Rng(u32);

impl Rng {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0
    }
    fn bytes(&mut self, len: usize) -> Vec<u8> {
        (0..len).map(|_| self.next().to_le_bytes()[0]).collect()
    }
}

const ASSEMBLY: &str = include_str!("../data/assembly_v1.TrMbd");
const HARNESS: &str = include_str!("../data/harness_lib_v1.TrHlib");
const CABLE: &str = include_str!("../data/harness_v1.TrHar");
const RULE: &str = "RULEKIND=Clearance|NETSCOPE=DifferentNets|LAYERKIND=SameLayer|SCOPE1EXPRESSION=InNet('GND')|SCOPE2EXPRESSION=All|NAME=C|ENABLED=TRUE|PRIORITY=1|GAP=10mil|GENERICCLEARANCE=10mil";
const QUERIES: [&str; 3] = [
    "InNet('GND') and (IsPad or OnLayer('Top Layer')) and not InComponent('U1')",
    "(IsTrack = True Or IsThruPin) And Not IsPad",
    "InNetClass('Power') OR InDifferentialPairClass('x')",
];

fn records(text: &str) -> Vec<(String, String)> {
    text.split('|')
        .map(|kv| match kv.split_once('=') {
            Some((k, v)) => (k.to_string(), v.to_string()),
            None => (kv.to_string(), String::new()),
        })
        .collect()
}

fn check(bytes: &[u8]) {
    let _ = Assembly::from_bytes(bytes);
    let _ = HarnessLibrary::from_bytes(bytes);
    let _ = Harness::from_bytes(bytes);
    let text = String::from_utf8_lossy(bytes);
    let _ = our_json::parse(&text, our_json::Limits::default());
    let _ = our_id::parse(&text);
    let _ = query::parse(&text);
    let _ = parse_length(&text);
    let stack = Stackup::simple(4, mm(1.6));
    let _ = parse_scope(&text, &stack);
    let raw = records(&text);
    let layer_keys = [("TOPLAYER".to_string(), 0u8)];
    let _ = kind_of(&raw, &layer_keys);
    let _ = extras_of(&raw);
    let _ = view(&raw, &stack, &layer_keys);
}

#[test]
fn complete_inputs_are_read() {
    assert!(Assembly::from_text(ASSEMBLY).is_ok());
    assert!(HarnessLibrary::from_text(HARNESS).is_ok());
    assert!(Harness::from_text(CABLE).is_ok());
    for q in QUERIES {
        assert!(query::parse(q).is_ok(), "{q}");
    }
}

#[test]
fn text_readers_handle_truncated_input() {
    for text in [ASSEMBLY, HARNESS, CABLE, RULE].into_iter().chain(QUERIES) {
        for n in 0..text.len() {
            if let Err(panic) = std::panic::catch_unwind(|| check(&text.as_bytes()[..n])) {
                eprintln!(
                    "truncated at {n}: {:?}",
                    String::from_utf8_lossy(&text.as_bytes()[..n])
                );
                std::panic::resume_unwind(panic);
            }
        }
    }
}

#[test]
fn assembly_reader_handles_random_mutations() {
    let mut rng = Rng(0x7a55_e3b1);
    let tokens: [&[u8]; 10] = [
        b"\"", b",", b"{", b"}", b"[", b"]", b"null", b"-1", b"1e999", b"\"asm_",
    ];
    for round in 0..5_000 {
        let mut m = ASSEMBLY.as_bytes().to_vec();
        for _ in 0..1 + rng.next() % 3 {
            let at = rng.next() as usize % m.len().max(1);
            match rng.next() % 4 {
                0 if at < m.len() => m[at] = rng.next().to_le_bytes()[0],
                1 => {
                    let end = (at + 1 + rng.next() as usize % 16).min(m.len());
                    m.drain(at.min(end)..end);
                }
                2 => {
                    let t = tokens[rng.next() as usize % tokens.len()];
                    let at = at.min(m.len());
                    m.splice(at..at, t.iter().copied());
                }
                _ => {
                    let end = (at + 1 + rng.next() as usize % 64).min(m.len());
                    let chunk = m[at.min(end)..end].to_vec();
                    m.splice(at.min(end)..at.min(end), chunk);
                }
            }
        }
        if let Err(panic) = std::panic::catch_unwind(|| Assembly::from_bytes(&m)) {
            eprintln!(
                "assembly mutation round {round}: {:?}",
                String::from_utf8_lossy(&m)
            );
            std::panic::resume_unwind(panic);
        }
    }
}

#[test]
fn text_readers_handle_seeded_random_input() {
    let mut rng = Rng(0x13c0_ffee);
    for len in (0..=256).chain([1024, 4096]) {
        let bytes = rng.bytes(len);
        check(&bytes);
        let alphabet = b"{}[]\":,0123456789.-e truefalsnul|=()'AndOrNotInNetIsPadmil_";
        let text: Vec<u8> = bytes
            .iter()
            .map(|b| alphabet[*b as usize % alphabet.len()])
            .collect();
        check(&text);
    }
}
