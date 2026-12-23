//! Robustness of the reader helpers that `generated_io.rs` does not reach: project parameters and variants,
//! additional sheet records, embedded images, output job records and rule scopes never panic on truncated or
//! random input (errors and empty results are valid outcomes).

use tr_io_refeda::{blank, outjob, pcbdoc, project, schdoc, storage};
use tr_model::{mm, Stackup};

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

/// Synthetic project text: the section and key names the project reader looks for, made-up values.
const PROJECT: &str = "[Design]\nName=generated\n[Document1]\nDocumentPath=a.SchDoc\n\
[Parameter1]\nName=Revision\nValue=1.5\n[Parameter2]\nName=PartNo\nValue=0042\n\
[ProjectVariant1]\nDescription=Lite\nAllowFabrication=0\nVariationCount=1\nVariation1=Designator=R2|UniqueId=\\ABCD|Kind=1|AlternatePart=\n\
ParamVariationCount=1\nParamVariation1=ParameterName=Value|VariantValue=10k\nParamDesignator1=R1\n";

const SCOPES: [&str; 6] = [
    "All",
    "InNet('GND') and OnLayer('Top Layer')",
    "(InNetClass('Power') or IsPad) and not InComponent('U1')",
    "HasFootprint('0603') AND InDifferentialPairClass('All Differential Pairs')",
    "InPolygon and WithinRoom('R1') or InNamedPolygon('Pour 1')",
    "IsVia and HoleSize > 0.3mm and (ObjectKind = 'Track'",
];

fn stack() -> Stackup {
    Stackup::simple(2, mm(1.6))
}

fn check_text(text: &str) {
    let _ = project::parse_prjpcb("robust", text);
    let _ = project::parse_parameters(text);
    let _ = project::parse_variants(text);
    let _ = outjob::parse_record(text);
    let _ = pcbdoc::parse_scope(text, &stack());
}

fn check_bytes(bytes: &[u8]) {
    let _ = schdoc::parse_additional(bytes);
    let _ = storage::read_images(bytes);
    check_text(&String::from_utf8_lossy(bytes));
}

#[test]
fn complete_inputs_are_read() {
    assert_eq!(project::parse_parameters(PROJECT).len(), 2);
    assert_eq!(project::parse_variants(PROJECT).len(), 1);
    assert!(!outjob::parse_record("Name=a|Value=b").is_empty());
}

#[test]
fn text_helpers_handle_truncated_input() {
    for text in std::iter::once(PROJECT).chain(SCOPES) {
        for n in 0..=text.len() {
            if text.is_char_boundary(n) {
                check_text(&text[..n]);
            }
        }
    }
}

#[test]
fn byte_helpers_handle_truncated_compound_files() {
    for bytes in [
        blank::blank_schdoc_bytes().unwrap(),
        blank::blank_pcbdoc_bytes().unwrap(),
    ] {
        let _ = storage::read_images(&bytes);
        for n in (0..bytes.len()).step_by(61).chain([bytes.len() - 1]) {
            check_bytes(&bytes[..n]);
        }
    }
}

#[test]
fn helpers_handle_seeded_random_input() {
    let mut rng = Rng(0x2f6e_3a91);
    for len in (0..=256).chain([511, 512, 513, 1024, 4096]) {
        let bytes = rng.bytes(len);
        check_bytes(&bytes);
        // the record and scope alphabets reach past the first parse error
        let alphabet = b"|=\n[]()'\\,. 0123456789AaInNetOrNotLayerParameterVariationValueName";
        let text: String = bytes
            .iter()
            .map(|b| alphabet[*b as usize % alphabet.len()] as char)
            .collect();
        check_text(&text);
    }
}
