//! RefEDA channel-order probe (REFEDA_STANDING S3, synthetic): which order does RefEDA give the instances of a
//! multi-channel sheet when it assigns `$ChannelAlpha` (A, B, C …)? Corpus case (a reference board's switch group): five sheet
//! symbols on one child sheet – RefEDA's letters follow neither the file order nor the designator order, so
//! Tracetium's netlist splits / merges 10 nets there (TASKS_3_rust R2, a reference netlist).
//!
//! Five sheet symbols on `Top.SchDoc` reference `Ch.SchDoc` (one resistor R1, pin 1 on port P). Each symbol's sheet
//! entry P is wired to a net label `N_<symbol>`, so RefEDA's net `N_<symbol>` contains `R1<letter>-1` and shows
//! the letter it gave that symbol. The symbols are chosen so every candidate rule gives a different order:
//! file order, designator (alphabetical), IndexInSheet, UniqueID, and four position orders – `expected.tsv` lists
//! the letter per symbol for each rule.
//! Set `ch2` (second argument, R20261106T2009): CH1 gave alphabetical designators, but the corpus case has one
//! symbol whose designator carries a suffix ("<name><n>-<suffix>") and RefEDA put it FIRST – this set separates
//! alphabetical, natural, length-then-alphabetical, suffix-first and the old candidates.
//! Set `ch3` (R20261106T2308): CH2 gave AB3, K2-Z, K1, K4, K10 – the rule now in tr-conn (prefix alphabetical, suffixed
//! rest first, then natural) fits CH1 + CH2 + the corpus; this set of six separates it from 'suffixes ordered by
//! the suffix text', a digit-free prefix sorting before / after the shorter prefix and two suffixed designators.
//! Usage: `cargo run -p tr-io-refeda --example channel_probe -- <out dir> [ch2|ch3]`
use std::fmt::Write as _;
use tr_io_refeda::sample::write_schdoc_records;

struct Sym {
    name: &'static str,
    x: i32,
    y: i32,
    index_in_sheet: i32,
    uid: &'static str,
}

const SYMS: &[Sym] = &[
    Sym {
        name: "CH_B",
        x: 200,
        y: 100,
        index_in_sheet: 40,
        uid: "MMMMMMMM",
    },
    Sym {
        name: "CH_E",
        x: 50,
        y: 200,
        index_in_sheet: 10,
        uid: "AAAAAAAA",
    },
    Sym {
        name: "CH_A",
        x: 50,
        y: 50,
        index_in_sheet: 30,
        uid: "ZZZZZZZZ",
    },
    Sym {
        name: "CH_D",
        x: 200,
        y: 250,
        index_in_sheet: 20,
        uid: "GGGGGGGG",
    },
    Sym {
        name: "CH_C",
        x: 120,
        y: 150,
        index_in_sheet: 50,
        uid: "TTTTTTTT",
    },
];

const SYMS2: &[Sym] = &[
    Sym {
        name: "K2-Z",
        x: 50,
        y: 150,
        index_in_sheet: 30,
        uid: "QQQQQQQQ",
    },
    Sym {
        name: "K4",
        x: 50,
        y: 100,
        index_in_sheet: 10,
        uid: "CCCCCCCC",
    },
    Sym {
        name: "K10",
        x: 200,
        y: 100,
        index_in_sheet: 50,
        uid: "WWWWWWWW",
    },
    Sym {
        name: "K1",
        x: 50,
        y: 200,
        index_in_sheet: 20,
        uid: "HHHHHHHH",
    },
    Sym {
        name: "AB3",
        x: 200,
        y: 150,
        index_in_sheet: 40,
        uid: "NNNNNNNN",
    },
];

const SYMS3: &[Sym] = &[
    Sym {
        name: "M10",
        x: 50,
        y: 250,
        index_in_sheet: 10,
        uid: "DDDDDDDD",
    },
    Sym {
        name: "M3-A",
        x: 200,
        y: 250,
        index_in_sheet: 60,
        uid: "BBBBBBBB",
    },
    Sym {
        name: "MA",
        x: 50,
        y: 150,
        index_in_sheet: 20,
        uid: "FFFFFFFF",
    },
    Sym {
        name: "M2",
        x: 200,
        y: 150,
        index_in_sheet: 50,
        uid: "EEEEEEEE",
    },
    Sym {
        name: "M1-B",
        x: 50,
        y: 50,
        index_in_sheet: 30,
        uid: "CCCCCCCC",
    },
    Sym {
        name: "L5",
        x: 200,
        y: 50,
        index_in_sheet: 40,
        uid: "AAAAAAAA",
    },
];

