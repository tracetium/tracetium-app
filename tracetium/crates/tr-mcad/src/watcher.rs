//! Content-addressed file watcher with partial-write retry (`Q-237-p1-5`, `Q-237-p2-6`).
//!
//! - `(mtime_ns, len)` is only a cheap stat gate: when all watched files have
//!   unchanged `(mtime_ns, len)`, [`ProjectWatcher::poll`] returns `Ok(None)`
//!   without reading or hashing file contents.
//! - Content SHA-256 is the change key: if a file's `(mtime_ns, len)` changes
//!   (e.g. `git checkout` or re-saving identical bytes) but the content SHA-256
//!   is identical, the watcher updates its cached stat and returns `Ok(None)`.
//! - Default poll interval: 500 ms; partial writes during save / `git pull`
//!   retry 5 × 50 ms (`WatcherConfig::default()`).
//! - Retry exhaustion (`Q-237-p2-6`): if all 5 retries fail to parse, the
//!   watcher keeps the last good snapshot and SHA-256, records one
//!   [`McadWarning`] (`McadWarningKind::ParseRetryExhausted`), returns
//!   `Ok(None)`, and retries on the next poll.

use crate::diff::McadDiff;
use crate::snapshot::{McadSnapshot, McadWarning, McadWarningKind};
use crate::source::{
    file_sha256, file_stat, verify_file_states, FileState, McadError, ProjectSource,
};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Duration;

/// Poll and retry parameters of [`ProjectWatcher`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WatcherConfig {
    /// Recommended poll interval (default 500 ms).
    pub poll_interval: Duration,
    /// Number of parse attempts on a partial write (default 5).
    pub max_retries: usize,
    /// Delay between partial-write retries (default 50 ms).
    pub retry_delay: Duration,
}

impl Default for WatcherConfig {
    fn default() -> Self {
        WatcherConfig {
            poll_interval: Duration::from_millis(500),
            max_retries: 5,
            retry_delay: Duration::from_millis(50),
        }
    }
}

/// Emitted when [`ProjectWatcher::poll`] detects a content change that parsed cleanly.
#[derive(Clone, Debug)]
pub struct WatchEvent {
    pub snapshot: McadSnapshot,
    pub diff: McadDiff,
}

/// Content-addressed watcher over a [`ProjectSource`] and its resolved 3D model files.
pub struct ProjectWatcher {
    source: ProjectSource,
    config: WatcherConfig,
    files: BTreeMap<PathBuf, FileState>,
    last_good: McadSnapshot,
    pending_warnings: Vec<McadWarning>,
    /// Content SHA-256 map of the most recent retry-exhausted state (`tracetium#18-r1-1`),
    /// so repeated polls while a file stays broken in the same state warn only once.
    exhausted_for: Option<BTreeMap<PathBuf, Option<String>>>,
}

impl ProjectWatcher {
    /// Initialise a watcher by loading the initial snapshot from `source`.
    pub fn new(source: ProjectSource) -> Result<Self, McadError> {
        Self::with_config(source, WatcherConfig::default())
    }

    /// Initialise a watcher with custom [`WatcherConfig`].
    pub fn with_config(source: ProjectSource, config: WatcherConfig) -> Result<Self, McadError> {
        let attempts = config.max_retries.max(1);
        let mut last_err = None;
        for attempt in 0..attempts {
            match source.load_with_states() {
                Ok((snapshot, files, _)) if verify_file_states(&files) => {
                    return Ok(ProjectWatcher {
                        source,
                        config,
                        files,
                        last_good: snapshot,
                        pending_warnings: Vec::new(),
                        exhausted_for: None,
                    });
                }
                Ok(_) => {
                    last_err = Some(McadError::Format {
                        path: PathBuf::from("<watched-files>"),
                        message: "concurrent write detected during initial load".to_string(),
                    });
                }
                Err(e) => last_err = Some(e),
            }
            if attempt + 1 < attempts && !config.retry_delay.is_zero() {
                std::thread::sleep(config.retry_delay);
            }
        }
        Err(last_err.unwrap_or_else(|| McadError::Format {
            path: PathBuf::from("<watched-files>"),
            message: "initial load failed".to_string(),
        }))
    }

