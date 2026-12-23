//! QUEUE Q-112 (Q-074 / Q-041 leftovers): the location links of the design rule check report –
//! `tracetium://<board document>?at=x,y` (millimetres from the board origin, `tr_check::report::location_link`) – are
//! opened by the app. The installers register the scheme (`deep-link-protocols` of the packager: the .deb desktop
//! entry's `MimeType=x-scheme-handler/tracetium`, the NSIS installer's `Software\Classes\tracetium`), so the system
//! starts `tracetium <link>`.
//!
//! One running instance takes the link – without a port or a server (ARCHITECTURE §1): a running app keeps the file
//! `<config dir>/instance` fresh (`<pid> <unix seconds>`, rewritten every 2 s); a new process started with a link and
//! finding a fresh file of another process drops the link as one file into `<config dir>/links/` and exits at once.
//! The running app looks into that folder twice a second, takes every file out and jumps to the place: the board
//! document of the open project comes to the front, the view zooms onto the point with the focus marker (the jump of
//! the Messages panel) and the window is raised. A link to a document that is not in the open project says so in
//! Messages. Without a running instance the new process opens normally and takes the link itself after the start.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// The URL scheme of the report's links.
pub const SCHEME: &str = "tracetium://";
/// How old the instance file may be for its process to count as running.
pub const ALIVE: Duration = Duration::from_secs(6);
/// How often the running app rewrites the instance file.
pub const BEAT: Duration = Duration::from_secs(2);

/// A parsed location link: the board document (as the report names it) and the point in millimetres from the board
/// origin.
#[derive(Debug, Clone, PartialEq)]
pub struct Link {
    pub doc: String,
    pub x_mm: f64,
    pub y_mm: f64,
}

/// Is this command-line argument a location link?
pub fn is_link(arg: &str) -> bool {
    arg.len() > SCHEME.len() && arg[..SCHEME.len()].eq_ignore_ascii_case(SCHEME)
}

