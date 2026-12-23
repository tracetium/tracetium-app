//! Lossless S-expression tree.
//!
//! The tree keeps **every byte** of the file: each node carries the whitespace in front of it, a list also the
//! whitespace in front of its closing parenthesis, the document the bytes after the last node. Atoms and strings keep
//! their text exactly as written (number spelling, quoting, escapes). Writing a tree that was not edited therefore
//! gives the file back byte for byte, whatever program and version formatted it – this is what makes "open, change
//! one thing, save" leave the rest of a KiCad file untouched.
//!
//! Grammar accepted (derived from the published format description and from observing files):
//! * `(` … `)` lists, nested;
//! * quoted strings `"…"` with backslash escapes (the escaped character never ends the string);
//! * bare atoms: any run of bytes up to whitespace, `(`, `)` or `"`;
//! * whitespace: space, tab, CR, LF (kept as it is, including CR LF line ends and a UTF-8 byte order mark in front).
//!
//! Text is kept as spans into the source buffer until a node is edited, so a 50 MB board costs one buffer plus the
//! node vectors.

use std::fmt;
use std::ops::Range;

/// Deepest list nesting accepted. Real files stay below 20; the limit keeps a hostile file from exhausting the stack.
pub const MAX_DEPTH: usize = 200;

/// A piece of text: a span of the source buffer (unedited) or an owned string (edited / new).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Text {
    Src(u32, u32),
    Own(Box<str>),
}

impl Text {
    fn span(r: Range<usize>) -> Text {
        Text::Src(r.start as u32, r.end as u32)
    }
    pub fn own(s: impl Into<String>) -> Text {
        Text::Own(s.into().into_boxed_str())
    }
    pub fn get<'a>(&'a self, src: &'a str) -> &'a str {
        match self {
            Text::Src(a, b) => &src[*a as usize..*b as usize],
            Text::Own(s) => s,
        }
    }
    pub fn is_src(&self) -> bool {
        matches!(self, Text::Src(..))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kind {
    /// Bare atom (symbol or number), text as written.
    Atom(Text),
    /// Quoted string, text as written **including** the quotes and escapes.
    Str(Text),
    /// List; `close_lead` = whitespace in front of the closing parenthesis.
    List { items: Vec<Node>, close_lead: Text },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Node {
    /// Whitespace in front of the node.
    pub lead: Text,
    pub kind: Kind,
}

/// A parsed file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Doc {
    src: String,
    /// Top-level nodes (a KiCad file has exactly one list; more are kept as they are).
    pub nodes: Vec<Node>,
    /// Bytes after the last node (normally one line end).
    pub tail: Text,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParseError {
    NotUtf8 { at: usize },
    UnclosedString { at: usize },
    UnclosedList { at: usize },
    UnexpectedClose { at: usize },
    TooDeep { at: usize },
    TooLarge,
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ParseError::NotUtf8 { at } => write!(f, "the file is not UTF-8 text (byte {at})"),
            ParseError::UnclosedString { at } => {
                write!(f, "a quoted string opened at byte {at} is never closed")
            }
            ParseError::UnclosedList { at } => {
                write!(f, "a parenthesis opened at byte {at} is never closed")
            }
            ParseError::UnexpectedClose { at } => {
                write!(f, "a closing parenthesis at byte {at} has no opening one")
            }
            ParseError::TooDeep { at } => {
                write!(f, "lists nested deeper than {MAX_DEPTH} at byte {at}")
            }
            ParseError::TooLarge => write!(f, "the file is larger than 4 GB"),
        }
    }
}

impl std::error::Error for ParseError {}

#[inline]
fn is_ws(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\r' | b'\n')
}

impl Doc {
    /// Parse file bytes.
    pub fn parse_bytes(bytes: Vec<u8>) -> Result<Doc, ParseError> {
        let src = String::from_utf8(bytes).map_err(|e| ParseError::NotUtf8 {
            at: e.utf8_error().valid_up_to(),
        })?;
        Doc::parse(src)
    }

