//! The queue with real worker processes.
mod common;
use common::*;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use ots_core::jobs::{Job, Jobs, Setup, State};
use ots_core::worker::Request;
use serde_json::json;

fn start(b: &Bench) -> (Jobs, Receiver<Job>) {
    let (sender, receiver) = channel();
    let sender = std::sync::Mutex::new(sender);
    let jobs = Jobs::new(Setup {
        worker: PathBuf::from(env!("CARGO_BIN_EXE_ots-worker")),
        journal: b.dir.join("journal"),
        on_change: Box::new(move |job| {
            let _ = sender.lock().unwrap().send(job.clone());
        }),
    });
    (jobs, receiver)
}

fn request(tool: &str, inputs: &[PathBuf], values: serde_json::Value) -> Request {
    Request { tool: tool.into(), inputs: inputs.to_vec(), text: String::new(), values: serde_json::from_value(values).unwrap() }
}

fn wait(receiver: &Receiver<Job>, mut until: impl FnMut(&Job) -> bool) -> Job {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let job = receiver.recv_timeout(deadline - Instant::now()).expect("the job never got there");
        if until(&job) {
            return job;
        }
    }
}

fn slow_video(b: &Bench) -> PathBuf {
    b.make("mp4", "-f lavfi -i testsrc2=s=1920x1080:r=60:d=60 -preset ultrafast -crf 40")
}

fn leftovers(b: &Bench) -> usize {
    std::fs::read_dir(&b.dir).unwrap().filter(|e| e.as_ref().unwrap().file_name().to_string_lossy().starts_with("~ots-")).count()
}

#[test]
fn one_job_per_file_and_failures_stay_separate() {
    let b = Bench::new();
    let good = b.video();
    let bad = b.dir.join("bad.mp4");
    std::fs::write(&bad, "nope").unwrap();
    let (jobs, changes) = start(&b);
    let added = jobs.add(request("rotate-video", &[good, bad], json!({})), &b.folders()).unwrap();
    assert_eq!(added.len(), 2);
    for _ in 0..2 {
        wait(&changes, |job| job.state.is_finished());
    }
    let list = jobs.list();
    assert!(matches!(&list[0].state, State::Done { outcome } if outcome.files[0].exists()));
    assert!(matches!(&list[1].state, State::Failed { error } if error.message.contains("damaged")));
    jobs.clear_finished();
    assert!(jobs.list().is_empty());
}

#[test]
fn cancelling_stops_the_work_and_cleans_up() {
    let b = Bench::new();
    let input = slow_video(&b);
    let (jobs, changes) = start(&b);
    let id = jobs.add(request("convert-video", std::slice::from_ref(&input), json!({"format": "webm"})), &b.folders()).unwrap()[0].id;
    wait(&changes, |job| matches!(job.state, State::Running { progress } if progress > 0.0));
    assert_eq!(leftovers(&b), 1);
    jobs.cancel(id);
    assert!(matches!(jobs.list()[0].state, State::Cancelled));
    let deadline = Instant::now() + Duration::from_secs(5);
    while leftovers(&b) > 0 {
        assert!(Instant::now() < deadline, "the unfinished file is still there");
        std::thread::sleep(Duration::from_millis(20));
    }
    // FFmpeg is really gone, or this would be denied.
    std::fs::remove_file(input).unwrap();
}

#[test]
fn closing_the_app_leaves_nothing_behind() {
    let b = Bench::new();
    let input = slow_video(&b);
    let (jobs, changes) = start(&b);
    let work = request("convert-video", &[input.clone(), input.clone(), input], json!({"format": "webm"}));
    jobs.add(work, &b.folders()).unwrap();
    wait(&changes, |job| matches!(job.state, State::Running { progress } if progress > 0.0));
    jobs.shut_down();
    assert_eq!(leftovers(&b), 0);
}

#[test]
fn a_crash_of_the_app_is_cleaned_up_at_the_next_start() {
    let b = Bench::new();
    let temp = b.dir.join("~ots-1-1.mp4");
    let precious = b.dir.join("holiday.mp4");
    std::fs::write(&temp, "half").unwrap();
    std::fs::write(&precious, "x").unwrap();
    std::fs::write(b.dir.join("journal"), format!("{}\n{}", temp.display(), precious.display())).unwrap();
    let _jobs = start(&b);
    assert!(!temp.exists() && precious.exists());
}

#[test]
fn a_crashed_worker_is_only_a_failed_job() {
    let b = Bench::new();
    let (sender, changes) = channel();
    let sender = std::sync::Mutex::new(sender);
    // A program that exits right away, like a worker that crashed.
    let jobs = Jobs::new(Setup {
        worker: "C:\\Windows\\System32\\hostname.exe".into(),
        journal: b.dir.join("journal"),
        on_change: Box::new(move |job| {
            let _ = sender.lock().unwrap().send(job.clone());
        }),
    });
    jobs.add(request("uuid", &[], json!({})), &b.folders()).unwrap();
    let job = wait(&changes, |job| job.state.is_finished());
    assert!(matches!(job.state, State::Failed { error } if error.message.contains("stopped unexpectedly")));
}
