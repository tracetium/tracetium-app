//! Damage of ONE field of ONE record in a valid file, for the reader tests (shared by the test binaries that include
//! it). Every case is a pure function of (file, seed, number), so a failure message names the exact input.
//!
//! Short run (default): the number of cases per stream its test names. Long run: `TR_DAMAGED_CASES=<n>` cases per stream.
//! `TR_DAMAGED_SEED=<n>` starts another series.
#![allow(dead_code)] // each test binary uses its own part

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::io::{Cursor, Read, Write};
use std::time::Duration;

const SEED: u64 = 0x25DA_4A6E;
/// A read that takes longer is an endless (or useless) loop. The valid files read in milliseconds.
const TIME_LIMIT: Duration = Duration::from_secs(20);
/// Memory one read may hold at a time, above what was held before it: a fixed part and a multiple of the file.
const MEMORY_BASE: usize = 16 << 20;
const MEMORY_PER_BYTE: usize = 64;

/// The system allocator, counting the bytes each thread holds.
struct Counting;

thread_local! {
    // const-initialised cells without a destructor: usable inside the allocator
    static HELD: Cell<isize> = const { Cell::new(0) };
    static PEAK: Cell<isize> = const { Cell::new(0) };
}

fn count(change: isize) {
    let now = HELD.get() + change;
    HELD.set(now);
    PEAK.set(PEAK.get().max(now));
}

// SAFETY: every call goes to `System` with the caller's own arguments; the counting touches two plain cells.
#[allow(unsafe_code)]
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        count(l.size() as isize);
        // SAFETY: the caller's contract, passed on
        unsafe { System.alloc(l) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        count(-(l.size() as isize));
        // SAFETY: the caller's contract, passed on
        unsafe { System.dealloc(p, l) }
    }
    unsafe fn alloc_zeroed(&self, l: Layout) -> *mut u8 {
        count(l.size() as isize);
        // SAFETY: the caller's contract, passed on
        unsafe { System.alloc_zeroed(l) }
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
        // both blocks may exist while the contents move
        count(n as isize);
        count(-(l.size() as isize));
        // SAFETY: the caller's contract, passed on
        unsafe { System.realloc(p, l, n) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        // xorshift needs a state that is not zero
        Rng((seed ^ 0x9E37_79B9_7F4A_7C15).max(1))
    }
    pub fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    pub fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
    pub fn pick<'a, T>(&mut self, of: &'a [T]) -> &'a T {
        &of[self.below(of.len())]
    }
}

pub fn stream(bytes: &[u8], name: &str) -> Vec<u8> {
    let mut c = cfb::CompoundFile::open(Cursor::new(bytes)).unwrap();
    let mut v = Vec::new();
    c.open_stream(name).unwrap().read_to_end(&mut v).unwrap();
    v
}

/// A copy of the compound file `bytes` with stream `name` replaced by `data`.
pub fn with_stream(bytes: &[u8], name: &str, data: &[u8]) -> Vec<u8> {
    let mut c = cfb::CompoundFile::open(Cursor::new(bytes.to_vec())).unwrap();
    c.create_stream(name).unwrap().write_all(data).unwrap();
    c.flush().unwrap();
    c.into_inner().into_inner()
}

/// How many cases to run for each stream, and the seed of the series.
fn series(short: usize) -> (usize, u64) {
    let of = |k: &str| std::env::var(k).ok().and_then(|v| v.parse::<u64>().ok());
    (
        of("TR_DAMAGED_CASES").map_or(short, |n| n as usize),
        of("TR_DAMAGED_SEED").unwrap_or(SEED),
    )
}