    /// Parse file text.
    pub fn parse(src: String) -> Result<Doc, ParseError> {
        Doc::parse_opts(src, false)
    }

    /// Parse a design-rule file (`.kicad_dru`): as [`Doc::parse`], and a `#` where a token would start opens a
    /// comment up to the end of the line. The comment is kept as part of the whitespace in front of the next node, so
    /// the round trip stays exact while quotes or parentheses inside a comment cannot unbalance the tree.
    pub fn parse_rules(src: String) -> Result<Doc, ParseError> {
        Doc::parse_opts(src, true)
    }

    fn parse_opts(src: String, hash_comments: bool) -> Result<Doc, ParseError> {
        if src.len() > u32::MAX as usize {
            return Err(ParseError::TooLarge);
        }
        let b = src.as_bytes();
        let n = b.len();
        // a byte order mark counts as leading whitespace of the first node
        let mut i = if b.starts_with(&[0xEF, 0xBB, 0xBF]) {
            3
        } else {
            0
        };
        let mut lead_start = 0usize;
        // open lists: (position of the parenthesis, whitespace in front of it, items so far)
        let mut stack: Vec<(usize, Text, Vec<Node>)> = Vec::new();
        let mut top: Vec<Node> = Vec::new();
        loop {
            loop {
                while i < n && is_ws(b[i]) {
                    i += 1;
                }
                if hash_comments && i < n && b[i] == b'#' {
                    while i < n && b[i] != b'\n' {
                        i += 1;
                    }
                } else {
                    break;
                }
            }
            let lead = Text::span(lead_start..i);
            if i >= n {
                if let Some((at, _, _)) = stack.last() {
                    return Err(ParseError::UnclosedList { at: *at });
                }
                return Ok(Doc {
                    src,
                    nodes: top,
                    tail: lead,
                });
            }
            match b[i] {
                b'(' => {
                    if stack.len() >= MAX_DEPTH {
                        return Err(ParseError::TooDeep { at: i });
                    }
                    stack.push((i, lead, Vec::new()));
                    i += 1;
                }
                b')' => {
                    let Some((_, list_lead, items)) = stack.pop() else {
                        return Err(ParseError::UnexpectedClose { at: i });
                    };
                    let node = Node {
                        lead: list_lead,
                        kind: Kind::List {
                            items,
                            close_lead: lead,
                        },
                    };
                    match stack.last_mut() {
                        Some(p) => p.2.push(node),
                        None => top.push(node),
                    }
                    i += 1;
                }
                b'"' => {
                    let start = i;
                    i += 1;
                    loop {
                        if i >= n {
                            return Err(ParseError::UnclosedString { at: start });
                        }
                        match b[i] {
                            b'\\' => i += 2,
                            b'"' => {
                                i += 1;
                                break;
                            }
                            _ => i += 1,
                        }
                    }
                    if i > n {
                        return Err(ParseError::UnclosedString { at: start });
                    }
                    let node = Node {
                        lead,
                        kind: Kind::Str(Text::span(start..i)),
                    };
                    match stack.last_mut() {
                        Some(p) => p.2.push(node),
                        None => top.push(node),
                    }
                }
                _ => {
                    let start = i;
                    while i < n && !is_ws(b[i]) && !matches!(b[i], b'(' | b')' | b'"') {
                        i += 1;
                    }
                    if let Some(end) = glued_keyword(b, start, i) {
                        i = end;
                    }
                    let node = Node {
                        lead,
                        kind: Kind::Atom(Text::span(start..i)),
                    };
                    match stack.last_mut() {
                        Some(p) => p.2.push(node),
                        None => top.push(node),
                    }
                }
            }
            lead_start = i;
        }
    }

    /// The source buffer the spans point into.
    pub fn src(&self) -> &str {
        &self.src
    }

