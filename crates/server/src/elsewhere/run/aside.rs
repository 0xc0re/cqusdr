//! What takes longer than the sound can wait, one after the other on a thread of its own:
//! searches, and connecting and hanging up, which are written down on the disk.

use super::stage::Stage;
use crate::{
    elsewhere::{
        Events, Tuning,
        list::Place,
        registry::{Registry, Seat},
    },
    limits::Who,
};
use cq_dsp::lineup::{Answer, Job, Searcher};
use std::{
    io,
    sync::{Arc, mpsc},
    thread,
};
use tokio::runtime::Handle;

/// `place` and `visit` only come back with the answer, to tell whose it is.
pub enum Task {
    Search { place: u64, job: Job, ours: Vec<f32>, theirs: Vec<f32> },
    Connect { place: u64, visit: u32, site: Place, tuning: Tuning, events: Events },
    LetGo(Seat),
}

pub enum Done {
    Searched { place: u64, job: Job, answer: Answer },
    Connected { place: u64, visit: u32, seat: Seat },
}

/// Goes when it is dropped, after what it is at.
pub struct Aside {
    tasks: mpsc::Sender<Task>,
    done: mpsc::Receiver<Done>,
}

impl Aside {
    pub fn start(registry: Arc<Registry>, runtime: Handle, stage: Arc<Stage>, by: Who) -> io::Result<Self> {
        let (tasks, to_do) = mpsc::channel();
        let (tell, done) = mpsc::channel();
        thread::Builder::new().name("elsewhere-aside".into()).spawn(move || {
            let mut searcher = Searcher::new();
            for task in to_do {
                // What was asked for before the end must not connect after it.
                if stage.is_over() {
                    continue;
                }
                let done = match task {
                    Task::Search { place, job, ours, theirs } => {
                        let answer = searcher.search(&job, &ours, &theirs);
                        Done::Searched { place, job, answer }
                    }
                    Task::Connect { place, visit, site, tuning, events } => {
                        Done::Connected { place, visit, seat: registry.connect(&runtime, &site, tuning, by, events) }
                    }
                    Task::LetGo(seat) => {
                        drop(seat);
                        continue;
                    }
                };
                // If nobody is there any more, this hangs up.
                let _ = tell.send(done);
            }
        })?;
        Ok(Self { tasks, done })
    }

    pub fn give(&self, task: Task) {
        let _ = self.tasks.send(task);
    }

    /// What is done by now. The error means that it crashed.
    pub fn take(&self) -> Result<Option<Done>, Crashed> {
        match self.done.try_recv() {
            Ok(done) => Ok(Some(done)),
            Err(mpsc::TryRecvError::Empty) => Ok(None),
            Err(mpsc::TryRecvError::Disconnected) => Err(Crashed),
        }
    }
}

pub struct Crashed;