/// Damages stream `name` of `file` once per case (`short` cases, or the long run) with `damage` (new stream bytes and what was changed) and gives the
/// file to `check`. Fails on a panic, on a read above the memory limit and on one above the time limit.
pub fn run(
    short: usize,
    file: &[u8],
    name: &str,
    damage: impl Fn(&[u8], &mut Rng) -> (Vec<u8>, String) + Send + Sync + 'static,
    check: impl Fn(&[u8], &[u8]) -> Result<(), String> + Send + Sync + 'static,
) {
    let (cases, seed) = series(short);
    let whole = stream(file, name);
    let file = file.to_vec();
    let stream_name = name.to_string();
    // the reads run in their own thread, so that one that never ends still fails the test with its case
    let (say, hear) = std::sync::mpsc::channel::<Option<String>>();
    let worker = std::thread::spawn(move || {
        for case in 0..cases as u64 {
            let mut rng = Rng::new(seed.wrapping_add(case.wrapping_mul(0x5851_F42D_4C95_7F2D)));
            let (data, what) = damage(&whole, &mut rng);
            let bytes = with_stream(&file, &stream_name, &data);
            let label = format!("{stream_name}, seed {seed}, case {case}: {what}");
            say.send(Some(label.clone())).unwrap();
            let before = HELD.get();
            PEAK.set(before);
            let result =
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| check(&bytes, &data)));
            let used = (PEAK.get() - before).max(0) as usize;
            match result {
                Ok(Ok(())) => {}
                Ok(Err(e)) => panic!("{label}: {e}"),
                Err(_) => panic!("{label}: the reader panicked"),
            }
            let limit = MEMORY_BASE + MEMORY_PER_BYTE * bytes.len();
            assert!(used <= limit, "{label}: {used} bytes held, limit {limit}");
        }
        say.send(None).unwrap();
    });
    let mut last = String::new();
    loop {
        match hear.recv_timeout(TIME_LIMIT) {
            Ok(Some(l)) => last = l,
            Ok(None) => break,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                panic!("{last}: not read within {TIME_LIMIT:?}")
            }
            // the worker failed: its own message is below
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    if let Err(e) = worker.join() {
        std::panic::resume_unwind(e);
    }
}

/// The records of a stream of `u32 header (length in the low 24 bits, kind in the top byte) | body`: (start, end)
/// with the header. `None` when a record runs past the end, bytes that are not zero are left over, or a text goes on
/// with another record behind its end mark. Written for the tests, not shared with the reader.
pub fn walk(data: &[u8]) -> Option<Vec<(usize, usize)>> {
    let mut out = Vec::new();
    let mut rest = data;
    while let Some((head, tail)) = rest.split_first_chunk::<4>() {
        let len = u32::from_le_bytes([head[0], head[1], head[2], 0]) as usize;
        let at = data.len() - rest.len();
        let body = tail.get(..len)?;
        let after = body.split(|b| *b == 0).skip(1).any(|t| {
            let t = t.to_ascii_uppercase();
            t.windows(8).any(|w| w == b"|RECORD=")
        });
        if head[3] == 0 && after {
            return None;
        }
        rest = &tail[len..];
        out.push((at, at + 4 + len));
    }
    rest.iter().all(|b| *b == 0).then_some(out)
}

/// Text values a number, index or name is replaced by. Coordinates outside 32 bits are not here: see the ignored
/// tests of the reader.
const VALUES: [&str; 14] = [
    "",
    "0",
    "-1",
    "1",
    "2",
    "7",
    "255",
    "65535",
    "65536",
    "2147483647",
    "-2147483648",
    "1e308",
    "x",
    "\u{1}|=",
];
/// Values for counts and indices, where every size is tested.
const COUNTS: [&str; 4] = [
    "4294967295",
    "9223372036854775807",
    "-9223372036854775808",
    "99999999999999999999",
];

/// Changes one field of one record of a stream of text and binary records (see [`walk`]).
pub fn damage_record(data: &[u8], rng: &mut Rng) -> (Vec<u8>, String) {
    let recs = walk(data).expect("the input is a valid stream");
    let ix = rng.below(recs.len());
    let (start, end) = recs[ix];
    let (head, body) = data[start..end].split_at(4);
    let kind = head[3];
    let (record, what) = match rng.below(8) {
        // the length alone: the body stays, so the next record starts at the wrong place
        0 => {
            let len = body.len() as u32;
            // the length that also takes in the next record
            let two = recs
                .get(ix + 1)
                .map_or(len, |(_, e)| (e - start - 4) as u32);
            let wrong = *rng.pick(&[
                0,
                1,
                len.saturating_sub(1),
                len.saturating_sub(3),
                len + 1,
                len + 4,
                len / 2,
                two,
                two,
                0x7F_FFFF,
                0xFF_FFFF,
            ]);
            let mut r = (wrong | u32::from(kind) << 24).to_le_bytes().to_vec();
            r.extend(body);
            (r, format!("length {len} -> {wrong}"))
        }
        // the kind of the record
        1 => {
            let k = *rng.pick(&[0u8, 1, 2, 0xD0, 0xFF]);
            let mut r = head.to_vec();
            r[3] = k;
            r.extend(body);
            (r, format!("kind {kind} -> {k}"))
        }
        // text without its end, or a record that stops early with a matching length
        2 => {
            let keep = if rng.below(2) == 0 {
                body.len().saturating_sub(1)
            } else {
                rng.below(body.len())
            };
            (framed(kind, &body[..keep]), format!("cut to {keep} bytes"))
        }
        _ if kind == 0 => {
            let (b, what) = damage_text(body, rng);
            (framed(kind, &b), what)
        }
        _ => {
            let (b, what) = damage_binary(body, rng);
            (framed(kind, &b), what)
        }
    };
    let mut out = data[..start].to_vec();
    out.extend(record);
    out.extend(&data[end..]);
    (out, format!("record {ix}, {what}"))
}