/// (prefix = leading non-digits, rest, rest is all digits)
fn split(s: &str) -> (&str, &str, bool) {
    let i = s.find(|c: char| c.is_ascii_digit()).unwrap_or(s.len());
    let rest = &s[i..];
    (
        &s[..i],
        rest,
        !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit()),
    )
}

/// natural order key: digit runs compare as numbers
fn natural(s: &str) -> Vec<(u8, u64, String)> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut num: Option<u64> = None;
    for c in s.chars() {
        if let Some(d) = c.to_digit(10) {
            if !cur.is_empty() {
                out.push((1, 0, std::mem::take(&mut cur)));
            }
            num = Some(num.unwrap_or(0) * 10 + d as u64);
        } else {
            if let Some(n) = num.take() {
                out.push((0, n, String::new()));
            }
            cur.push(c);
        }
    }
    if let Some(n) = num {
        out.push((0, n, String::new()));
    }
    if !cur.is_empty() {
        out.push((1, 0, cur));
    }
    out
}

fn main() {
    let dir = std::path::PathBuf::from(std::env::args().nth(1).expect("out dir"));
    let set = std::env::args().nth(2).unwrap_or_default();
    let ch2 = set == "ch2";
    let ch3 = set == "ch3";
    let syms: &[Sym] = if ch3 {
        SYMS3
    } else if ch2 {
        SYMS2
    } else {
        SYMS
    };
    std::fs::create_dir_all(&dir).unwrap();
    // Top: per symbol 4 records (symbol, name, file name, entry) – OwnerIndex = the symbol's record index (1-based
    // after the sheet header record 0), then the wire + net label (owned by the sheet)
    let mut top: Vec<String> = Vec::new();
    for s in syms {
        let own = top.len() + 1;
        top.push(format!(
            "|RECORD=15|IndexInSheet={}|Location.X={}|Location.Y={}|XSize=20|YSize=10|Color=128|AreaColor=8454016|IsSolid=T|UniqueID={}|SymbolType=Normal",
            s.index_in_sheet, s.x, s.y, s.uid
        ));
        top.push(format!(
            "|RECORD=32|OwnerIndex={own}|Location.X={}|Location.Y={}|Text={}",
            s.x,
            s.y + 1,
            s.name
        ));
        top.push(format!(
            "|RECORD=33|OwnerIndex={own}|Location.X={}|Location.Y={}|Text=Ch.SchDoc",
            s.x,
            s.y - 11
        ));
        top.push(format!(
            "|RECORD=16|OwnerIndex={own}|Side=1|DistanceFromTop=5|Name=P|IOType=3|Color=128|AreaColor=8454143|TextColor=128"
        ));
    }
    for s in syms {
        let (x0, y) = (s.x + 20, s.y - 5);
        top.push(format!(
            "|RECORD=27|LocationCount=2|X1={x0}|Y1={y}|X2={}|Y2={y}|Color=8388608",
            x0 + 20
        ));
        top.push(format!(
            "|RECORD=25|Location.X={}|Location.Y={y}|Text=N_{}|Color=8388608",
            x0 + 10,
            s.name
        ));
    }
    let top_refs: Vec<&str> = top.iter().map(|s| s.as_str()).collect();
    write_schdoc_records(&dir.join("Top.SchDoc"), &top_refs).unwrap();
    write_schdoc_records(
        &dir.join("Ch.SchDoc"),
        &[
            "|RECORD=1|Location.X=30|Location.Y=30|CurrentPartId=1|PartCount=2|LibReference=RES|UniqueID=RRRRRRRR",
            "|RECORD=14|OwnerIndex=1|OwnerPartId=1|Location.X=29|Location.Y=28|Corner.X=31|Corner.Y=32|Color=128|AreaColor=11599871|IsSolid=T",
            "|RECORD=2|OwnerIndex=1|OwnerPartId=1|Location.X=30|Location.Y=32|PinLength=2|PinConglomerate=33|Electrical=4|Designator=1|Name=1",
            "|RECORD=2|OwnerIndex=1|OwnerPartId=1|Location.X=30|Location.Y=28|PinLength=2|PinConglomerate=35|Electrical=4|Designator=2|Name=2",
            "|RECORD=34|OwnerIndex=1|Location.X=32|Location.Y=31|Text=R1|Name=Designator|Color=8388608",
            "|RECORD=41|OwnerIndex=1|Location.X=32|Location.Y=29|Text=10k|Name=Comment|Color=8388608",
            "|RECORD=27|LocationCount=3|X1=30|Y1=34|X2=30|Y2=40|X3=50|Y3=40|Color=8388608",
            "|RECORD=18|Location.X=50|Location.Y=40|Width=6|Height=1|Name=P|IOType=3|Color=128|AreaColor=8454143",
        ],
    )
    .unwrap();
    std::fs::write(
        dir.join("ChProbe.PrjPcb"),
        "[Design]\r\nVersion=1.0\r\nChannelRoomNamingStyle=0\r\nChannelDesignatorFormatString=$Component$ChannelAlpha\r\nChannelRoomLevelSeperator=_\r\n[Document1]\r\nDocumentPath=Top.SchDoc\r\n[Document2]\r\nDocumentPath=Ch.SchDoc\r\n",
    )
    .unwrap();
    // candidate orders (indices into SYMS) → letter per symbol
    let n = syms.len();
    let by = |key: &dyn Fn(&Sym) -> (i64, i64, String)| {
        let mut ix: Vec<usize> = (0..n).collect();
        ix.sort_by_key(|&i| key(&syms[i]));
        ix
    };
    let order = |cmp: &dyn Fn(&Sym, &Sym) -> std::cmp::Ordering| {
        let mut ix: Vec<usize> = (0..n).collect();
        ix.sort_by(|&a, &b| cmp(&syms[a], &syms[b]));
        ix
    };
    let mut rules: Vec<(&str, Vec<usize>)> = vec![
        ("file_order", (0..n).collect()),
        ("designator_alpha", by(&|s| (0, 0, s.name.to_string()))),
        (
            "index_in_sheet",
            by(&|s| (s.index_in_sheet as i64, 0, String::new())),
        ),
        ("unique_id", by(&|s| (0, 0, s.uid.to_string()))),
        (
            "x_then_y_desc",
            by(&|s| (s.x as i64, -(s.y as i64), String::new())),
        ),
        (
            "x_then_y_asc",
            by(&|s| (s.x as i64, s.y as i64, String::new())),
        ),
        (
            "y_desc_then_x",
            by(&|s| (-(s.y as i64), s.x as i64, String::new())),
        ),
        (
            "y_asc_then_x",
            by(&|s| (s.y as i64, s.x as i64, String::new())),
        ),
    ];
    if ch3 {
        rules.push((
            "prefix_suffixed_first_natural",
            order(&|a, b| {
                let (pa, ra, na) = split(a.name);
                let (pb, rb, nb) = split(b.name);
                pa.cmp(pb)
                    .then(na.cmp(&nb))
                    .then(natural(ra).cmp(&natural(rb)))
            }),
        ));
        rules.push((
            "prefix_suffixed_first_by_suffix",
            order(&|a, b| {
                let (pa, ra, na) = split(a.name);
                let (pb, rb, nb) = split(b.name);
                let sa = ra.split_once('-').map(|x| x.1).unwrap_or("");
                let sb = rb.split_once('-').map(|x| x.1).unwrap_or("");
                pa.cmp(pb)
                    .then(na.cmp(&nb))
                    .then(sa.cmp(sb))
                    .then(natural(ra).cmp(&natural(rb)))
            }),
        ));
        rules.push((
            "designator_natural",
            order(&|a, b| natural(a.name).cmp(&natural(b.name))),
        ));
    }
    if ch2 {
        rules.push((
            "designator_natural",
            order(&|a, b| natural(a.name).cmp(&natural(b.name))),
        ));
        rules.push((
            "length_desc_then_alpha",
            order(&|a, b| b.name.len().cmp(&a.name.len()).then(a.name.cmp(b.name))),
        ));
        rules.push((
            "length_asc_then_alpha",
            order(&|a, b| a.name.len().cmp(&b.name.len()).then(a.name.cmp(b.name))),
        ));
        rules.push((
            "suffixed_first_then_alpha",
            order(&|a, b| {
                (!a.name.contains('-'))
                    .cmp(&!b.name.contains('-'))
                    .then(a.name.cmp(b.name))
            }),
        ));
    }
    let mut tsv = String::from("rule");
    for s in syms {
        let _ = write!(tsv, "\tN_{}", s.name);
    }
    tsv.push('\n');
    for (name, order) in &rules {
        let mut letter = vec!['?'; n];
        for (k, &i) in order.iter().enumerate() {
            letter[i] = (b'A' + k as u8) as char;
        }
        let _ = write!(tsv, "{name}");
        for l in &letter {
            let _ = write!(tsv, "\tR1{l}-1");
        }
        tsv.push('\n');
    }
    std::fs::write(dir.join("expected.tsv"), &tsv).unwrap();
    print!("{tsv}");
}