    /// The file's main list (`(kicad_sch …)`, `(kicad_pcb …)`, `(footprint …)`, …).
    pub fn root(&self) -> Option<&Node> {
        self.nodes.iter().find(|n| n.is_list())
    }
    pub fn root_mut(&mut self) -> Option<&mut Node> {
        self.nodes.iter_mut().find(|n| n.is_list())
    }

    /// Serialise. An unedited document gives its source bytes back exactly.
    pub fn write(&self) -> String {
        let mut out = String::with_capacity(self.src.len() + 64);
        for n in &self.nodes {
            n.write_into(&self.src, &mut out);
        }
        out.push_str(self.tail.get(&self.src));
        out
    }

    /// Line end used by the file (`"\r\n"` when the first line ends so, else `"\n"`).
    pub fn line_end(&self) -> &'static str {
        match self.src.find('\n') {
            Some(i) if i > 0 && self.src.as_bytes()[i - 1] == b'\r' => "\r\n",
            _ => "\n",
        }
    }
}

impl Node {
    pub fn atom(text: impl Into<String>) -> Node {
        Node {
            lead: Text::own(" "),
            kind: Kind::Atom(Text::own(text)),
        }
    }
    /// A quoted string node holding `value` (escaped as KiCad writes it).
    pub fn string(value: &str) -> Node {
        Node {
            lead: Text::own(" "),
            kind: Kind::Str(Text::own(quote(value))),
        }
    }
    pub fn list(items: Vec<Node>) -> Node {
        Node {
            lead: Text::own(" "),
            kind: Kind::List {
                items,
                close_lead: Text::own(""),
            },
        }
    }
    pub fn with_lead(mut self, lead: impl Into<String>) -> Node {
        self.lead = Text::own(lead);
        self
    }