fn framed(kind: u8, body: &[u8]) -> Vec<u8> {
    let mut r = (body.len() as u32 | u32::from(kind) << 24)
        .to_le_bytes()
        .to_vec();
    r.extend(body);
    r
}

/// One `KEY=VALUE` of a text body: another value, no value, no key or twice.
pub fn damage_text(body: &[u8], rng: &mut Rng) -> (Vec<u8>, String) {
    let text = body.strip_suffix(&[0]).unwrap_or(body);
    let mut fields: Vec<Vec<u8>> = text.split(|b| *b == b'|').map(<[u8]>::to_vec).collect();
    let named: Vec<usize> = (0..fields.len())
        .filter(|i| fields[*i].contains(&b'='))
        .collect();
    if named.is_empty() {
        return damage_binary(body, rng);
    }
    let i = *rng.pick(&named);
    let was = fields[i].clone();
    let eq = was.iter().position(|b| *b == b'=').unwrap();
    let key = &was[..eq];
    let upper = String::from_utf8_lossy(key).to_ascii_uppercase();
    let counted = ["COUNT", "INDEX", "PARTID", "WEIGHT", "RECORD", "FONTID"]
        .iter()
        .any(|k| upper.contains(k));
    match rng.below(8) {
        0 => {
            fields.remove(i);
        }
        1 => fields[i] = key.to_vec(),
        2 => fields.push(was.clone()),
        3 => {
            fields[i].truncate(eq + 1);
            fields[i].extend(std::iter::repeat_n(b'9', 300));
        }
        4 => {
            fields[i].truncate(eq + 1);
            fields[i].extend([0xFF, 0x80, 0xC3, 0x28]);
        }
        n => {
            let v = if counted && n < 7 {
                *rng.pick(&COUNTS)
            } else {
                *rng.pick(&VALUES)
            };
            fields[i].truncate(eq + 1);
            fields[i].extend(v.as_bytes());
        }
    }
    let now = fields.get(i).cloned().unwrap_or_default();
    let mut out = fields.join(&b'|');
    out.push(0);
    let show = |b: &[u8]| String::from_utf8_lossy(&b[..b.len().min(60)]).into_owned();
    (out, format!("field {:?} -> {:?}", show(&was), show(&now)))
}

/// 1, 2, 4 or 8 bytes of a binary body: all zero, all ones, the largest positive value or random.
pub fn damage_binary(body: &[u8], rng: &mut Rng) -> (Vec<u8>, String) {
    let mut b = body.to_vec();
    if b.is_empty() {
        return (vec![0xFF], "one byte in an empty body".into());
    }
    let at = rng.below(b.len());
    let n = (*rng.pick(&[1usize, 2, 4, 8])).min(b.len() - at);
    let v = match rng.below(4) {
        0 => 0,
        1 => u64::MAX,
        2 => u64::MAX >> (65 - 8 * n),
        _ => rng.next(),
    };
    b[at..at + n].copy_from_slice(&v.to_le_bytes()[..n]);
    (b, format!("bytes {at}..{} -> {v:#x}", at + n))
}

/// How the records of one stream of a board or footprint library are framed.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Framing {
    /// `u8 kind`, then 6 blocks (pad), 2 blocks (text) or 1 block of `u32 length | bytes`.
    Blocks,
    /// `u32 length | text`.
    Text,
    /// `u16 kind | u32 length | text`.
    KindText,
}

