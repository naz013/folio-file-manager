//! The operations queue: copies, moves and deletes run here in the background, one at a
//! time per drive, with progress, pause and cancel.
//!
//! Each job runs on its drive's worker thread inside [`ops::progress::scope`], so the file
//! copying reports bytes and notices pause and cancel without the operation functions
//! knowing about the queue. Every change to a job is sent to the window that started it
//! as a `queue-update` event.

use serde::Serialize;
use serde_json::Value;
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};

use crate::ops::progress::Progress;

pub const UPDATE: &str = "queue-update";

/// Finished jobs kept for the UI to show; older ones are forgotten.
const KEEP_FINISHED: usize = 30;

/// How often progress, speed and time left are sent while jobs run.
const TICK: Duration = Duration::from_millis(250);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Copy,
    Move,
    Trash,
    /// A file or folder made by a tool: a PDF merged or made smaller, a picture edited, a
    /// zip made or unpacked.
    Edit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Queued,
    Running,
    Paused,
    Done,
    Failed,
    Cancelled,
}

impl State {
    fn is_finished(self) -> bool {
        matches!(self, Self::Done | Self::Failed | Self::Cancelled)
    }
}

/// What the UI is told about a job.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JobView {
    id: u64,
    kind: Kind,
    label: String,
    state: State,
    bytes_done: u64,
    bytes_total: u64,
    items_done: u64,
    items_total: u64,
    /// Bytes per second, smoothed.
    speed: f64,
    eta_secs: Option<u64>,
    error: Option<String>,
    /// What the operation returned (`Copied` / `Moved` for the UI) once it is done.
    result: Option<Value>,
}

/// What a job does. It reports through the progress it is given and returns what the UI
/// should be told, or why it failed.
pub type Work = Box<dyn FnOnce(&Progress) -> Result<Value, String> + Send>;

struct Job {
    id: u64,
    kind: Kind,
    label: String,
    /// Window that started it, which is the only one told about it.
    window: String,
    progress: Arc<Progress>,
    work: Mutex<Option<Work>>,
    live: Mutex<Live>,
}

struct Live {
    state: State,
    speed: f64,
    last_bytes: u64,
    last_at: Instant,
    error: Option<String>,
    result: Option<Value>,
}

/// Jobs for one drive, run in order by one worker thread.
#[derive(Default)]
struct Lane {
    waiting: Mutex<LaneState>,
}

#[derive(Default)]
struct LaneState {
    queue: VecDeque<Arc<Job>>,
    worker_running: bool,
}

/// Receives a [`JobView`] whenever a job's state or progress changes.
trait Sink: Send + Sync + 'static {
    fn emit(&self, window: &str, view: JobView);
}

struct TauriSink(AppHandle);

impl Sink for TauriSink {
    fn emit(&self, window: &str, view: JobView) {
        let _ = self.0.emit_to(window, UPDATE, view);
    }
}

