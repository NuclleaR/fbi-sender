//! What the UI sees of a running send, whichever worker runs it (FBI or FTP).

use crate::scan::GameFile;
use crate::server::Progress;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone, PartialEq)]
pub enum Phase {
    Starting,
    Connecting,
    Sending,
    /// The file with this name already exists on the target; waiting for `Job::answer`.
    Asking(String),
    Done,
    Failed(String),
    Cancelled,
}

impl Phase {
    pub fn is_finished(&self) -> bool {
        matches!(self, Phase::Done | Phase::Failed(_) | Phase::Cancelled)
    }
}

/// Answer to `Phase::Asking`. The "…All" choices apply to the rest of the batch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    Overwrite,
    Skip,
    OverwriteAll,
    SkipAll,
}

/// Shared handle: the UI and the worker thread each hold a clone.
#[derive(Clone)]
pub struct Job {
    pub files: Vec<GameFile>,
    pub progress: Arc<Progress>,
    phase: Arc<Mutex<Phase>>,
    cancel: Arc<AtomicBool>,
    answer: Arc<Mutex<Option<Choice>>>,
}

impl Job {
    pub fn new(files: Vec<GameFile>) -> Job {
        Job {
            progress: Arc::new(Progress::new(files.len())),
            phase: Arc::new(Mutex::new(Phase::Starting)),
            cancel: Arc::new(AtomicBool::new(false)),
            answer: Arc::new(Mutex::new(None)),
            files,
        }
    }

    pub fn phase(&self) -> Phase {
        self.phase.lock().unwrap().clone()
    }

    pub fn set_phase(&self, p: Phase) {
        *self.phase.lock().unwrap() = p;
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::SeqCst);
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancel.load(Ordering::SeqCst)
    }

    pub fn answer(&self, c: Choice) {
        *self.answer.lock().unwrap() = Some(c);
    }

    pub fn take_answer(&self) -> Option<Choice> {
        self.answer.lock().unwrap().take()
    }
}

#[cfg(test)]
pub(crate) mod test_util {
    use super::*;
    use crate::config::temp_dir;
    use std::time::{Duration, Instant};

    pub fn game(name: &str, content: &[u8]) -> GameFile {
        let path = temp_dir("job").join(name);
        std::fs::write(&path, content).unwrap();
        GameFile {
            name: name.into(),
            path,
            size: content.len() as u64,
        }
    }

    /// Polls until `pred` holds for the phase or `limit` passes; returns the last phase.
    pub fn wait_for(job: &Job, limit: Duration, pred: impl Fn(&Phase) -> bool) -> Phase {
        let start = Instant::now();
        while start.elapsed() < limit {
            let p = job.phase();
            if pred(&p) {
                return p;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        job.phase()
    }

    pub fn wait_finished(job: &Job, limit: Duration) -> Phase {
        wait_for(job, limit, Phase::is_finished)
    }
}
