use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex, OnceLock};

struct Job {
    func: *const dyn Fn(usize),
    len: usize,
    next: AtomicUsize,
    remaining: AtomicUsize,
}

// SAFETY: `Job` is only accessed while the submitting thread is blocked in `scope_for_each` waiting for `remaining == 0`.
unsafe impl Sync for Job {}

struct PoolState {
    generation: u64,
    job: *const Job,
}

// SAFETY: Access to `PoolState::job` is synchronized by `Pool::lock` and `Job::remaining`.
unsafe impl Send for PoolState {}

struct WorkerPool {
    lock: Mutex<PoolState>,
    wake: Condvar,
    done_lock: Mutex<()>,
    done: Condvar,
    worker_count: usize,
}

impl WorkerPool {
    fn new() -> Self {
        let total = std::thread::available_parallelism().map_or(1, |n| n.get()).clamp(1, 8);
        let worker_count = total.saturating_sub(1);
        Self {
            lock: Mutex::new(PoolState { generation: 0, job: std::ptr::null() }),
            wake: Condvar::new(),
            done_lock: Mutex::new(()),
            done: Condvar::new(),
            worker_count,
        }
    }

    fn spawn_workers(&'static self) {
        for idx in 0..self.worker_count {
            let _ = std::thread::Builder::new()
                .name(format!("apus-tile-{idx}"))
                .stack_size(256 * 1024)
                .spawn(move || self.worker_loop());
        }
    }

    fn worker_loop(&'static self) {
        let mut seen_gen = 0u64;
        loop {
            let job_ptr = {
                let mut state = self.lock.lock().expect("pool lock");
                while state.generation == seen_gen {
                    state = self.wake.wait(state).expect("pool wait");
                }
                seen_gen = state.generation;
                state.job
            };
            if job_ptr.is_null() {
                continue;
            }
            // SAFETY: `job_ptr` remains valid until `remaining` reaches 0 and `done.notify_one()` fires.
            let job = unsafe { &*job_ptr };
            run_stealing(job);
            if job.remaining.fetch_sub(1, Ordering::AcqRel) == 1 {
                let _guard = self.done_lock.lock().expect("pool done lock");
                self.done.notify_one();
            }
        }
    }
}

#[inline]
fn run_stealing(job: &Job) {
    // SAFETY: `job.func` is a live `Sync` closure reference for the duration of `scope_for_each`.
    let func = unsafe { &*job.func };
    loop {
        let idx = job.next.fetch_add(1, Ordering::Relaxed);
        if idx >= job.len {
            break;
        }
        func(idx);
    }
}

static POOL: OnceLock<WorkerPool> = OnceLock::new();
static SUBMIT_LOCK: Mutex<()> = Mutex::new(());

fn pool() -> &'static WorkerPool {
    POOL.get_or_init(WorkerPool::new)
}

static WORKERS_SPAWNED: OnceLock<()> = OnceLock::new();

/// Runs `f(chunk_index, chunk)` in parallel across disjoint mutable chunks using a persistent worker pool
/// with dynamic work stealing and zero per-frame thread creation.
pub fn parallel_chunks_mut<T: Send, F: Fn(usize, &mut [T]) + Sync>(data: &mut [T], chunk_len: usize, f: F) {
    if chunk_len == 0 || data.is_empty() {
        return;
    }
    let count = data.len().div_ceil(chunk_len);
    let p = pool();
    if p.worker_count == 0 || count <= 1 {
        for (idx, chunk) in data.chunks_mut(chunk_len).enumerate() {
            f(idx, chunk);
        }
        return;
    }
    WORKERS_SPAWNED.get_or_init(|| p.spawn_workers());

    let _serial = SUBMIT_LOCK.lock().expect("pool submit lock");
    let base_ptr = data.as_mut_ptr() as usize;
    let total_len = data.len();

    let runner = |idx: usize| {
        let start = idx * chunk_len;
        let len = chunk_len.min(total_len - start);
        // SAFETY: Each `idx` is claimed at most once via `AtomicUsize::fetch_add(1)`, so `[start..start+len]`
        // is disjoint from every other worker's slice and strictly inside `data`.
        let slice = unsafe { std::slice::from_raw_parts_mut((base_ptr as *mut T).add(start), len) };
        f(idx, slice);
    };

    let dyn_ref: &(dyn Fn(usize) + Sync) = &runner;
    // SAFETY: Erasing lifetime to `*const dyn Fn(usize)` is sound because this function blocks until
    // `job.remaining == 0` (every worker finished accessing `job` and `runner`) before returning.
    let func_ptr: *const dyn Fn(usize) =
        unsafe { std::mem::transmute::<&(dyn Fn(usize) + Sync), *const dyn Fn(usize)>(dyn_ref) };

    let job =
        Job { func: func_ptr, len: count, next: AtomicUsize::new(0), remaining: AtomicUsize::new(p.worker_count) };

    {
        let mut state = p.lock.lock().expect("pool lock");
        state.job = &job;
        state.generation = state.generation.wrapping_add(1);
        p.wake.notify_all();
    }

    run_stealing(&job);

    if job.remaining.load(Ordering::Acquire) != 0 {
        let mut guard = p.done_lock.lock().expect("pool done lock");
        while job.remaining.load(Ordering::Acquire) != 0 {
            guard = p.done.wait(guard).expect("pool done wait");
        }
    }

    let mut state = p.lock.lock().expect("pool lock");
    state.job = std::ptr::null();
}
