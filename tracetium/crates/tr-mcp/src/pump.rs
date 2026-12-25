//! The bridge between the client's pipe and the UI thread. A reader thread splits stdin into lines, puts them into a
//! queue and wakes the UI; [`Pump::frame`] – called once per frame on the UI thread – answers the queued requests
//! in order and writes the responses. No socket, no port, no other thread touches the application.

use crate::server::Server;
use std::io::{BufRead, Write};
use std::sync::mpsc::{channel, Receiver, Sender, TryRecvError};
use tr_ui::TracetiumApp;

/// What the reader thread sends.
pub enum Input {
    Line(String),
    /// The client closed its end (or the pipe broke).
    Closed,
}

/// Requests answered in one frame at most – the window repaints between batches, so a long burst of calls never
/// freezes it.
pub const MAX_PER_FRAME: usize = 8;

pub struct Pump {
    rx: Receiver<Input>,
    out: Box<dyn Write + Send>,
    pub server: Server,
    /// The client went away: the window stays (the user may have unsaved work), tools stop.
    pub disconnected: bool,
    /// A `get_image` call needs the window's frame: the host sends the screenshot command once
    /// ([`Pump::take_screenshot_request`]).
    want_frame: bool,
    /// The status-bar line "Assistant: …": the number of tool calls it was last written for and the time (egui
    /// seconds) it disappears.
    line_calls: u64,
    line_until: f64,
}

/// Seconds the status bar shows the last tool call (spec R3 §5.10).
pub const STATUS_LINE_SECONDS: f64 = 5.0;

/// The last tool call as one status-bar line: first line only, at most 160 characters.
pub fn status_line(last_call: &str) -> String {
    let first = last_call.lines().next().unwrap_or_default();
    if first.chars().count() > 160 {
        let cut: String = first.chars().take(159).collect();
        format!("{cut}…")
    } else {
        first.to_string()
    }
}

/// Frames a `get_image` call waits for the window before it answers `not_available` (a hidden or minimised
/// window draws nothing).
pub const IMAGE_FRAMES: u32 = 300;

impl Pump {
    /// A pump fed from `rx` and writing to `out` (tests, and the building block of [`Pump::stdio`]).
    pub fn new(rx: Receiver<Input>, out: Box<dyn Write + Send>) -> Pump {
        let mut server = Server::new();
        server.async_jobs = true;
        Pump {
            rx,
            out,
            server,
            disconnected: false,
            want_frame: false,
            line_calls: 0,
            line_until: 0.0,
        }
    }

    /// The real thing: stdin → queue (reader thread, wakes the UI through `ctx`), responses → stdout.
    pub fn stdio(ctx: egui::Context) -> Pump {
        let (tx, rx) = channel();
        std::thread::Builder::new()
            .name("mcp-stdin".into())
            .spawn(move || read_lines(std::io::stdin().lock(), tx, move || ctx.request_repaint()))
            .expect("the stdin reader thread starts");
        Pump::new(rx, Box::new(std::io::stdout()))
    }

    /// Answer the queued requests (at most [`MAX_PER_FRAME`]). Returns how many lines were taken; when the queue may
    /// hold more the caller asks for another frame.
    pub fn frame(&mut self, app: &mut TracetiumApp) -> usize {
        self.frame_with(app, None, 1.0)
    }

