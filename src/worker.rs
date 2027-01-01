use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, Sender, unbounded};
use eframe::egui;

use crate::hash::{self, Algorithm, ComputeError};

pub struct Job {
    pub id: u64,
    pub generation: u64,
    pub path: PathBuf,
    pub algs: Vec<Algorithm>,
    pub cancel: Arc<AtomicBool>,
}

pub enum Event {
    Progress {
        id: u64,
        generation: u64,
        bytes: u64,
    },
    Done {
        id: u64,
        generation: u64,
        hashes: BTreeMap<Algorithm, String>,
        elapsed: Duration,
    },
    Failed {
        id: u64,
        generation: u64,
        message: String,
    },
    Cancelled {
        id: u64,
        generation: u64,
    },
}

pub struct Pool {
    job_tx: Sender<Job>,
    pub events: Receiver<Event>,
}

impl Pool {
    pub fn new(ctx: egui::Context) -> Self {
        let (job_tx, job_rx) = unbounded::<Job>();
        let (event_tx, events) = unbounded::<Event>();
        let workers = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(1)
            .clamp(1, 16);
        for _ in 0..workers {
            let job_rx = job_rx.clone();
            let event_tx = event_tx.clone();
            let ctx = ctx.clone();
            std::thread::spawn(move || worker_loop(job_rx, event_tx, ctx));
        }
        Self { job_tx, events }
    }

    pub fn submit(&self, job: Job) {
        let _ = self.job_tx.send(job);
    }
}

fn worker_loop(job_rx: Receiver<Job>, event_tx: Sender<Event>, ctx: egui::Context) {
    while let Ok(job) = job_rx.recv() {
        let started = Instant::now();
        let mut last_bytes = 0u64;
        let mut last_sent = Instant::now();
        let result = hash::compute_file(&job.path, &job.algs, &job.cancel, |bytes| {
            if bytes - last_bytes >= 2 * 1024 * 1024
                || last_sent.elapsed() >= Duration::from_millis(50)
            {
                last_bytes = bytes;
                last_sent = Instant::now();
                let _ = event_tx.send(Event::Progress {
                    id: job.id,
                    generation: job.generation,
                    bytes,
                });
                ctx.request_repaint();
            }
        });
        let event = match result {
            Ok(hashes) => Event::Done {
                id: job.id,
                generation: job.generation,
                hashes,
                elapsed: started.elapsed(),
            },
            Err(ComputeError::Cancelled) => Event::Cancelled {
                id: job.id,
                generation: job.generation,
            },
            Err(ComputeError::Io(message)) => Event::Failed {
                id: job.id,
                generation: job.generation,
                message,
            },
        };
        let _ = event_tx.send(event);
        ctx.request_repaint();
    }
}
