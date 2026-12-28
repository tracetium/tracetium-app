//! How likely a component of a board is a connector, and why: Import Connectors shows the reason beside every
//! component it offers and ticks the likely ones. Nothing here imports anything.
//!
//! The reason comes from what the board says about the component – its mark, its footprint name, its comment, its
//! designator – in that order. A name that says "crystal" or "jumper" wins over the designator, so `X1` with a crystal
//! footprint is offered but not ticked.

use crate::assembly_link::{has_connector_prefix, BoardComponent};

/// Why a component is, or is not, taken for a connector.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reason {
    /// The parameter `System` = `Connector`.
    Marked,
    /// The footprint name or the comment names a kind of connector.
    Named {
        /// `footprint name` or `comment`.
        place: &'static str,
        kind: &'static str,
    },
    /// The designator letters are the usual ones of a connector (`J`, `CN`, `CON`, `CONN`).
    Designator(String),
    /// The footprint name or the comment names something else.
    NamedOther {
        place: &'static str,
        kind: &'static str,
    },
    /// The designator letters are used for connectors and for other parts (`P`, `X`), and nothing else tells.
    Unclear(String),
    /// Nothing says that it is a connector: a motor, a battery or a chip can still be the end of a cable.
    Other,
    /// Fewer than two pins, and no name tells that it is a connector.
    FewPins(usize),
}

impl Reason {
    /// Is the component a connector as far as the board tells? Such a component is ticked at first.
    pub fn likely(&self) -> bool {
        matches!(
            self,
            Reason::Marked | Reason::Named { .. } | Reason::Designator(_)
        )
    }

    /// The reason as Import Connectors shows it.
    pub fn text(&self) -> String {
        match self {
            Reason::Marked => "marked System = Connector".into(),
            Reason::Named { place, kind } => format!("{kind} ({place})"),
            Reason::Designator(letters) => format!("designator {letters}"),
            Reason::NamedOther { place, kind } => format!("looks like a {kind} ({place})"),
            Reason::Unclear(letters) => {
                format!("only the designator {letters} tells – tick it if it is a connector")
            }
            Reason::Other => "not named as a connector".into(),
            Reason::FewPins(0) => "no pins".into(),
            Reason::FewPins(_) => "only 1 pin – tick it if it is a connector".into(),
        }
    }
}

/// Words of a name that say "connector", with the kind shown to the user.
const CONNECTOR: &[(&str, &str)] = &[
    ("connector", "connector"),
    ("conn", "connector"),
    ("con", "connector"),
    ("header", "header"),
    ("hdr", "header"),
    ("pinheader", "header"),
    ("socket", "socket"),
    ("skt", "socket"),
    ("pinsocket", "socket"),
    ("receptacle", "socket"),
    ("plug", "plug"),
    ("jack", "jack"),
    ("terminal", "terminal block"),
    ("terminalblock", "terminal block"),
    ("tb", "terminal block"),
    ("usb", "USB connector"),
    ("hdmi", "HDMI connector"),
    ("rj", "RJ connector"),
    ("dsub", "D-Sub connector"),
    ("fpc", "flat cable connector"),
    ("ffc", "flat cable connector"),
    ("idc", "flat cable connector"),
    ("jst", "wire connector"),
    ("molex", "wire connector"),
    ("xt", "power connector"),
    ("sma", "coaxial connector"),
    ("bnc", "coaxial connector"),
    ("ufl", "coaxial connector"),
    ("microsd", "card socket"),
    ("sdcard", "card socket"),
];

/// Words of a name that say "something else", although the designator is one of a connector.
const OTHER: &[(&str, &str)] = &[
    ("crystal", "crystal"),
    ("xtal", "crystal"),
    ("oscillator", "crystal"),
    ("osc", "crystal"),
    ("resonator", "crystal"),
    ("jumper", "jumper"),
    ("solderjumper", "jumper"),
    ("solderbridge", "jumper"),
    ("testpoint", "test point"),
    ("testpad", "test point"),
    ("fiducial", "fiducial"),
    ("mountinghole", "mounting hole"),
];

/// The words of a name in lower case: runs of letters, split where a small letter is followed by a capital one, and
/// each two neighbours joined (`TestPoint` → `test`, `testpoint`, `point`; `HDR-2x16` → `hdr`, `hdrx`, `x`).
fn words(name: &str) -> Vec<String> {
    let mut parts: Vec<String> = Vec::new();
    let mut before: Option<char> = None;
    for c in name.chars() {
        if c.is_alphabetic() {
            let joins = before
                .is_some_and(|b| b.is_alphabetic() && !(b.is_lowercase() && c.is_uppercase()));
            if !joins {
                parts.push(String::new());
            }
            if let Some(p) = parts.last_mut() {
                p.extend(c.to_lowercase());
            }
        }
        before = Some(c);
    }
    let pairs: Vec<String> = parts.windows(2).map(|w| w.concat()).collect();
    parts.extend(pairs);
    parts
}