    /// One frame inside the window: the screenshot the window delivered this frame (if any) goes to a waiting
    /// `get_image` call, the screenshot command is sent when one is needed, and the UI is kept awake while work
    /// is queued. Call it before the application draws.
    pub fn frame_in_ui(&mut self, app: &mut TracetiumApp, ctx: &egui::Context) -> usize {
        let shot = ctx.input(|i| {
            i.events.iter().find_map(|e| match e {
                egui::Event::Screenshot { image, .. } => Some(image.clone()),
                _ => None,
            })
        });
        let n = self.frame_with(app, shot.as_deref(), ctx.pixels_per_point());
        if self.take_screenshot_request() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
        }
        if n > 0 || self.server.pending.is_some() {
            ctx.request_repaint();
        }
        if self.show_status_line(app, ctx.input(|i| i.time)) {
            // wake once more when the line is due to disappear
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(
                STATUS_LINE_SECONDS + 0.1,
            ));
        }
        n
    }

    /// The user sees every tool call: after a call the status bar shows "Assistant: <tool> – <result>" for
    /// [`STATUS_LINE_SECONDS`] (`now` = the UI clock in seconds). True when a new line was written.
    pub fn show_status_line(&mut self, app: &mut TracetiumApp, now: f64) -> bool {
        if self.server.calls != self.line_calls {
            self.line_calls = self.server.calls;
            app.assistant_line = self.server.last_call.as_deref().map(status_line);
            self.line_until = now + STATUS_LINE_SECONDS;
            return true;
        }
        if app.assistant_line.is_some() && now >= self.line_until {
            app.assistant_line = None;
        }
        false
    }

    /// True once after a `get_image` call became ready for its frame: the host asks the window for a screenshot.
    pub fn take_screenshot_request(&mut self) -> bool {
        std::mem::take(&mut self.want_frame)
    }

    fn write(&mut self, resp: &str) {
        // a client that stopped reading must not take the window down with it
        let w = writeln!(self.out, "{resp}").and_then(|()| self.out.flush());
        if w.is_err() {
            self.disconnected = true;
        }
    }

    /// A waiting `get_image`: frame 1 zooms onto the region (the view exists now), frame 2 asks for the screenshot,
    /// the frame that brings it answers.
    fn image_step(&mut self, app: &mut TracetiumApp, shot: Option<&egui::ColorImage>, ppp: f32) {
        let Some((id, pending)) = self.server.pending.take() else {
            return;
        };
        let mut job = match pending {
            crate::server::Pending::Image(job) => job,
            crate::server::Pending::Dfm(doc) => {
                // Q-151: the DFM check answers when its worker is done (the window keeps drawing meanwhile)
                app.dfm_poll_now();
                if app.dfm_run.is_some() {
                    self.server.pending = Some((id, crate::server::Pending::Dfm(doc)));
                    return;
                }
                let res = crate::session::dfm_check_finish(app, &doc);
                let v = self.server.finish("dfm_check", res, None);
                self.write(&crate::proto::result(&id, v));
                return;
            }
            crate::server::Pending::Power(job) => {
                if crate::power::running(app, &job, std::time::Duration::ZERO) {
                    self.server.pending = Some((id, crate::server::Pending::Power(job)));
                    return;
                }
                let res = crate::power::finish(app, &job);
                let v = self.server.finish(job.tool, res, None);
                self.write(&crate::proto::result(&id, v));
                return;
            }
        };
        job.frames += 1;
        let done = match (job.frames, shot) {
            (1, _) => {
                crate::session::image_zoom(app, &job);
                None
            }
            (2, _) => {
                self.want_frame = true;
                None
            }
            (_, Some(frame)) => Some(crate::session::image_finish(app, &job, frame, ppp)),
            (n, None) if n > IMAGE_FRAMES => Some(Err(crate::session::ToolError::new(
                "not_available",
                "The window delivered no frame (is it minimised or hidden?)",
            ))),
            _ => None,
        };
        match done {
            None => self.server.pending = Some((id, crate::server::Pending::Image(job))),
            Some(r) => {
                let (res, png) = match r {
                    Ok((okv, png)) => (Ok(okv), Some(png)),
                    Err(e) => (Err(e), None),
                };
                let v = self.server.finish("get_image", res, png.as_deref());
                self.write(&crate::proto::result(&id, v));
            }
        }
    }

    /// [`Pump::frame`] with the frame the window delivered (`shot`, `ppp` pixels per point).
    pub fn frame_with(
        &mut self,
        app: &mut TracetiumApp,
        shot: Option<&egui::ColorImage>,
        ppp: f32,
    ) -> usize {
        let n = self.answer(app, shot, ppp);
        // Q-363: while a picture waits the window draws no bar, notice or toast over the canvas
        app.capture_canvas = matches!(
            self.server.pending,
            Some((_, crate::server::Pending::Image(_)))
        );
        n
    }

    fn answer(
        &mut self,
        app: &mut TracetiumApp,
        shot: Option<&egui::ColorImage>,
        ppp: f32,
    ) -> usize {
        if self.server.pending.is_some() {
            self.image_step(app, shot, ppp);
            // requests wait behind the picture: answers keep the order of the requests
            return 0;
        }
        let mut n = 0;
        while n < MAX_PER_FRAME && self.server.pending.is_none() {
            match self.rx.try_recv() {
                Ok(Input::Line(line)) => {
                    n += 1;
                    if let Some(resp) = self.server.handle(app, &line) {
                        self.write(&resp);
                    }
                }
                Ok(Input::Closed) | Err(TryRecvError::Disconnected) => {
                    self.disconnected = true;
                    break;
                }
                Err(TryRecvError::Empty) => break,
            }
        }
        n
    }
}