    pub fn is_list(&self) -> bool {
        matches!(self.kind, Kind::List { .. })
    }
    pub fn items(&self) -> &[Node] {
        match &self.kind {
            Kind::List { items, .. } => items,
            _ => &[],
        }
    }
    pub fn items_mut(&mut self) -> Option<&mut Vec<Node>> {
        match &mut self.kind {
            Kind::List { items, .. } => Some(items),
            _ => None,
        }
    }
    /// Text of an atom as written, or of a string as written (with quotes).
    pub fn raw<'a>(&'a self, src: &'a str) -> Option<&'a str> {
        match &self.kind {
            Kind::Atom(t) | Kind::Str(t) => Some(t.get(src)),
            Kind::List { .. } => None,
        }
    }
    /// The value of an atom (as written) or of a string (unescaped).
    pub fn value<'a>(&'a self, src: &'a str) -> Option<std::borrow::Cow<'a, str>> {
        match &self.kind {
            Kind::Atom(t) => Some(std::borrow::Cow::Borrowed(t.get(src))),
            Kind::Str(t) => Some(unquote(t.get(src))),
            Kind::List { .. } => None,
        }
    }
    /// The first item of a list when it is a bare atom: the list's name (`symbol`, `wire`, `at`, …).
    pub fn head<'a>(&'a self, src: &'a str) -> Option<&'a str> {
        match self.items().first().map(|n| &n.kind) {
            Some(Kind::Atom(t)) => Some(t.get(src)),
            _ => None,
        }
    }
    /// Is this a list named `name`?
    pub fn is(&self, src: &str, name: &str) -> bool {
        self.head(src) == Some(name)
    }
    /// Arguments of a list: the items after the name.
    pub fn args(&self) -> &[Node] {
        let it = self.items();
        if it.is_empty() {
            it
        } else {
            &it[1..]
        }
    }
    /// The first child list named `name`.
    pub fn child<'a>(&'a self, src: &str, name: &str) -> Option<&'a Node> {
        self.args().iter().find(|n| n.is(src, name))
    }
    pub fn child_mut<'a>(&'a mut self, src: &str, name: &str) -> Option<&'a mut Node> {
        self.items_mut()?
            .iter_mut()
            .skip(1)
            .find(|n| n.is(src, name))
    }
    /// All child lists named `name`, in file order.
    pub fn children<'a>(&'a self, src: &'a str, name: &'a str) -> impl Iterator<Item = &'a Node> {
        self.args().iter().filter(move |n| n.is(src, name))
    }
    /// Value of argument `i` (0 = first item after the name).
    pub fn arg<'a>(&'a self, src: &'a str, i: usize) -> Option<std::borrow::Cow<'a, str>> {
        self.args().get(i).and_then(|n| n.value(src))
    }
    /// First argument of the child list `name` – the common `(name value)` pair.
    pub fn prop<'a>(&'a self, src: &'a str, name: &str) -> Option<std::borrow::Cow<'a, str>> {
        self.child(src, name).and_then(|c| c.arg(src, 0))
    }
    /// Does the list contain the bare atom `word` among its arguments (flags like `hide`, `locked`)?
    pub fn has_flag(&self, src: &str, word: &str) -> bool {
        self.args()
            .iter()
            .any(|n| matches!(&n.kind, Kind::Atom(t) if t.get(src) == word))
    }

    /// Replace the text of an atom / string node. `text` is the new text **as written** (use [`quote`] for strings).
    pub fn set_raw(&mut self, text: impl Into<String>) {
        match &mut self.kind {
            Kind::Atom(t) | Kind::Str(t) => *t = Text::own(text),
            Kind::List { .. } => {}
        }
    }
    /// Set argument `i` of a list to a new value, keeping the argument's kind (atom stays atom, string stays a
    /// quoted string) and its whitespace. Returns false when there is no such scalar argument.
    pub fn set_arg(&mut self, i: usize, value: &str) -> bool {
        let Some(items) = self.items_mut() else {
            return false;
        };
        match items.get_mut(i + 1).map(|n| &mut n.kind) {
            Some(Kind::Atom(t)) => {
                *t = Text::own(value);
                true
            }
            Some(Kind::Str(t)) => {
                *t = Text::own(quote(value));
                true
            }
            _ => false,
        }
    }

    /// Was any part of this node (or of a node below it) edited or created after parsing?
    pub fn is_edited(&self) -> bool {
        if !self.lead.is_src() {
            return true;
        }
        match &self.kind {
            Kind::Atom(t) | Kind::Str(t) => !t.is_src(),
            Kind::List { items, close_lead } => {
                !close_lead.is_src() || items.iter().any(Node::is_edited)
            }
        }
    }

    pub fn write_into(&self, src: &str, out: &mut String) {
        out.push_str(self.lead.get(src));
        match &self.kind {
            Kind::Atom(t) | Kind::Str(t) => out.push_str(t.get(src)),
            Kind::List { items, close_lead } => {
                out.push('(');
                for n in items {
                    n.write_into(src, out);
                }
                out.push_str(close_lead.get(src));
                out.push(')');
            }
        }
    }

    /// Make the node independent of the source buffer it was parsed from (to move it into another document).
    pub fn detach(&mut self, src: &str) {
        fn own(t: &mut Text, src: &str) {
            if let Text::Src(..) = t {
                *t = Text::own(t.get(src));
            }
        }
        own(&mut self.lead, src);
        match &mut self.kind {
            Kind::Atom(t) | Kind::Str(t) => own(t, src),
            Kind::List { items, close_lead } => {
                own(close_lead, src);
                for n in items {
                    n.detach(src);
                }
            }
        }
    }
}

/// A defect of files in the wild (OBSERVED: a board shipped with release 9.0.8 of the other program holds
/// `(curved_edges no)filter_ratio 0.9)` 349 times inside `(teardrops …)` – the opening parenthesis and the line
/// break of `(filter_ratio 0.9)` are missing; the releases 9.0.8 and 10.0.6 of its command-line tool load the file):
/// the keyword `filter_ratio` written directly behind a closing parenthesis and followed by one number and a
/// closing parenthesis. The whole of `filter_ratio 0.9)` is taken as ONE token – the lists stay balanced, the
/// bytes are written back as they are, and nothing reads the value. Returns the end of that token.
fn glued_keyword(b: &[u8], start: usize, end: usize) -> Option<usize> {
    if &b[start..end] != b"filter_ratio" || start == 0 || b[start - 1] != b')' {
        return None;
    }
    let mut i = end;
    while i < b.len() && (b[i] == b' ' || b[i] == b'\t') {
        i += 1;
    }
    let number = i;
    while i < b.len() && (b[i].is_ascii_digit() || matches!(b[i], b'.' | b'-')) {
        i += 1;
    }
    (i > number && number > end && i < b.len() && b[i] == b')').then_some(i + 1)
}

