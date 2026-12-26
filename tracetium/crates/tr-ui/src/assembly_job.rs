//! An export of a multi-board assembly that runs on a worker thread: its progress and Cancel in the tab, its result in
//! Messages and as a toast. Assembly › Export STEP ([`crate::assembly_step`]) and Assembly › Assembly BOM
//! ([`crate::assembly_bom`]) use it.
//!
//! Licence: MIT OR Apache-2.0.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::{Arc, Mutex};

use crate::assembly_step::StepDone;
use crate::toast::{Toast, ToastAction, ToastKind};

/// The end of a message about an export the user stopped.
pub(crate) const CANCELLED: &str = "cancelled, no file written";

/// What an export leaves in the window.
pub struct Done {
    /// Lines for the Messages panel, the result first.
    pub messages: Vec<String>,
    pub toast: Toast,
    /// The STEP export, for [`crate::step_live`].
    pub(crate) step: Option<StepDone>,
}

/// A running export of one assembly tab. Dropped with its tab, it stops.
pub struct ExportJob {
    what: &'static str,
    rx: Receiver<Done>,
    cancel: Arc<AtomicBool>,
    /// What the worker does now (`reading MB2`).
    progress: Arc<Mutex<String>>,
    /// Started by a save ([`crate::step_live`]).
    live: bool,
}

impl ExportJob {
    /// Starts `work` on a worker thread. It gets the flag that Cancel sets, and a function that shows its progress.
    pub(crate) fn start(
        what: &'static str,
        live: bool,
        work: impl FnOnce(&Arc<AtomicBool>, &dyn Fn(String)) -> Done + Send + 'static,
    ) -> ExportJob {
        let (tx, rx) = std::sync::mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let progress = Arc::new(Mutex::new(String::from("reading boards")));
        let (c, p) = (cancel.clone(), progress.clone());
        std::thread::spawn(move || {
            let say = |t: String| {
                if let Ok(mut p) = p.lock() {
                    *p = t;
                }
            };
            let _ = tx.send(work(&c, &say));
        });
        ExportJob {
            what,
            rx,
            cancel,
            progress,
            live,
        }
    }

    /// The text beside the spinner in the tab.
    pub fn progress(&self) -> String {
        let p = self.progress.lock().map(|p| p.clone()).unwrap_or_default();
        format!("Exporting {}: {p}…", self.what)
    }

    /// Whether a save started it, not a command.
    pub(crate) fn live(&self) -> bool {
        self.live
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    /// The result, once.
    fn poll(&self) -> Option<Done> {
        match self.rx.try_recv() {
            Ok(d) => Some(d),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Done {
                messages: vec![format!(
                    "[Error] {} export stopped unexpectedly, no file written",
                    self.what
                )],
                toast: Toast::new(
                    format!("Assembly {}: nothing written", self.what),
                    ToastKind::Error,
                )
                .with_action("Show", ToastAction::ShowMessages),
                step: None,
            }),
        }
    }
}

impl Drop for ExportJob {
    fn drop(&mut self) {
        self.cancel();
    }
}

impl crate::TracetiumApp {
    /// Takes the results of finished exports (every frame); asks for a new frame while one runs.
    pub(crate) fn assembly_export_poll(&mut self, ctx: &egui::Context) {
        let mut done = vec![];
        for d in self.assembly_docs.values_mut() {
            let Some(job) = &d.export_job else { continue };
            match job.poll() {
                Some(r) => {
                    done.push((d.path.clone(), r, job.live));
                    d.export_job = None;
                }
                None => ctx.request_repaint_after(std::time::Duration::from_millis(100)),
            }
        }
        for (path, r, live) in done {
            if live {
                let step = r.step.unwrap_or_else(|| StepDone {
                    messages: r.messages,
                    ..Default::default()
                });
                self.live_step_done(&path, "Assembly", step);
                continue;
            }
            if let Some(step) = &r.step {
                self.step_live.new_notes(&path, &step.messages);
            }
            self.toast = Some(r.toast);
            self.messages.extend(r.messages);
        }
    }
}
