//! The placements of the sheets in the design: every sheet symbol places its sheet once, `Repeat(name, first, last)`
//! once per channel (QUEUE Q-418).
//!
//! MEASURED in the reference tool:
//! * `Repeat(CH,2,4)` places its sheet three times. The rooms are numbered from 1 in the order of the channels (`CH1`,
//!   `CH2`, `CH3`), and so are `$ChannelAlpha` and `$ChannelIndex`; the nets of an entry `Repeat(port)` take the numbers
//!   as written (2, 3, 4).
//! * One channel (`Repeat(CH,1,1)`) is no repetition: its parts keep their designators.
//! * On a sheet that is itself repeated the numbers go on through the whole design: `Repeat(INN,1,2)` in the second of
//!   two channels makes `INN3` and `INN4`, a plain symbol `INN` makes `INN1` and `INN2`, one in each.
//! * A part of the board links to its channel by the place of the channel, from 1, before the unique id of the symbol
//!   (`\2SYMBOLID\PARTID`), also when there is only one channel. A plain symbol has no number there.
//! * `Repeat(CH,3,1)` places the sheet once. Upper and lower case and blanks make no difference.
//! * In Flat and Global scope a sheet is compiled once, whether a `Repeat` or several symbols place it.
//!
//! UNVERIFIED: channels from 0; which of several symbols a part links to in Flat and Global scope; plain symbols of one
//! sheet on a sheet that is repeated by several plain symbols (taken like the measured case).

use crate::{channel_order, Scope};
use std::collections::{BTreeMap, HashMap, HashSet};
use tr_model::sch::SchId;

/// More channels than this in one symbol are a typing error or a damaged file.
const MAX_CHANNELS: u32 = 1000;
/// Placements of one design; nested symbols multiply.
const MAX_PLACEMENTS: usize = 10_000;
/// Sheet symbols on the way down (a sheet that contains itself ends here).
const MAX_DEPTH: usize = 16;

/// `Repeat(name, first, last)`: the designator of a sheet symbol that stands for several channels.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Repeat {
    name: String,
    first: u32,
    count: u32,
}

/// What stands between the brackets of `Repeat(…)`.
fn repeat_arguments(text: &str) -> Option<&str> {
    let text = text.trim();
    let (head, rest) = text.split_once('(')?;
    let inner = rest.strip_suffix(')')?;
    head.trim().eq_ignore_ascii_case("repeat").then_some(inner)
}

/// `NAME` of a sheet entry `Repeat(NAME)`: one net per channel of the repeated sheet symbol.
pub fn repeated_entry(name: &str) -> Option<&str> {
    repeat_arguments(name)
        .map(str::trim)
        .filter(|n| !n.is_empty())
}

impl Repeat {
    /// `Ok(None)`: an ordinary designator. `Err`: written as `Repeat(…)`, but the channels cannot be told.
    fn parse(designator: &str) -> Result<Option<Repeat>, String> {
        let Some(inner) = repeat_arguments(designator) else {
            return Ok(None);
        };
        let parts: Vec<&str> = inner.split(',').map(str::trim).collect();
        let [name, first, last] = parts[..] else {
            return Err("it is not of the form Repeat(name, first, last)".into());
        };
        let (Ok(first), Ok(last)) = (first.parse::<u32>(), last.parse::<u32>()) else {
            return Err("the first and the last channel must be whole numbers".into());
        };
        let count = last
            .checked_sub(first)
            .ok_or("the last channel comes before the first")?
            .saturating_add(1);
        if count > MAX_CHANNELS {
            return Err(format!("more than {MAX_CHANNELS} channels"));
        }
        if name.is_empty() {
            return Err("the channels have no name".into());
        }
        Ok(Some(Repeat {
            name: name.to_string(),
            first,
            count,
        }))
    }

    fn room(&self, number: usize) -> String {
        format!("{}{number}", self.name)
    }
}

/// A sheet symbol.
pub(crate) struct Symbol {
    pub id: SchId,
    /// The sheet it places, when the project has it.
    pub child: Option<usize>,
    /// Its designator as drawn.
    pub name: String,
    pub unique_id: String,
    repeat: Option<Repeat>,
}

impl Symbol {
    /// `repeat`: the caller's format knows `Repeat(…)`. The text says why a `Repeat(…)` cannot be used.
    pub fn new(
        id: SchId,
        child: Option<usize>,
        name: String,
        unique_id: String,
        repeat: bool,
    ) -> (Symbol, Option<String>) {
        let (repeat, problem) = match Repeat::parse(&name) {
            Ok(r) if repeat => (r, None),
            Err(why) if repeat => (None, Some(why)),
            _ => (None, None),
        };
        let symbol = Symbol {
            id,
            child,
            name,
            unique_id,
            repeat,
        };
        (symbol, problem)
    }