/// Quote a value the way the files are written: `"` and `\` escaped with a backslash, line feed as `\n`, carriage
/// return as `\r`. Everything else goes out as it is – UTF-8 and also a tab (observed: the files hold a literal tab
/// inside strings, never `\t`; over 2.1 million strings of shipped files re-quote to their own spelling this way).
pub fn quote(value: &str) -> String {
    let mut s = String::with_capacity(value.len() + 2);
    s.push('"');
    for c in value.chars() {
        match c {
            '"' => s.push_str("\\\""),
            '\\' => s.push_str("\\\\"),
            '\n' => s.push_str("\\n"),
            '\r' => s.push_str("\\r"),
            c => s.push(c),
        }
    }
    s.push('"');
    s
}

/// Value of a quoted string as written (`raw` includes the quotes). Unknown escapes keep the escaped character.
pub fn unquote(raw: &str) -> std::borrow::Cow<'_, str> {
    let inner = raw
        .strip_prefix('"')
        .and_then(|r| r.strip_suffix('"'))
        .unwrap_or(raw);
    if !inner.contains('\\') {
        return std::borrow::Cow::Borrowed(inner);
    }
    let mut out = String::with_capacity(inner.len());
    let mut it = inner.chars().peekable();
    while let Some(c) = it.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match it.next() {
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some('t') => out.push('\t'),
            Some('a') => out.push('\u{7}'),
            Some('b') => out.push('\u{8}'),
            Some('f') => out.push('\u{c}'),
            Some('v') => out.push('\u{b}'),
            Some('x') => {
                // up to two hex digits
                let mut v = 0u32;
                let mut k = 0;
                while k < 2 {
                    match it.peek().and_then(|c| c.to_digit(16)) {
                        Some(d) => {
                            v = v * 16 + d;
                            it.next();
                            k += 1;
                        }
                        None => break,
                    }
                }
                if k == 0 {
                    out.push('x');
                } else {
                    out.push(char::from_u32(v).unwrap_or('\u{fffd}'));
                }
            }
            Some(d @ '0'..='7') => {
                // up to three octal digits
                let mut v = d.to_digit(8).unwrap_or(0);
                let mut k = 1;
                while k < 3 {
                    match it.peek().and_then(|c| c.to_digit(8)) {
                        Some(d) => {
                            v = v * 8 + d;
                            it.next();
                            k += 1;
                        }
                        None => break,
                    }
                }
                out.push(char::from_u32(v).unwrap_or('\u{fffd}'));
            }
            Some(other) => out.push(other),
            None => out.push('\\'),
        }
    }
    std::borrow::Cow::Owned(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rt(s: &str) {
        let d = Doc::parse(s.to_string()).unwrap();
        assert_eq!(d.write(), s);
        assert!(!d.nodes.iter().any(Node::is_edited));
    }

    /// The defect of [`glued_keyword`]: the file reads, the lists are balanced, every byte is written back; the
    /// same letters anywhere else are an ordinary atom, and a missing parenthesis elsewhere is still an error.
    #[test]
    fn a_keyword_glued_behind_a_closing_parenthesis_is_one_token() {
        let s = "(pad \"1\"\n\t(teardrops\n\t\t(max_width 2)\n\t\t(curved_edges no)filter_ratio 0.9)\n\t(enabled yes)\n\t(prefer_zone_connections yes)\n)\n(uuid \"u\")\n)\n";
        rt(s);
        let d = Doc::parse(s.to_string()).unwrap();
        let pad = d.root().unwrap();
        assert_eq!(d.nodes.len(), 1);
        let t = pad.child(d.src(), "teardrops").unwrap();
        assert_eq!(t.items().len(), 6);
        assert_eq!(t.items()[3].raw(d.src()), Some("filter_ratio 0.9)"));
        assert!(t.child(d.src(), "enabled").is_some());
        assert!(pad.child(d.src(), "uuid").is_some());
        // not the defect: the word as a list head, the word behind white space, no number, another word
        let d = Doc::parse("(a (filter_ratio 0.9) (b) filter_ratio 0.9)".to_string()).unwrap();
        assert_eq!(d.root().unwrap().items().len(), 5);
        assert!(Doc::parse("(a (b)filter_ratio x)".to_string()).is_ok());
        assert_eq!(
            Doc::parse("(a (b)other 0.9))".to_string()).unwrap_err(),
            ParseError::UnexpectedClose { at: 16 }
        );
    }

    #[test]
    fn round_trip_keeps_every_byte() {
        rt("");
        rt("\n");
        rt("(a)");
        rt("(kicad_sch (version 20230121) (generator eeschema)\n\n  (uuid 2e45)\n)\n");
        rt("(kicad_sch\r\n\t(version 20250114)\r\n\t(generator \"eeschema\")\r\n)\r\n");
        rt("\u{feff}(a  (b \"x \\\" ( ) y\")   c\t)  \n\n");
        rt("( )  (  ( ) ) atom \"s\"");
        rt("(a\"b\"c(d)e)");
        rt("(text \"line1\\nline2 \\\\\" (at 1.0 -2.50 90))");
    }

    #[test]
    fn errors() {
        let e = |s: &str| Doc::parse(s.to_string()).unwrap_err();
        assert_eq!(e("(a (b)"), ParseError::UnclosedList { at: 0 });
        assert_eq!(e("(a))"), ParseError::UnexpectedClose { at: 3 });
        assert_eq!(e("(a \"b)"), ParseError::UnclosedString { at: 3 });
        assert_eq!(e("(a \"b\\"), ParseError::UnclosedString { at: 3 });
        assert_eq!(
            Doc::parse_bytes(vec![b'(', 0xff, b')']).unwrap_err(),
            ParseError::NotUtf8 { at: 1 }
        );
        let deep = "(".repeat(MAX_DEPTH + 1);
        assert_eq!(e(&deep), ParseError::TooDeep { at: MAX_DEPTH });
        // exactly MAX_DEPTH levels parse
        let ok = format!("{}{}", "(".repeat(MAX_DEPTH), ")".repeat(MAX_DEPTH));
        rt(&ok);
    }

    #[test]
    fn hostile_input_is_an_error_value() {
        let e = |s: String| Doc::parse(s).unwrap_err();
        // far deeper than any stack would survive with a recursive reader
        assert_eq!(
            e("(".repeat(100_000)),
            ParseError::TooDeep { at: MAX_DEPTH }
        );
        assert_eq!(
            e(")".repeat(100_000)),
            ParseError::UnexpectedClose { at: 0 }
        );
        // a real file cut at every byte position: an error or a tree, never a panic
        let whole = "(kicad_sch (version 20230121)\n  (label \"A\\\"b\" (at 1 2 0) (uuid u))\n)\n";
        for cut in 0..whole.len() {
            if whole.is_char_boundary(cut) {
                let _ = Doc::parse(whole[..cut].to_string());
            }
        }
        // bytes cut inside a multi-byte character
        assert!(matches!(
            Doc::parse_bytes("(a \"µ\")".as_bytes()[..5].to_vec()),
            Err(ParseError::NotUtf8 { .. })
        ));
    }

    #[test]
    fn rule_file_comments() {
        let text = "(version 1)\n# a comment with ( and \" inside\n(rule \"HV\"\n  # indented )\n  (constraint clearance (min 1.5mm)))\n# last\n";
        // as a plain file the comment unbalances the tree
        assert!(Doc::parse(text.to_string()).is_err());
        let d = Doc::parse_rules(text.to_string()).unwrap();
        assert_eq!(d.write(), text);
        assert_eq!(d.nodes.len(), 2);
        let s = d.src();
        assert_eq!(d.nodes[1].arg(s, 0).as_deref(), Some("HV"));
        // '#' inside a token is not a comment
        let d = Doc::parse_rules("(net /A#B) (c \"#x\")".to_string()).unwrap();
        assert_eq!(d.nodes[0].arg(d.src(), 0).as_deref(), Some("/A#B"));
    }

    #[test]
    fn access() {
        let d = Doc::parse(
            "(kicad_sch (version 20230121) (generator \"ee\\\"s\")\n (wire (pts (xy 1 2) (xy 3 4)) hide (uuid u1))\n (wire (uuid u2)))"
                .to_string(),
        )
        .unwrap();
        let s = d.src();
        let r = d.root().unwrap();
        assert_eq!(r.head(s), Some("kicad_sch"));
        assert_eq!(r.prop(s, "version").as_deref(), Some("20230121"));
        assert_eq!(r.prop(s, "generator").as_deref(), Some("ee\"s"));
        let w: Vec<_> = r.children(s, "wire").collect();
        assert_eq!(w.len(), 2);
        assert!(w[0].has_flag(s, "hide"));
        assert!(!w[1].has_flag(s, "hide"));
        assert_eq!(w[1].prop(s, "uuid").as_deref(), Some("u2"));
        let xy: Vec<_> = w[0].child(s, "pts").unwrap().children(s, "xy").collect();
        assert_eq!(xy[1].arg(s, 1).as_deref(), Some("4"));
    }

    #[test]
    fn edit_one_value_changes_only_that_value() {
        let text = "(kicad_sch (version 20230121)\n  (label \"A\" (at 10.16 20.32 0)\n    (uuid u1)\n  )\n)\n";
        let mut d = Doc::parse(text.to_string()).unwrap();
        let src = d.src().to_string();
        let root = d.root_mut().unwrap();
        let label = root.child_mut(&src, "label").unwrap();
        assert!(label.set_arg(0, "B \"q\"\n"));
        let at = label.child_mut(&src, "at").unwrap();
        assert!(at.set_arg(1, "22.86"));
        assert!(!at.set_arg(7, "1"));
        assert_eq!(
            d.write(),
            "(kicad_sch (version 20230121)\n  (label \"B \\\"q\\\"\\n\" (at 10.16 22.86 0)\n    (uuid u1)\n  )\n)\n"
        );
        assert!(d.root().unwrap().is_edited());
        assert!(!d
            .root()
            .unwrap()
            .child(&src, "version")
            .unwrap()
            .is_edited());
    }

    #[test]
    fn quote_unquote() {
        for v in ["", "plain", "a\"b", "back\\slash", "l1\nl2\r\tx", "ž ü µ Ω"] {
            assert_eq!(unquote(&quote(v)), v);
        }
        assert_eq!(unquote("\"\\x41\\101\\q\""), "AAq");
        assert_eq!(quote("a\"b\\c\n"), "\"a\\\"b\\\\c\\n\"");
    }

    #[test]
    fn new_nodes_and_detach() {
        let mut a = Doc::parse("(a (b 1))".to_string()).unwrap();
        let b = Doc::parse("(x (y \"z\"))".to_string()).unwrap();
        let mut y = b.root().unwrap().child(b.src(), "y").unwrap().clone();
        y.detach(b.src());
        let items = a.root_mut().unwrap().items_mut().unwrap();
        items.push(y);
        items.push(Node::list(vec![
            Node::atom("uuid").with_lead(""),
            Node::string("k"),
        ]));
        assert_eq!(a.write(), "(a (b 1) (y \"z\") (uuid \"k\"))");
    }
}