pub struct Queue {
    jobs: Mutex<Vec<Arc<Job>>>,
    lanes: Mutex<HashMap<String, Arc<Lane>>>,
    next_id: AtomicU64,
    sink: Arc<dyn Sink>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Queue {
    /// Creates the queue and starts the thread that reports running jobs' progress.
    pub fn start(app: &AppHandle) -> Arc<Self> {
        let queue = Self::with_sink(Arc::new(TauriSink(app.clone())));
        let weak = Arc::downgrade(&queue);
        std::thread::spawn(move || {
            while let Some(queue) = weak.upgrade() {
                std::thread::sleep(TICK);
                queue.tick();
            }
        });
        queue
    }

    fn with_sink(sink: Arc<dyn Sink>) -> Arc<Self> {
        Arc::new(Self {
            jobs: Mutex::default(),
            lanes: Mutex::default(),
            next_id: AtomicU64::new(1),
            sink,
        })
    }

    /// Adds a job to the lane of `lane` (a drive), to run after the ones before it.
    /// Returns its id.
    pub fn submit(
        self: &Arc<Self>,
        window: &str,
        kind: Kind,
        label: String,
        lane: &str,
        work: Work,
    ) -> u64 {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let job = Arc::new(Job {
            id,
            kind,
            label,
            window: window.to_owned(),
            progress: Arc::new(Progress::default()),
            work: Mutex::new(Some(work)),
            live: Mutex::new(Live {
                state: State::Queued,
                speed: 0.0,
                last_bytes: 0,
                last_at: Instant::now(),
                error: None,
                result: None,
            }),
        });
        {
            let mut jobs = lock(&self.jobs);
            jobs.push(Arc::clone(&job));
            // Old finished jobs go, never ones still waiting or running.
            let finished = jobs
                .iter()
                .filter(|j| lock(&j.live).state.is_finished())
                .count();
            let mut drop_first = finished.saturating_sub(KEEP_FINISHED);
            jobs.retain(|j| {
                if drop_first > 0 && lock(&j.live).state.is_finished() {
                    drop_first -= 1;
                    false
                } else {
                    true
                }
            });
        }
        emit(&*self.sink, &job);
        let lane = Arc::clone(lock(&self.lanes).entry(lane.to_owned()).or_default());
        let spawn = {
            let mut state = lock(&lane.waiting);
            state.queue.push_back(job);
            !std::mem::replace(&mut state.worker_running, true)
        };
        if spawn {
            let sink = Arc::clone(&self.sink);
            std::thread::spawn(move || work_through(&lane, &*sink));
        }
        id
    }

    fn find(&self, id: u64) -> Option<Arc<Job>> {
        lock(&self.jobs).iter().find(|j| j.id == id).cloned()
    }

    /// Pauses a running job; it waits at its next file or chunk.
    pub fn pause(&self, id: u64) {
        if let Some(job) = self.find(id) {
            let mut live = lock(&job.live);
            if live.state == State::Running {
                job.progress.pause(true);
                live.state = State::Paused;
                drop(live);
                emit(&*self.sink, &job);
            }
        }
    }

    pub fn resume(&self, id: u64) {
        if let Some(job) = self.find(id) {
            let mut live = lock(&job.live);
            if live.state == State::Paused {
                job.progress.pause(false);
                live.state = State::Running;
                live.last_at = Instant::now();
                live.last_bytes = job.progress.bytes();
                drop(live);
                emit(&*self.sink, &job);
            }
        }
    }

    /// Whether `window` has jobs that are waiting, running or paused.
    pub fn has_active(&self, window: &str) -> bool {
        lock(&self.jobs)
            .iter()
            .any(|j| j.window == window && !lock(&j.live).state.is_finished())
    }

    /// Whether a copy or move is waiting, running or paused, in any window. The folders
    /// such a job is filling are named like unfinished copies, so nothing may be called a
    /// leftover while one is.
    pub fn copy_running(&self) -> bool {
        lock(&self.jobs).iter().any(|j| {
            matches!(j.kind, Kind::Copy | Kind::Move | Kind::Edit)
                && !lock(&j.live).state.is_finished()
        })
    }

    /// Whether any job at all is waiting, running or paused.
    pub fn is_busy(&self) -> bool {
        lock(&self.jobs)
            .iter()
            .any(|j| !lock(&j.live).state.is_finished())
    }

    /// Cancels a job. One still waiting never starts; a running one stops at its next
    /// file or chunk. The item it was copying is removed; items it had finished stay.
    pub fn cancel(&self, id: u64) {
        let Some(job) = self.find(id) else { return };
        let mut live = lock(&job.live);
        match live.state {
            State::Queued => {
                job.progress.cancel();
                live.state = State::Cancelled;
                live.error = Some("Cancelled".into());
                drop(live);
                emit(&*self.sink, &job);
            }
            State::Running | State::Paused => job.progress.cancel(),
            _ => {}
        }
    }

    /// Forgets a finished job.
    pub fn dismiss(&self, id: u64) {
        lock(&self.jobs).retain(|j| j.id != id || !lock(&j.live).state.is_finished());
    }

    /// Every job, oldest first.
    pub fn list(&self) -> Vec<JobView> {
        lock(&self.jobs).iter().map(|j| view(j)).collect()
    }

    /// Updates speed and time left of running jobs and tells their windows.
    fn tick(&self) {
        let running: Vec<Arc<Job>> = lock(&self.jobs)
            .iter()
            .filter(|j| lock(&j.live).state == State::Running)
            .cloned()
            .collect();
        for job in running {
            {
                let mut live = lock(&job.live);
                if live.state != State::Running {
                    continue;
                }
                let now = Instant::now();
                let secs = now.duration_since(live.last_at).as_secs_f64();
                let bytes = job.progress.bytes();
                if secs > 0.0 {
                    #[expect(clippy::cast_precision_loss, reason = "a speed estimate")]
                    let instant = bytes.saturating_sub(live.last_bytes) as f64 / secs;
                    // Smoothed, so the numbers shown don't jump about.
                    live.speed = if live.speed > 0.0 {
                        live.speed * 0.7 + instant * 0.3
                    } else {
                        instant
                    };
                }
                live.last_at = now;
                live.last_bytes = bytes;
            }
            emit(&*self.sink, &job);
        }
    }
}

/// Runs the jobs of a lane one after another until none are left.
fn work_through(lane: &Lane, sink: &dyn Sink) {
    loop {
        let job = {
            let mut state = lock(&lane.waiting);
            let Some(job) = state.queue.pop_front() else {
                state.worker_running = false;
                return;
            };
            job
        };
        run(&job, sink);
    }
}

fn run(job: &Arc<Job>, sink: &dyn Sink) {
    {
        let mut live = lock(&job.live);
        // Cancelled while it waited.
        if live.state != State::Queued {
            return;
        }
        live.state = State::Running;
        live.last_at = Instant::now();
    }
    emit(sink, job);
    let Some(work) = lock(&job.work).take() else {
        return;
    };
    // A panic in the work fails this job, not the drive's whole lane.
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        crate::ops::progress::scope(&job.progress, || work(&job.progress))
    }))
    .unwrap_or_else(|_| Err("Folio ran into an unexpected error".to_owned()));
    {
        let mut live = lock(&job.live);
        match outcome {
            Ok(value) => {
                live.state = State::Done;
                live.result = Some(value);
            }
            // Only the cancel itself is a cancel: a real error at the same moment is not.
            Err(message) if job.progress.is_cancelled() && message.starts_with("Cancelled") => {
                live.state = State::Cancelled;
                live.error = Some(message);
            }
            Err(message) => {
                live.state = State::Failed;
                live.error = Some(message);
            }
        }
        live.speed = 0.0;
    }
    emit(sink, job);
}