    /// How often the symbol places its sheet.
    fn count(&self) -> usize {
        self.repeat.as_ref().map_or(1, |r| r.count as usize)
    }

    /// Name of the `k`-th channel within the parent sheet.
    fn room(&self, k: usize) -> String {
        match &self.repeat {
            Some(r) => r.room(r.first as usize + k),
            None => self.name.clone(),
        }
    }
}

/// How often the sheet symbols place each sheet.
pub(crate) fn references(symbols: &[Vec<Symbol>]) -> HashMap<usize, usize> {
    let mut refs: HashMap<usize, usize> = HashMap::new();
    for s in symbols.iter().flatten() {
        if let Some(c) = s.child {
            *refs.entry(c).or_default() += s.count();
        }
    }
    refs
}

/// (room name, channel index 0-based) of a sheet that is placed several times.
pub(crate) type Channel = Option<(String, usize)>;

/// One placement of a sheet in the design hierarchy.
#[derive(Default)]
pub(crate) struct Inst {
    pub sheet: usize,
    pub channel: Channel,
    /// Number of the channel as its `Repeat(…)` symbol gives it (not counted through the design).
    pub repeat_number: Option<usize>,
    /// Symbol object in this placement → the placements it makes, one per channel.
    pub children: HashMap<SchId, Vec<usize>>,
    /// Chain of sheet-symbol `UniqueID`s from the root (`/a/b`, empty for a root sheet).
    pub path: String,
    /// Unique ids of the sheet symbols on the way down as a board component links to them (`\A\B`, empty for a
    /// top sheet) and their names (Q-044).
    pub link: String,
    pub names: Vec<String>,
    /// The symbol's own name in its parent sheet (e.g. `INN2` in `Repeat(INN,1,2)` or `INN` for a plain symbol), not
    /// numbered through the design; `None` for a root sheet.
    pub local_name: Option<String>,
    /// Parent placement and the symbol in it.
    parent: Option<(usize, usize)>,
    /// Places among the channels of each level from the top sheet down.
    turn: Vec<usize>,
}

/// (symbol on its sheet, channel of the symbol).
type Placing = (usize, usize);

/// Place of every symbol and channel among those that place the same sheet from one parent sheet.
///
/// The reference tool letters the channels by the sheet-symbol designator (SheetName): not file order / IndexInSheet /
/// UniqueID / position. Synthetic probes (RefEDA lane): CH1 R20261106T1809 equal prefixes → alphabetical; CH2
/// R20261106T2009 AB3, K2-Z, K1, K4, K10 → letters A..E in that order; a private file with S2-X, S1, S3, S4, S5. Rule
/// fitting all three: [`channel_order`] (UNVERIFIED beyond these – probe R20261106T2308_CH3 separates suffix order and
/// mixed prefixes).
fn ranks(symbols: &[Symbol]) -> HashMap<Placing, usize> {
    let mut of_child: BTreeMap<usize, Vec<(String, Placing)>> = BTreeMap::new();
    for (i, s) in symbols.iter().enumerate() {
        if let Some(c) = s.child {
            let channels = (0..s.count()).map(|k| (s.room(k), (i, k)));
            of_child.entry(c).or_default().extend(channels);
        }
    }
    let mut out = HashMap::new();
    for mut same in of_child.into_values() {
        same.sort_by(|a, b| channel_order(&a.0, &b.0));
        out.extend(same.into_iter().enumerate().map(|(n, (_, key))| (key, n)));
    }
    out
}