fn unpercent(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            let h = std::str::from_utf8(b.get(i + 1..i + 3)?).ok()?;
            out.push(u8::from_str_radix(h, 16).ok()?);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// Parse `tracetium://<doc>?at=x,y` (the document percent-encoded, a trailing `/` some systems add is ignored).
pub fn parse(link: &str) -> Option<Link> {
    let link = link.trim().trim_matches('"');
    if !is_link(link) {
        return None;
    }
    let rest = &link[SCHEME.len()..];
    let (doc, query) = rest.split_once('?')?;
    let doc = unpercent(doc.trim_end_matches('/'))?;
    if doc.is_empty() {
        return None;
    }
    let at = query
        .split('&')
        .find_map(|kv| kv.strip_prefix("at="))?
        .trim_end_matches('/');
    let (x, y) = at.split_once(',')?;
    let (x_mm, y_mm) = (x.trim().parse().ok()?, y.trim().parse().ok()?);
    let ok = |v: f64| v.is_finite() && v.abs() < 1.0e6;
    (ok(x_mm) && ok(y_mm)).then_some(Link { doc, x_mm, y_mm })
}

/// The files of the hand-over inside a config folder.
#[derive(Debug, Clone)]
pub struct Inbox {
    pub dir: PathBuf,
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

impl Inbox {
    pub fn new(config_dir: &Path) -> Inbox {
        Inbox {
            dir: config_dir.to_path_buf(),
        }
    }
    /// The user's config folder (`recent::config_dir`).
    pub fn user() -> Option<Inbox> {
        crate::recent::config_dir().map(|d| Inbox::new(&d))
    }
    fn instance_file(&self) -> PathBuf {
        self.dir.join("instance")
    }
    fn links_dir(&self) -> PathBuf {
        self.dir.join("links")
    }
    /// Mark this process as the running instance (called every [`BEAT`] by the running app).
    pub fn beat(&self) -> std::io::Result<()> {
        std::fs::create_dir_all(&self.dir)?;
        std::fs::write(
            self.instance_file(),
            format!("{} {}\n", std::process::id(), now_secs()),
        )
    }
    /// Another process marked itself running within [`ALIVE`]?
    pub fn other_alive(&self) -> bool {
        let Ok(t) = std::fs::read_to_string(self.instance_file()) else {
            return false;
        };
        let mut it = t.split_whitespace();
        let (Some(pid), Some(at)) = (
            it.next().and_then(|p| p.parse::<u32>().ok()),
            it.next().and_then(|s| s.parse::<u64>().ok()),
        ) else {
            return false;
        };
        pid != std::process::id() && now_secs().saturating_sub(at) <= ALIVE.as_secs()
    }
    /// Hand `link` to the running instance: true when another instance is alive and the link file is written.
    pub fn deliver(&self, link: &str) -> bool {
        if !self.other_alive() {
            return false;
        }
        let dir = self.links_dir();
        if std::fs::create_dir_all(&dir).is_err() {
            return false;
        }
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let name = format!("{nanos}-{}", std::process::id());
        // written under a temporary name first so the reader never sees half a link
        let tmp = dir.join(format!("{name}.tmp"));
        std::fs::write(&tmp, link.trim()).is_ok()
            && std::fs::rename(&tmp, dir.join(format!("{name}.link"))).is_ok()
    }
    /// Take the waiting links out of the folder (oldest first; each file is removed).
    pub fn take(&self) -> Vec<String> {
        let Ok(rd) = std::fs::read_dir(self.links_dir()) else {
            return Vec::new();
        };
        let mut files: Vec<PathBuf> = rd
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.extension().is_some_and(|x| x == "link"))
            .collect();
        files.sort();
        files
            .into_iter()
            .filter_map(|p| {
                let t = std::fs::read_to_string(&p).ok();
                let _ = std::fs::remove_file(&p);
                t.map(|t| t.trim().to_string())
            })
            .filter(|t| !t.is_empty())
            .collect()
    }
}

/// The board document of the open project a link names: the same name, else the same file name (ignoring case).
pub fn find_doc<'a>(docs: impl Iterator<Item = &'a str>, wanted: &str) -> Option<String> {
    let file = |s: &str| {
        s.rsplit(['/', '\\'])
            .next()
            .unwrap_or(s)
            .to_ascii_lowercase()
    };
    let docs: Vec<&str> = docs.collect();
    docs.iter()
        .find(|d| **d == wanted)
        .or_else(|| docs.iter().find(|d| file(d) == file(wanted)))
        .map(|d| d.to_string())
}

impl crate::TracetiumApp {
    /// Take a location link (Q-112): the board document of the open project comes to the front and the view zooms
    /// onto the point with the focus marker (the Messages jump); one Messages line says where it went or why not.
    /// True when the jump happened.
    pub fn open_link(&mut self, link: &str) -> bool {
        let Some(l) = parse(link) else {
            self.messages
                .push(format!("Link not understood: {}", link.trim()));
            return false;
        };
        let doc = find_doc(self.pcb_docs().iter().map(String::as_str), &l.doc);
        let Some(doc) = doc else {
            self.messages.push(format!(
                "Link: {} is not a board of the open project – open its project first",
                l.doc
            ));
            return false;
        };
        let origin = match self.project.as_mut().map(|p| {
            p.load_board(&doc)
                .as_ref()
                .map(|lb| lb.board().origin())
                .map_err(|_| ())
        }) {
            Some(Ok(o)) => o,
            _ => {
                self.messages.push(format!("Link: {doc} cannot be opened"));
                return false;
            }
        };
        let mm = |v: f64| (v * tr_model::units::UNITS_PER_MM as f64).round() as tr_model::Coord;
        let at = tr_model::Point::new(origin.x + mm(l.x_mm), origin.y + mm(l.y_mm));
        let r = tr_model::units::mm(0.5);
        let bbox = tr_model::Rect::new(
            tr_model::Point::new(at.x - r, at.y - r),
            tr_model::Point::new(at.x + r, at.y + r),
        );
        let ok = self.show_target(crate::messages::Target::Board {
            doc: doc.clone(),
            at,
            bbox,
            layer: None,
            objects: Vec::new(),
        });
        if ok {
            self.messages.push(format!(
                "Link: {doc} at ({}, {}) mm",
                tr_model::grid::trim_num(l.x_mm),
                tr_model::grid::trim_num(l.y_mm)
            ));
        }
        ok
    }