    pub fn config(&self) -> WatcherConfig {
        self.config
    }

    /// The most recent valid snapshot (preserved across retry-exhausted polls).
    pub fn snapshot(&self) -> &McadSnapshot {
        &self.last_good
    }

    /// Warnings accumulated since the last successful refresh (e.g. `ParseRetryExhausted`).
    pub fn warnings(&self) -> &[McadWarning] {
        &self.pending_warnings
    }

    /// Paths currently in the watch set (project files, board files, `.PcbLib`s, and external 3D models).
    pub fn watched_paths(&self) -> Vec<PathBuf> {
        self.files.keys().cloned().collect()
    }

    /// Force the cached `(mtime_ns, len)` stat gate to invalidate so the next [`Self::poll`]
    /// re-hashes file contents even if the filesystem timestamp granularity did not advance.
    pub fn invalidate_stat_gate(&mut self) {
        for state in self.files.values_mut() {
            state.stat = None;
        }
    }

    /// Poll all watched files once:
    /// 1. Cheap `(mtime_ns, len)` stat gate: if no file's stat changed, returns `Ok(None)`.
    /// 2. Content SHA-256 gate: if stats changed (e.g. touch/checkout/re-save) but every
    ///    watched file's SHA-256 is identical, updates cached stats and returns `Ok(None)`.
    /// 3. Otherwise re-parses with up to `config.max_retries` (5 × 50 ms), verifying that no
    ///    watched file changed while being parsed (`tracetium#18-r1-2`). If all retries fail
    ///    (`Q-237-p2-6`, `tracetium#18-r1-1`, `tracetium#18-r1-5`), keeps `last_good`, emits
    ///    at most one `McadWarningKind::ParseRetryExhausted` warning per distinct broken state,
    ///    and returns `Ok(None)` so the next poll will retry.
    pub fn poll(&mut self) -> Result<Option<WatchEvent>, McadError> {
        let mut any_stat_changed = false;
        let mut pre_pass_io_err: Option<McadError> = None;
        let mut current_stats = BTreeMap::new();
        for (path, prev) in &self.files {
            match file_stat(path) {
                Ok(st) => {
                    if st != prev.stat {
                        any_stat_changed = true;
                    }
                    current_stats.insert(path.clone(), st);
                }
                Err(e) => {
                    // Sharing violation or transient I/O error during save (`tracetium#18-r1-5`):
                    // enter the retry loop instead of failing immediately.
                    any_stat_changed = true;
                    pre_pass_io_err = Some(e);
                    break;
                }
            }
        }
        if !any_stat_changed {
            return Ok(None);
        }

        // Stat gate tripped: compute content SHA-256 for watched files unless the stat
        // check already hit a transient I/O error (`tracetium#18-r1-5`).
        let mut any_sha_changed = pre_pass_io_err.is_some();
        let mut current_shas = BTreeMap::new();
        if pre_pass_io_err.is_none() {
            for (path, prev) in &self.files {
                match file_sha256(path) {
                    Ok(sha) => {
                        if sha != prev.sha256 {
                            any_sha_changed = true;
                        }
                        current_shas.insert(path.clone(), sha);
                    }
                    Err(e) => {
                        any_sha_changed = true;
                        pre_pass_io_err = Some(e);
                        break;
                    }
                }
            }
        }

        if !any_sha_changed {
            // Identical content after checkout / re-save: update cached stat, clear any
            // prior retry-exhaustion warnings if content returned to `last_good`
            // (`tracetium#18-r1-7`), and return Ok(None).
            for (path, st) in current_stats {
                if let Some(entry) = self.files.get_mut(&path) {
                    entry.stat = st;
                }
            }
            self.clear_exhausted_warnings();
            return Ok(None);
        }

        // Content SHA-256 changed (or transient I/O error): attempt to parse with
        // partial-write retries (5 x 50 ms).
        let attempts = self.config.max_retries.max(1);
        let mut last_err: Option<McadError> = pre_pass_io_err;
        for attempt in 0..attempts {
            match self.source.load_with_states() {
                Ok((mut next_snapshot, next_files, _)) => {
                    // Verify that no watched file changed on disk while the parse was running
                    // (`tracetium#18-r1-2`). If a concurrent save landed mid-parse, treat as
                    // a partial write and retry so the watcher never stores a mismatched state.
                    if !verify_file_states(&next_files) {
                        last_err = Some(McadError::Format {
                            path: PathBuf::from("<watched-files>"),
                            message: "file changed on disk during parse".to_string(),
                        });
                        if attempt + 1 < attempts && !self.config.retry_delay.is_zero() {
                            std::thread::sleep(self.config.retry_delay);
                        }
                        continue;
                    }
                    self.files = next_files;
                    self.exhausted_for = None;
                    if next_snapshot.content_sha256 == self.last_good.content_sha256 {
                        // Broken file was restored to the exact last good bytes (`tracetium#18-r1-7`):
                        // clear stale ParseRetryExhausted warnings from both `pending_warnings`
                        // and `last_good.warnings`.
                        self.clear_exhausted_warnings();
                        return Ok(None);
                    }
                    self.last_good
                        .warnings
                        .retain(|w| w.kind != McadWarningKind::ParseRetryExhausted);
                    if !self.pending_warnings.is_empty() {
                        next_snapshot.warnings.append(&mut self.pending_warnings);
                    }
                    let diff = McadDiff::between(&self.last_good, &next_snapshot);
                    self.last_good = next_snapshot.clone();
                    return Ok(Some(WatchEvent {
                        snapshot: next_snapshot,
                        diff,
                    }));
                }
                Err(e) => {
                    last_err = Some(e);
                    if attempt + 1 < attempts && !self.config.retry_delay.is_zero() {
                        std::thread::sleep(self.config.retry_delay);
                    }
                }
            }
        }

        // All 5 retries exhausted (`Q-237-p2-6`, `tracetium#18-r1-1`): keep `last_good`
        // snapshot + sha256, leave `self.files` untouched so the next poll retries,
        // and warn only when the broken SHA set changed (never growing `warnings`
        // without bound across repeated polls of the same broken file).
        let broken_shas = self.capture_current_shas(current_shas);
        if self.exhausted_for.as_ref() != Some(&broken_shas) {
            self.exhausted_for = Some(broken_shas);
            let err_msg = last_err
                .map(|e| e.to_string())
                .unwrap_or_else(|| "parse failed".to_string());
            let warning = McadWarning {
                kind: McadWarningKind::ParseRetryExhausted,
                board_id: None,
                designator: None,
                path: None,
                message: format!(
                    "partial write or parse error after {attempts} retries ({} ms each): {err_msg}; keeping last good snapshot ({})",
                    self.config.retry_delay.as_millis(),
                    self.last_good.content_sha256
                ),
            };
            self.pending_warnings
                .retain(|w| w.kind != McadWarningKind::ParseRetryExhausted);
            self.pending_warnings.push(warning.clone());
            self.last_good
                .warnings
                .retain(|w| w.kind != McadWarningKind::ParseRetryExhausted);
            self.last_good.warnings.push(warning);
        }
        Ok(None)
    }

    fn clear_exhausted_warnings(&mut self) {
        self.exhausted_for = None;
        self.pending_warnings
            .retain(|w| w.kind != McadWarningKind::ParseRetryExhausted);
        self.last_good
            .warnings
            .retain(|w| w.kind != McadWarningKind::ParseRetryExhausted);
    }

    fn capture_current_shas(
        &self,
        fallback: BTreeMap<PathBuf, Option<String>>,
    ) -> BTreeMap<PathBuf, Option<String>> {
        let mut map = BTreeMap::new();
        for path in self.files.keys() {
            let sha = file_sha256(path)
                .ok()
                .flatten()
                .or_else(|| fallback.get(path).cloned().flatten());
            map.insert(path.clone(), sha);
        }
        map
    }
}