/// Every sheet without a symbol is a root; from there each symbol places its sheet. The text says what was left out.
/// `numbered`: the symbols on a repeated sheet are numbered through the design (not in a KiCad project).
pub(crate) fn unfold(
    symbols: &[Vec<Symbol>],
    refs: &HashMap<usize, usize>,
    scope: Scope,
    numbered: bool,
) -> (Vec<Inst>, Option<String>) {
    let repeats = scope.is_hierarchical();
    let ranks: Vec<HashMap<Placing, usize>> = symbols.iter().map(|s| ranks(s)).collect();
    // (parent placement, symbol, channel of it), the last one first
    let mut todo: Vec<(usize, usize, usize)> = Vec::new();
    let push = |todo: &mut Vec<(usize, usize, usize)>, at: usize, sheet: usize| {
        for (i, s) in symbols[sheet].iter().enumerate() {
            for k in (0..s.count()).rev() {
                let rank = ranks[sheet].get(&(i, k));
                if rank == Some(&0) || (repeats && rank.is_some()) {
                    todo.push((at, i, k));
                }
            }
        }
    };
    let mut insts: Vec<Inst> = Vec::new();
    for sheet in (0..symbols.len()).filter(|s| !refs.contains_key(s)) {
        insts.push(Inst {
            sheet,
            turn: vec![insts.len()],
            ..Default::default()
        });
        push(&mut todo, insts.len() - 1, sheet);
    }
    let mut placed: HashSet<usize> = insts.iter().map(|i| i.sheet).collect();
    let mut left_out = None;
    while let Some((at, i, k)) = todo.pop() {
        let parent = &insts[at];
        let symbol = &symbols[parent.sheet][i];
        let Some(child) = symbol.child else {
            continue;
        };
        if parent.turn.len() > MAX_DEPTH || (!placed.insert(child) && !repeats) {
            continue;
        }
        if insts.len() >= MAX_PLACEMENTS {
            left_out = Some(format!(
                "the sheet symbols place more than {MAX_PLACEMENTS} sheets: the rest is not compiled"
            ));
            break;
        }
        let rank = ranks[parent.sheet].get(&(i, k)).copied().unwrap_or(0);
        let several = repeats && refs.get(&child).is_some_and(|n| *n > 1);
        let place = match &symbol.repeat {
            Some(_) if repeats => (k + 1).to_string(),
            _ => String::new(),
        };
        let mut turn = parent.turn.clone();
        turn.push(rank);
        let inst = Inst {
            sheet: child,
            channel: several.then(|| (symbol.room(k), rank)),
            repeat_number: symbol
                .repeat
                .as_ref()
                .filter(|_| repeats)
                .map(|r| r.first as usize + k),
            children: HashMap::new(),
            path: format!("{}/{}", parent.path, symbol.unique_id),
            link: format!("{}\\{place}{}", parent.link, symbol.unique_id),
            names: Vec::new(),
            local_name: Some(match &symbol.repeat {
                Some(r) if repeats => r.room(k + 1),
                _ => symbol.name.clone(),
            }),
            parent: Some((at, i)),
            turn,
        };
        let ci = insts.len();
        insts[at].children.entry(symbol.id).or_default().push(ci);
        insts.push(inst);
        push(&mut todo, ci, child);
    }
    if numbered && repeats {
        number_through(&mut insts, symbols);
    }
    name_levels(&mut insts, symbols);
    (insts, left_out)
}

/// Channel names and numbers of a design whose repeated sheets repeat the symbols on them.
fn number_through(insts: &mut [Inst], symbols: &[Vec<Symbol>]) {
    // placements of one symbol, and of all symbols of one sheet that place the same sheet
    let mut of_symbol: BTreeMap<(usize, usize), Vec<usize>> = BTreeMap::new();
    let mut of_sheet: BTreeMap<(usize, usize), Vec<usize>> = BTreeMap::new();
    let mut placements: HashMap<usize, usize> = HashMap::new();
    for (ci, inst) in insts.iter().enumerate() {
        if let Some((at, i)) = inst.parent {
            let on = insts[at].sheet;
            of_symbol.entry((on, i)).or_default().push(ci);
            of_sheet.entry((on, inst.sheet)).or_default().push(ci);
            *placements.entry(inst.sheet).or_default() += 1;
        }
    }
    let mut index = vec![0; insts.len()];
    for mut on in of_sheet.into_values() {
        on.sort_by(|a, b| insts[*a].turn.cmp(&insts[*b].turn));
        for (n, ci) in on.into_iter().enumerate() {
            index[ci] = n;
        }
    }
    for ((sheet, i), mut on) in of_symbol {
        let symbol = &symbols[sheet][i];
        on.sort_by(|a, b| insts[*a].turn.cmp(&insts[*b].turn));
        let several = on.len() > 1;
        for (n, ci) in on.into_iter().enumerate() {
            let room = match &symbol.repeat {
                Some(r) => r.room(n + 1),
                None if several => format!("{}{}", symbol.name, n + 1),
                None => symbol.name.clone(),
            };
            let repeated = placements.get(&insts[ci].sheet).is_some_and(|n| *n > 1);
            insts[ci].channel = repeated.then_some((room, index[ci]));
        }
    }
}

/// Every placement gets the names of the symbols on the way down to it.
fn name_levels(insts: &mut [Inst], symbols: &[Vec<Symbol>]) {
    // a placement comes after its parent
    for ci in 0..insts.len() {
        let Some((at, i)) = insts[ci].parent else {
            continue;
        };
        let symbol = &symbols[insts[at].sheet][i];
        let name = match (&insts[ci].channel, insts[ci].repeat_number, &symbol.repeat) {
            (Some((room, _)), _, _) => room.clone(),
            (None, Some(_), Some(r)) => r.room(1),
            _ => symbol.name.clone(),
        };
        let mut names = insts[at].names.clone();
        names.push(name);
        insts[ci].names = names;
    }
}