fn view(job: &Job) -> JobView {
    let live = lock(&job.live);
    let (done, total) = (job.progress.bytes(), job.progress.total_bytes());
    #[expect(
        clippy::cast_possible_truncation,
        reason = "whole seconds of an estimate"
    )]
    #[expect(clippy::cast_sign_loss, reason = "the speed is positive here")]
    #[expect(clippy::cast_precision_loss, reason = "an estimate")]
    let eta_secs = (live.state == State::Running && live.speed > 1.0 && total > done)
        .then(|| ((total - done) as f64 / live.speed) as u64);
    JobView {
        id: job.id,
        kind: job.kind,
        label: job.label.clone(),
        state: live.state,
        bytes_done: done,
        bytes_total: total,
        items_done: job.progress.items(),
        items_total: job.progress.total_items(),
        speed: live.speed,
        eta_secs,
        error: live.error.clone(),
        result: live.result.clone(),
    }
}

fn emit(sink: &dyn Sink, job: &Job) {
    sink.emit(&job.window, view(job));
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Condvar;
    use std::sync::atomic::{AtomicBool, AtomicUsize};

    const TIMEOUT: Duration = Duration::from_secs(5);

    #[derive(Default)]
    struct TestSink {
        events: Mutex<Vec<(String, JobView)>>,
        changed: Condvar,
    }

    impl Sink for TestSink {
        fn emit(&self, window: &str, view: JobView) {
            lock(&self.events).push((window.to_owned(), view));
            self.changed.notify_all();
        }
    }

    impl TestSink {
        fn wait_for(&self, id: u64, state: State) -> JobView {
            let deadline = Instant::now() + TIMEOUT;
            let mut events = lock(&self.events);
            loop {
                if let Some((_, view)) = events
                    .iter()
                    .rev()
                    .find(|(_, v)| v.id == id && v.state == state)
                {
                    return view.clone();
                }
                let remaining = deadline.saturating_duration_since(Instant::now());
                assert!(
                    !remaining.is_zero(),
                    "timed out waiting for job {id} to reach {state:?}; saw {:?}",
                    events
                        .iter()
                        .filter(|(_, v)| v.id == id)
                        .map(|(_, v)| v.state)
                        .collect::<Vec<_>>()
                );
                let (guard, _) = self
                    .changed
                    .wait_timeout(events, remaining)
                    .unwrap_or_else(PoisonError::into_inner);
                events = guard;
            }
        }

        fn states_for(&self, id: u64) -> Vec<State> {
            lock(&self.events)
                .iter()
                .filter(|(_, v)| v.id == id)
                .map(|(_, v)| v.state)
                .collect()
        }

        fn windows_for(&self, id: u64) -> Vec<String> {
            lock(&self.events)
                .iter()
                .filter(|(_, v)| v.id == id)
                .map(|(w, _)| w.clone())
                .collect()
        }

        fn count_for(&self, id: u64) -> usize {
            lock(&self.events)
                .iter()
                .filter(|(_, v)| v.id == id)
                .count()
        }
    }

    #[derive(Default)]
    struct Gate {
        open: Mutex<bool>,
        changed: Condvar,
    }

    impl Gate {
        fn new() -> Arc<Self> {
            Arc::new(Self::default())
        }

        fn open(&self) {
            *lock(&self.open) = true;
            self.changed.notify_all();
        }

        fn wait(&self) {
            let deadline = Instant::now() + TIMEOUT;
            let mut open = lock(&self.open);
            while !*open {
                let remaining = deadline.saturating_duration_since(Instant::now());
                assert!(!remaining.is_zero(), "timed out waiting on gate");
                let (guard, _) = self
                    .changed
                    .wait_timeout(open, remaining)
                    .unwrap_or_else(PoisonError::into_inner);
                open = guard;
            }
        }
    }

    fn test_queue() -> (Arc<Queue>, Arc<TestSink>) {
        let sink = Arc::new(TestSink::default());
        let queue = Queue::with_sink(Arc::clone(&sink) as Arc<dyn Sink>);
        (queue, sink)
    }

    fn submit_blocking(
        queue: &Arc<Queue>,
        sink: &TestSink,
        window: &str,
        kind: Kind,
        lane: &str,
    ) -> (u64, Arc<Gate>) {
        let started = Gate::new();
        let release = Gate::new();
        let id = {
            let started = Arc::clone(&started);
            let release = Arc::clone(&release);
            queue.submit(
                window,
                kind,
                "blocking".into(),
                lane,
                Box::new(move |_| {
                    started.open();
                    release.wait();
                    Ok(Value::Null)
                }),
            )
        };
        started.wait();
        sink.wait_for(id, State::Running);
        (id, release)
    }

    #[test]
    fn only_done_failed_and_cancelled_are_finished() {
        assert!(State::Done.is_finished());
        assert!(State::Failed.is_finished());
        assert!(State::Cancelled.is_finished());
        assert!(!State::Queued.is_finished());
        assert!(!State::Running.is_finished());
        assert!(!State::Paused.is_finished());
    }

    #[test]
    fn same_lane_runs_strictly_sequentially() {
        let (queue, sink) = test_queue();
        let in_flight = Arc::new(AtomicUsize::new(0));
        let max_in_flight = Arc::new(AtomicUsize::new(0));
        let order = Arc::new(Mutex::new(Vec::new()));
        let first_started = Gate::new();
        let release_first = Gate::new();

        let id1 = {
            let in_flight = Arc::clone(&in_flight);
            let max_in_flight = Arc::clone(&max_in_flight);
            let order = Arc::clone(&order);
            let first_started = Arc::clone(&first_started);
            let release_first = Arc::clone(&release_first);
            queue.submit(
                "win-a",
                Kind::Copy,
                "first".into(),
                "C:",
                Box::new(move |_| {
                    let now = in_flight.fetch_add(1, Ordering::SeqCst) + 1;
                    max_in_flight.fetch_max(now, Ordering::SeqCst);
                    lock(&order).push("start-1");
                    first_started.open();
                    release_first.wait();
                    lock(&order).push("end-1");
                    in_flight.fetch_sub(1, Ordering::SeqCst);
                    Ok(Value::Null)
                }),
            )
        };

        first_started.wait();

        let id2 = {
            let in_flight = Arc::clone(&in_flight);
            let max_in_flight = Arc::clone(&max_in_flight);
            let order = Arc::clone(&order);
            queue.submit(
                "win-a",
                Kind::Copy,
                "second".into(),
                "C:",
                Box::new(move |_| {
                    let now = in_flight.fetch_add(1, Ordering::SeqCst) + 1;
                    max_in_flight.fetch_max(now, Ordering::SeqCst);
                    lock(&order).push("start-2");
                    lock(&order).push("end-2");
                    in_flight.fetch_sub(1, Ordering::SeqCst);
                    Ok(Value::Null)
                }),
            )
        };

        // Job 2 must still be Queued while job 1 holds the lane.
        assert_eq!(sink.states_for(id2), vec![State::Queued]);

        release_first.open();
        sink.wait_for(id1, State::Done);
        sink.wait_for(id2, State::Done);

        assert_eq!(max_in_flight.load(Ordering::SeqCst), 1);
        assert_eq!(*lock(&order), vec!["start-1", "end-1", "start-2", "end-2"]);
        assert_eq!(
            sink.states_for(id1),
            vec![State::Queued, State::Running, State::Done]
        );
        assert_eq!(
            sink.states_for(id2),
            vec![State::Queued, State::Running, State::Done]
        );
        assert!(sink.windows_for(id1).iter().all(|w| w == "win-a"));
    }

    #[test]
    fn different_lanes_run_concurrently() {
        let (queue, sink) = test_queue();
        // Each job signals arrival and waits for the other with TIMEOUT so a serialization
        // regression fails cleanly instead of hanging.
        let c_started = Gate::new();
        let d_started = Gate::new();

        let id1 = {
            let c_started = Arc::clone(&c_started);
            let d_started = Arc::clone(&d_started);
            queue.submit(
                "main",
                Kind::Copy,
                "drive-c".into(),
                "C:",
                Box::new(move |_| {
                    c_started.open();
                    d_started.wait();
                    Ok(Value::from("c"))
                }),
            )
        };

        let id2 = {
            let c_started = Arc::clone(&c_started);
            let d_started = Arc::clone(&d_started);
            queue.submit(
                "main",
                Kind::Copy,
                "drive-d".into(),
                "D:",
                Box::new(move |_| {
                    d_started.open();
                    c_started.wait();
                    Ok(Value::from("d"))
                }),
            )
        };

        let view1 = sink.wait_for(id1, State::Done);
        let view2 = sink.wait_for(id2, State::Done);
        assert_eq!(view1.result, Some(Value::from("c")));
        assert_eq!(view2.result, Some(Value::from("d")));
    }

    #[test]
    fn pause_and_resume_block_progress_and_transition_state() {
        let (queue, sink) = test_queue();
        let started = Gate::new();
        let enter_checkpoint = Gate::new();
        let finish = Gate::new();
        let passed_checkpoint = Arc::new(AtomicBool::new(false));

        let id = {
            let started = Arc::clone(&started);
            let enter_checkpoint = Arc::clone(&enter_checkpoint);
            let finish = Arc::clone(&finish);
            let passed = Arc::clone(&passed_checkpoint);
            queue.submit(
                "main",
                Kind::Copy,
                "pausable".into(),
                "C:",
                Box::new(move |_| {
                    started.open();
                    enter_checkpoint.wait();
                    crate::ops::progress::checkpoint().map_err(|e| e.to_string())?;
                    passed.store(true, Ordering::SeqCst);
                    finish.wait();
                    Ok(Value::Null)
                }),
            )
        };

        started.wait();
        sink.wait_for(id, State::Running);

        // Resuming a Running job is a no-op.
        queue.resume(id);
        assert_eq!(sink.states_for(id), vec![State::Queued, State::Running]);

        queue.pause(id);
        sink.wait_for(id, State::Paused);

        // Let the worker enter checkpoint() while paused; it must block there.
        enter_checkpoint.open();
        std::thread::sleep(Duration::from_millis(150));
        assert!(
            !passed_checkpoint.load(Ordering::SeqCst),
            "job advanced past checkpoint while paused"
        );

        queue.resume(id);
        finish.open();
        sink.wait_for(id, State::Done);
        assert!(passed_checkpoint.load(Ordering::SeqCst));
        assert_eq!(
            sink.states_for(id),
            vec![
                State::Queued,
                State::Running,
                State::Paused,
                State::Running,
                State::Done,
            ]
        );

        // Pausing a finished job is a no-op.
        let count_after_done = sink.count_for(id);
        queue.pause(id);
        assert_eq!(sink.count_for(id), count_after_done);
    }

    #[test]
    fn cancel_queued_job_never_starts() {
        let (queue, sink) = test_queue();
        let blocker_started = Gate::new();
        let release_blocker = Gate::new();
        let second_ran = Arc::new(AtomicBool::new(false));

        let id1 = {
            let blocker_started = Arc::clone(&blocker_started);
            let release_blocker = Arc::clone(&release_blocker);
            queue.submit(
                "main",
                Kind::Copy,
                "blocker".into(),
                "C:",
                Box::new(move |_| {
                    blocker_started.open();
                    release_blocker.wait();
                    Ok(Value::Null)
                }),
            )
        };
        blocker_started.wait();

        let id2 = {
            let second_ran = Arc::clone(&second_ran);
            queue.submit(
                "main",
                Kind::Copy,
                "queued".into(),
                "C:",
                Box::new(move |_| {
                    second_ran.store(true, Ordering::SeqCst);
                    Ok(Value::Null)
                }),
            )
        };

        // Pausing a Queued job is a no-op; cancelling it marks it Cancelled immediately.
        queue.pause(id2);
        queue.cancel(id2);
        let cancelled = sink.wait_for(id2, State::Cancelled);
        assert_eq!(cancelled.error.as_deref(), Some("Cancelled"));

        release_blocker.open();
        sink.wait_for(id1, State::Done);

        // Submit a sentinel on the same lane and wait for it so we know the lane drained id2.
        let id3 = queue.submit(
            "main",
            Kind::Copy,
            "sentinel".into(),
            "C:",
            Box::new(|_| Ok(Value::Null)),
        );
        sink.wait_for(id3, State::Done);

        assert!(!second_ran.load(Ordering::SeqCst));
        assert_eq!(sink.states_for(id2), vec![State::Queued, State::Cancelled]);
    }

    #[test]
    fn cancel_running_job_stops_at_checkpoint() {
        let (queue, sink) = test_queue();
        let started = Gate::new();
        let check_now = Gate::new();

        let id = {
            let started = Arc::clone(&started);
            let check_now = Arc::clone(&check_now);
            queue.submit(
                "main",
                Kind::Copy,
                "cancellable".into(),
                "C:",
                Box::new(move |_| {
                    started.open();
                    check_now.wait();
                    crate::ops::progress::checkpoint().map_err(|e| e.to_string())?;
                    Ok(Value::Null)
                }),
            )
        };

        started.wait();
        sink.wait_for(id, State::Running);
        queue.cancel(id);
        check_now.open();

        let view = sink.wait_for(id, State::Cancelled);
        assert_eq!(view.error.as_deref(), Some("Cancelled"));
        assert_eq!(
            sink.states_for(id),
            vec![State::Queued, State::Running, State::Cancelled]
        );
    }

    #[test]
    fn real_error_while_cancelled_still_reports_failed() {
        let (queue, sink) = test_queue();
        let started = Gate::new();
        let fail_now = Gate::new();

        let id = {
            let started = Arc::clone(&started);
            let fail_now = Arc::clone(&fail_now);
            queue.submit(
                "main",
                Kind::Copy,
                "real-error".into(),
                "C:",
                Box::new(move |_| {
                    started.open();
                    fail_now.wait();
                    Err("disk full".into())
                }),
            )
        };

        started.wait();
        sink.wait_for(id, State::Running);
        queue.cancel(id);
        fail_now.open();

        let view = sink.wait_for(id, State::Failed);
        assert_eq!(view.error.as_deref(), Some("disk full"));
    }

    #[test]
    fn cancel_paused_job_unblocks_and_cancels() {
        let (queue, sink) = test_queue();
        let started = Gate::new();
        let enter_checkpoint = Gate::new();

        let id = {
            let started = Arc::clone(&started);
            let enter_checkpoint = Arc::clone(&enter_checkpoint);
            queue.submit(
                "main",
                Kind::Move,
                "paused-then-cancelled".into(),
                "C:",
                Box::new(move |_| {
                    started.open();
                    enter_checkpoint.wait();
                    crate::ops::progress::checkpoint().map_err(|e| e.to_string())?;
                    Ok(Value::Null)
                }),
            )
        };

        started.wait();
        sink.wait_for(id, State::Running);
        queue.pause(id);
        sink.wait_for(id, State::Paused);
        enter_checkpoint.open();

        queue.cancel(id);
        let view = sink.wait_for(id, State::Cancelled);
        assert_eq!(view.error.as_deref(), Some("Cancelled"));
        assert_eq!(
            sink.states_for(id),
            vec![
                State::Queued,
                State::Running,
                State::Paused,
                State::Cancelled,
            ]
        );
    }

    #[test]
    fn panic_isolation_fails_job_without_stalling_lane() {
        let (queue, sink) = test_queue();

        let panicker = queue.submit(
            "main",
            Kind::Edit,
            "panicker".into(),
            "C:",
            Box::new(|_| panic!("simulated bug")),
        );

        let follow_up = queue.submit(
            "main",
            Kind::Edit,
            "follow-up".into(),
            "C:",
            Box::new(|progress| {
                // Thread-local progress scope must belong to this job, not the panicked one.
                progress.add_bytes(42);
                let current_bytes = crate::ops::progress::current()
                    .map(|p| p.bytes())
                    .unwrap_or_default();
                Ok(Value::from(current_bytes))
            }),
        );

        let failed = sink.wait_for(panicker, State::Failed);
        assert_eq!(
            failed.error.as_deref(),
            Some("Folio ran into an unexpected error")
        );

        let done = sink.wait_for(follow_up, State::Done);
        assert_eq!(done.result, Some(Value::from(42)));
    }

    #[test]
    fn eviction_keeps_active_jobs_and_drops_oldest_finished() {
        let (queue, sink) = test_queue();

        // Active Running job on lane "hold-1" with a Queued job behind it.
        let (running_id, release_running) =
            submit_blocking(&queue, &sink, "main", Kind::Copy, "hold-1");
        let queued_id = queue.submit(
            "main",
            Kind::Copy,
            "active-queued".into(),
            "hold-1",
            Box::new(|_| Ok(Value::Null)),
        );

        // Active Paused job on lane "hold-2".
        let (paused_id, release_paused) =
            submit_blocking(&queue, &sink, "main", Kind::Copy, "hold-2");
        queue.pause(paused_id);
        sink.wait_for(paused_id, State::Paused);

        // Complete KEEP_FINISHED + 10 jobs on a separate lane.
        let extra = 10;
        let mut finished_ids = Vec::with_capacity(KEEP_FINISHED + extra);
        for i in 0..(KEEP_FINISHED + extra) {
            let id = queue.submit(
                "main",
                Kind::Trash,
                format!("done-{i}"),
                "churn",
                Box::new(move |_| {
                    if i % 3 == 0 {
                        Err("failed".into())
                    } else {
                        Ok(Value::Null)
                    }
                }),
            );
            let target = if i % 3 == 0 {
                State::Failed
            } else {
                State::Done
            };
            sink.wait_for(id, target);
            finished_ids.push(id);
        }

        // One more submit triggers eviction against all KEEP_FINISHED + extra finished jobs.
        let trigger_id = queue.submit(
            "main",
            Kind::Trash,
            "trigger".into(),
            "churn",
            Box::new(|_| Ok(Value::Null)),
        );
        sink.wait_for(trigger_id, State::Done);

        let listed_ids: Vec<u64> = queue.list().into_iter().map(|v| v.id).collect();
        assert!(listed_ids.contains(&running_id), "running job was evicted");
        assert!(listed_ids.contains(&queued_id), "queued job was evicted");
        assert!(listed_ids.contains(&paused_id), "paused job was evicted");

        // The oldest `extra` finished jobs were evicted; the newest KEEP_FINISHED remain.
        for evicted in &finished_ids[..extra] {
            assert!(
                !listed_ids.contains(evicted),
                "expected old finished job {evicted} to be evicted"
            );
        }
        for kept in &finished_ids[extra..] {
            assert!(
                listed_ids.contains(kept),
                "expected recent finished job {kept} to be kept"
            );
        }

        release_running.open();
        release_paused.open();
        sink.wait_for(running_id, State::Done);
        sink.wait_for(queued_id, State::Done);
        sink.wait_for(paused_id, State::Done);
    }

    #[test]
    fn active_copy_and_busy_invariants_across_lifecycles() {
        let (queue, sink) = test_queue();
        assert!(!queue.has_active("w1"));
        assert!(!queue.copy_running());
        assert!(!queue.is_busy());

        // Trash job: busy and active for its window, but NOT copy_running.
        let (trash_id, release_trash) = submit_blocking(&queue, &sink, "w1", Kind::Trash, "lane-1");

        assert!(queue.has_active("w1"));
        assert!(!queue.has_active("w2"));
        assert!(queue.is_busy());
        assert!(!queue.copy_running());

        // Dismissing an active job does not remove it.
        queue.dismiss(trash_id);
        assert!(queue.list().iter().any(|v| v.id == trash_id));

        release_trash.open();
        sink.wait_for(trash_id, State::Done);
        assert!(!queue.has_active("w1"));
        assert!(!queue.is_busy());
        assert!(!queue.copy_running());

        // Dismissing a finished job removes it.
        queue.dismiss(trash_id);
        assert!(!queue.list().iter().any(|v| v.id == trash_id));

        // Copy, Move, and Edit each make copy_running() true across Queued, Running, and Paused,
        // and clear invariants across Done, Failed, and Cancelled.
        for kind in [Kind::Copy, Kind::Move, Kind::Edit] {
            let (blocker_id, release_blocker) =
                submit_blocking(&queue, &sink, "w1", Kind::Trash, "lane-2");
            assert!(!queue.copy_running());

            let started = Gate::new();
            let release = Gate::new();
            let id = {
                let started = Arc::clone(&started);
                let release = Arc::clone(&release);
                queue.submit(
                    "w2",
                    kind,
                    "op".into(),
                    "lane-2",
                    Box::new(move |_| {
                        started.open();
                        release.wait();
                        Ok(Value::Null)
                    }),
                )
            };
            // While still Queued behind the Trash blocker, copy_running() and has_active("w2") are true.
            assert!(queue.has_active("w2"));
            assert!(queue.copy_running());
            assert!(queue.is_busy());

            release_blocker.open();
            sink.wait_for(blocker_id, State::Done);

            started.wait();
            sink.wait_for(id, State::Running);
            assert!(queue.has_active("w2"));
            assert!(!queue.has_active("w1"));
            assert!(queue.copy_running());
            assert!(queue.is_busy());

            queue.pause(id);
            sink.wait_for(id, State::Paused);
            assert!(queue.has_active("w2"));
            assert!(queue.copy_running());
            assert!(queue.is_busy());

            queue.resume(id);
            release.open();
            sink.wait_for(id, State::Done);
            assert!(!queue.has_active("w2"));
            assert!(!queue.copy_running());
            assert!(!queue.is_busy());
        }
    }

    #[test]
    fn failed_and_cancelled_jobs_clear_active_copy_and_busy() {
        let (queue, sink) = test_queue();

        let failed_id = queue.submit(
            "w3",
            Kind::Copy,
            "fail".into(),
            "lane-3",
            Box::new(|_| Err("boom".into())),
        );
        sink.wait_for(failed_id, State::Failed);
        assert!(!queue.has_active("w3"));
        assert!(!queue.copy_running());
        assert!(!queue.is_busy());

        let (hold_id, release_hold) = submit_blocking(&queue, &sink, "w3", Kind::Trash, "lane-3");
        let cancelled_id = queue.submit(
            "w3",
            Kind::Move,
            "cancel".into(),
            "lane-3",
            Box::new(|_| Ok(Value::Null)),
        );
        assert!(queue.copy_running());
        queue.cancel(cancelled_id);
        sink.wait_for(cancelled_id, State::Cancelled);
        assert!(!queue.copy_running());
        assert!(queue.has_active("w3"));
        release_hold.open();
        sink.wait_for(hold_id, State::Done);
        assert!(!queue.has_active("w3"));
        assert!(!queue.is_busy());
    }

    #[test]
    fn tick_emits_progress_for_running_jobs_only() {
        let (queue, sink) = test_queue();
        let started = Gate::new();
        let release = Gate::new();

        let id = {
            let started = Arc::clone(&started);
            let release = Arc::clone(&release);
            queue.submit(
                "main",
                Kind::Copy,
                "progress".into(),
                "C:",
                Box::new(move |progress| {
                    progress.set_totals(1000, 1);
                    progress.add_bytes(250);
                    started.open();
                    release.wait();
                    Ok(Value::Null)
                }),
            )
        };

        started.wait();
        sink.wait_for(id, State::Running);

        let before = sink.count_for(id);
        queue.tick();
        assert_eq!(sink.count_for(id), before + 1);
        let latest = sink.wait_for(id, State::Running);
        assert_eq!(latest.bytes_done, 250);
        assert_eq!(latest.bytes_total, 1000);

        queue.pause(id);
        sink.wait_for(id, State::Paused);
        let while_paused = sink.count_for(id);
        queue.tick();
        assert_eq!(sink.count_for(id), while_paused);

        release.open();
        sink.wait_for(id, State::Done);
    }
}