fn kind_in(name: &str, list: &[(&str, &'static str)]) -> Option<&'static str> {
    let words = words(name);
    list.iter()
        .find(|(word, _)| words.iter().any(|w| w == word))
        .map(|(_, kind)| *kind)
}

/// Why the component `c` is or is not taken for a connector.
pub fn reason(c: &BoardComponent) -> Reason {
    if c.system_connector {
        return Reason::Marked;
    }
    let names = [("footprint name", &c.footprint), ("comment", &c.comment)];
    for (place, text) in names {
        if let Some(kind) = kind_in(text, OTHER) {
            return Reason::NamedOther { place, kind };
        }
    }
    if c.pins.is_empty() {
        return Reason::FewPins(0);
    }
    for (place, text) in names {
        if let Some(kind) = kind_in(text, CONNECTOR) {
            return Reason::Named { place, kind };
        }
    }
    if c.pins.len() == 1 {
        return Reason::FewPins(1);
    }
    let letters: String = c
        .designator
        .chars()
        .take_while(char::is_ascii_alphabetic)
        .collect();
    if !has_connector_prefix(&c.designator) {
        Reason::Other
    } else if ["P", "X"].iter().any(|p| letters.eq_ignore_ascii_case(p)) {
        Reason::Unclear(letters)
    } else {
        Reason::Designator(letters)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn part(designator: &str, footprint: &str, comment: &str, pins: usize) -> BoardComponent {
        BoardComponent {
            designator: designator.into(),
            source_key: None,
            footprint: footprint.into(),
            comment: comment.into(),
            pins: (1..=pins).map(|n| n.to_string()).collect(),
            system_connector: false,
        }
    }

    #[test]
    fn a_name_in_the_footprint_or_the_comment_tells_the_kind() {
        for (footprint, comment, text) in [
            ("HDR-2x16", "CPU", "header (footprint name)"),
            ("PinHeader_1x02", "", "header (footprint name)"),
            ("TB35-3", "CAN1", "terminal block (footprint name)"),
            ("RJ45-MAG", "", "RJ connector (footprint name)"),
            ("MICROSD", "", "card socket (footprint name)"),
            ("X-14", "USB-C", "USB connector (comment)"),
        ] {
            // with these names even a designator used for other parts too is clear
            for designator in ["J1", "P1", "X1"] {
                let r = reason(&part(designator, footprint, comment, 2));
                assert!(r.likely(), "{footprint} {comment}");
                assert_eq!(r.text(), text);
            }
        }
    }

    #[test]
    fn a_crystal_a_jumper_and_a_test_point_are_not_likely() {
        for (footprint, kind) in [
            ("XTAL3225", "crystal"),
            ("Crystal_SMD_3225", "crystal"),
            ("SolderJumper-2", "jumper"),
            ("SOLDER_BRIDGE", "jumper"),
            ("TestPoint_Pad", "test point"),
            ("JUMPER HEADER", "jumper"),
        ] {
            let r = reason(&part("J1", footprint, "", 2));
            assert!(!r.likely(), "{footprint}");
            assert_eq!(r.text(), format!("looks like a {kind} (footprint name)"));
        }
    }

    #[test]
    fn the_designator_decides_when_no_name_does() {
        let likely = |d: &str, pins| reason(&part(d, "A-7", "CONTROL", pins)).likely();
        assert!(likely("J3", 2) && likely("CN1", 4) && likely("CON2", 2) && likely("conn9", 2));
        assert!(!likely("P3", 8) && !likely("X3", 8));
        assert!(!likely("J3", 1) && !likely("J3", 0));
        assert_eq!(reason(&part("BT1", "BAT-2S", "BATTERY", 2)), Reason::Other);
        // a word is matched as a whole: "CONTROL" and "SECOND" are not "CON"
        assert_eq!(kind_in("CONTROL SECOND", CONNECTOR), None);
    }

    #[test]
    fn a_header_without_pins_is_not_likely_and_the_mark_wins() {
        assert!(!reason(&part("J1", "HDR", "", 0)).likely());
        let mut marked = part("J1", "XTAL", "", 0);
        marked.system_connector = true;
        assert_eq!(reason(&marked), Reason::Marked);
        assert!(Reason::Marked.likely());
    }
}