/// The records of a stream: (start, end) of each, and of every block body in it. `None` when one runs past the end.
/// Written for the tests, not shared with the reader.
#[allow(clippy::type_complexity)]
pub fn walk_framed(
    data: &[u8],
    framing: Framing,
) -> Option<Vec<((usize, usize), Vec<(usize, usize)>)>> {
    let mut out = Vec::new();
    let mut at = 0;
    while at < data.len() {
        let start = at;
        let (head, blocks) = match framing {
            Framing::Blocks => (
                1,
                match data[at] {
                    2 => 6,
                    5 => 2,
                    _ => 1,
                },
            ),
            Framing::Text => (0, 1),
            Framing::KindText => (2, 1),
        };
        at += head;
        let mut bodies = Vec::new();
        for _ in 0..blocks {
            let len = data.get(at..at + 4)?;
            let len = u32::from_le_bytes([len[0], len[1], len[2], len[3]]) as usize;
            data.get(at + 4..at + 4 + len)?;
            bodies.push((at + 4, at + 4 + len));
            at += 4 + len;
        }
        out.push(((start, at), bodies));
    }
    Some(out)
}

/// Changes one field of one record of a framed stream; `skip` bytes in front of the first record stay.
pub fn damage_framed(
    framing: Framing,
    skip: usize,
    data: &[u8],
    rng: &mut Rng,
) -> (Vec<u8>, String) {
    let recs = walk_framed(&data[skip..], framing).expect("the input is a valid stream");
    let ix = rng.below(recs.len());
    let ((start, _), bodies) = &recs[ix];
    if framing != Framing::Text && rng.below(12) == 0 {
        let mut out = data.to_vec();
        let kind = *rng.pick(&[0u8, 1, 2, 3, 5, 11, 12, 0xFF]);
        out[skip + start] = kind;
        return (out, format!("record {ix}, kind -> {kind}"));
    }
    // the largest block has most of the fields
    let most = (0..bodies.len())
        .max_by_key(|b| bodies[*b].1 - bodies[*b].0)
        .unwrap();
    let block = if rng.below(2) == 0 {
        most
    } else {
        rng.below(bodies.len())
    };
    let (from, to) = (skip + bodies[block].0, skip + bodies[block].1);
    let body = &data[from..to];
    let len = body.len() as u32;
    let (length, body, what) = match rng.below(8) {
        0 => {
            let wrong = *rng.pick(&[
                0,
                1,
                len.saturating_sub(1),
                len + 1,
                len / 2,
                i32::MAX as u32,
                u32::MAX,
            ]);
            (wrong, body.to_vec(), format!("length {len} -> {wrong}"))
        }
        1 => {
            let keep = rng.below(body.len());
            (
                keep as u32,
                body[..keep].to_vec(),
                format!("cut to {keep} bytes"),
            )
        }
        _ => {
            let (b, what) = match framing {
                Framing::Blocks => damage_primitive(body, rng),
                _ => damage_text(body, rng),
            };
            (b.len() as u32, b, what)
        }
    };
    let mut out = data[..from - 4].to_vec();
    out.extend(length.to_le_bytes());
    out.extend(body);
    out.extend(&data[to..]);
    (out, format!("record {ix}, block {block}, {what}"))
}

/// A binary body; a region or 3D body holds a text part behind its 18-byte head (`u32 length | text`), which is
/// changed as text half of the time.
fn damage_primitive(body: &[u8], rng: &mut Rng) -> (Vec<u8>, String) {
    if let Some((head, rest)) = body.split_at_checked(18) {
        if let Some((len, rest)) = rest.split_first_chunk::<4>() {
            let len = u32::from_le_bytes(*len) as usize;
            if let Some((text, ring)) = rest.split_at_checked(len) {
                if text.contains(&b'=') && text.is_ascii() && rng.below(2) == 0 {
                    let (text, what) = damage_text(text, rng);
                    let mut out = head.to_vec();
                    out.extend((text.len() as u32).to_le_bytes());
                    out.extend(text);
                    out.extend(ring);
                    return (out, what);
                }
            }
        }
    }
    damage_binary(body, rng)
}