    /// The running app's side of the hand-over (called every frame): rewrite the instance file every [`BEAT`], look
    /// for handed-over links twice a second and take them (the window comes to the front), plus a link given on
    /// this process's own command line once a frame has been drawn.
    pub(crate) fn poll_links(&mut self, ctx: &egui::Context) {
        let Some(ib) = self.link_inbox.clone() else {
            return;
        };
        let now = ctx.input(|i| i.time);
        if self.link_beat.is_none_or(|t| now - t >= BEAT.as_secs_f64()) {
            let _ = ib.beat();
            self.link_beat = Some(now);
        }
        if self.link_poll.is_none_or(|t| now - t >= 0.5) {
            self.link_poll = Some(now);
            let got = ib.take();
            if !got.is_empty() {
                ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            }
            self.pending_links.extend(got);
        }
        for l in std::mem::take(&mut self.pending_links) {
            self.open_link(&l);
        }
        // keep looking while idle
        ctx.request_repaint_after(Duration::from_millis(500));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_parse() {
        let l = parse("tracetium://My%20Board.PcbDoc?at=1.000,-2.500").unwrap();
        assert_eq!(l.doc, "My Board.PcbDoc");
        assert_eq!((l.x_mm, l.y_mm), (1.0, -2.5));
        // the report's own builder round-trips
        let s = tr_check::report::location_link("A b+c.PcbDoc", 12.25, 3.0);
        assert_eq!(
            parse(&s),
            Some(Link {
                doc: "A b+c.PcbDoc".into(),
                x_mm: 12.25,
                y_mm: 3.0
            })
        );
        // quotes and a trailing slash some launchers add, any case of the scheme
        assert!(parse("\"TRACETIUM://Demo.PcbDoc?at=1,2/\"").is_some());
        assert!(parse("tracetium://Demo.PcbDoc").is_none());
        assert!(parse("tracetium://?at=1,2").is_none());
        assert!(parse("tracetium://Demo.PcbDoc?at=x,2").is_none());
        assert!(parse("https://Demo.PcbDoc?at=1,2").is_none());
        assert!(is_link("tracetium://x?at=1,2") && !is_link("Demo.PrjPcb"));
    }

    #[test]
    fn hand_over_through_the_config_folder() {
        let dir = std::env::temp_dir().join(format!("tr-links-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let ib = Inbox::new(&dir);
        // nobody running: nothing delivered
        assert!(!ib.other_alive());
        assert!(!ib.deliver("tracetium://Demo.PcbDoc?at=1,2"));
        // our own beat is not "another" instance
        ib.beat().unwrap();
        assert!(!ib.other_alive());
        // another process's fresh beat: delivered, taken out in order, the folder empty again
        std::fs::write(
            dir.join("instance"),
            format!("{} {}\n", u32::MAX - 7, now_secs()),
        )
        .unwrap();
        assert!(ib.other_alive());
        assert!(ib.deliver("tracetium://Demo.PcbDoc?at=1,2"));
        assert!(ib.deliver("tracetium://Demo.PcbDoc?at=3,4"));
        assert_eq!(
            ib.take(),
            vec![
                "tracetium://Demo.PcbDoc?at=1,2".to_string(),
                "tracetium://Demo.PcbDoc?at=3,4".to_string()
            ]
        );
        assert!(ib.take().is_empty());
        // a stale beat (older than ALIVE) does not count
        std::fs::write(
            dir.join("instance"),
            format!("{} {}\n", u32::MAX - 7, now_secs() - 60),
        )
        .unwrap();
        assert!(!ib.other_alive());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn documents_are_found_by_name() {
        let docs = ["Demo.SchDoc", "boards/Demo.PcbDoc"];
        assert_eq!(
            find_doc(docs.iter().copied(), "boards/Demo.PcbDoc").as_deref(),
            Some("boards/Demo.PcbDoc")
        );
        assert_eq!(
            find_doc(docs.iter().copied(), "demo.pcbdoc").as_deref(),
            Some("boards/Demo.PcbDoc")
        );
        assert_eq!(find_doc(docs.iter().copied(), "Other.PcbDoc"), None);
    }
}