/// Split `input` into lines (longer than [`crate::proto::MAX_LINE`] + 1 KiB: cut, the parser answers with an error)
/// and send them; `wake` runs after every line.
pub fn read_lines(mut input: impl BufRead, tx: Sender<Input>, wake: impl Fn()) {
    let cap = crate::proto::MAX_LINE + 1024;
    let mut buf = Vec::new();
    loop {
        buf.clear();
        let mut too_long = false;
        // read one line without ever holding more than `cap` bytes
        let end = loop {
            let chunk = match input.fill_buf() {
                Ok(c) => c,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => break true,
            };
            if chunk.is_empty() {
                break true;
            }
            let (take, done) = match chunk.iter().position(|b| *b == b'\n') {
                Some(i) => (i + 1, true),
                None => (chunk.len(), false),
            };
            if buf.len() < cap {
                let room = cap - buf.len();
                buf.extend_from_slice(&chunk[..take.min(room)]);
            } else {
                too_long = true;
            }
            input.consume(take);
            if done {
                break false;
            }
        };
        if !buf.is_empty() || too_long {
            let line = String::from_utf8_lossy(&buf).into_owned();
            if tx.send(Input::Line(line)).is_err() {
                return;
            }
            wake();
        }
        if end {
            let _ = tx.send(Input::Closed);
            wake();
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_are_split_and_the_end_is_reported() {
        let (tx, rx) = channel();
        let woke = std::sync::atomic::AtomicUsize::new(0);
        read_lines(&b"one\r\ntwo\n\nlast"[..], tx, || {
            woke.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        });
        let mut lines = Vec::new();
        let mut closed = false;
        while let Ok(i) = rx.try_recv() {
            match i {
                Input::Line(l) => lines.push(l),
                Input::Closed => closed = true,
            }
        }
        assert_eq!(lines, ["one\r\n", "two\n", "\n", "last"]);
        assert!(closed);
        assert_eq!(woke.load(std::sync::atomic::Ordering::Relaxed), 5);
    }

    #[test]
    fn an_endless_line_is_cut_not_buffered() {
        let (tx, rx) = channel();
        let big = vec![b'x'; crate::proto::MAX_LINE + 5000];
        let mut data = big.clone();
        data.extend_from_slice(b"\nnext\n");
        read_lines(&data[..], tx, || {});
        let Ok(Input::Line(first)) = rx.try_recv() else {
            panic!("no line")
        };
        assert!(first.len() <= crate::proto::MAX_LINE + 1024);
        assert!(first.len() > crate::proto::MAX_LINE);
        assert!(matches!(rx.try_recv(), Ok(Input::Line(l)) if l == "next\n"));
    }
}
