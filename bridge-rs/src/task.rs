//! Small concurrency helpers replacing `concurrent.futures` and
//! `threading.Event` from run.py.
use std::{
    panic::{catch_unwind, AssertUnwindSafe},
    sync::{Arc, Condvar, Mutex},
    time::{Duration, Instant},
};

/// `threading.Event` used to cancel a preview or a catalog clip.
#[derive(Clone, Default)]
pub struct Cancel(Arc<(Mutex<bool>, Condvar)>);

impl Cancel {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn set(&self) {
        let (lock, cond) = &*self.0;
        *lock.lock().unwrap() = true;
        cond.notify_all();
    }
    pub fn is_set(&self) -> bool {
        *self.0.0.lock().unwrap()
    }
    /// True as soon as it is set; false after TIMEOUT.
    pub fn wait(&self, timeout: Duration) -> bool {
        let (lock, cond) = &*self.0;
        let guard = lock.lock().unwrap();
        *cond.wait_timeout_while(guard, timeout, |set| !*set).unwrap().0
    }
}

enum Slot<T> {
    Pending,
    Done(Option<T>),
}

/// The result of a background job (a `Future`). A panic becomes `None`.
pub struct Task<T>(Arc<(Mutex<Slot<Option<T>>>, Condvar)>);

impl<T> Clone for Task<T> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<T: Send + 'static> Task<T> {
    fn pending() -> Self {
        Self(Arc::new((Mutex::new(Slot::Pending), Condvar::new())))
    }

    fn complete(&self, value: Option<T>) {
        let (lock, cond) = &*self.0;
        *lock.lock().unwrap() = Slot::Done(Some(value));
        cond.notify_all();
    }

    pub fn done(&self) -> bool {
        matches!(*self.0.0.lock().unwrap(), Slot::Done(_))
    }

    /// Waits up to TIMEOUT (forever with None). True when finished.
    pub fn wait(&self, timeout: Option<Duration>) -> bool {
        let (lock, cond) = &*self.0;
        let mut guard = lock.lock().unwrap();
        let limit = timeout.map(|t| Instant::now() + t);
        loop {
            if matches!(*guard, Slot::Done(_)) {
                return true;
            }
            match limit {
                None => guard = cond.wait(guard).unwrap(),
                Some(limit) => {
                    let now = Instant::now();
                    if now >= limit {
                        return false;
                    }
                    guard = cond.wait_timeout(guard, limit - now).unwrap().0;
                }
            }
        }
    }

    /// Runs F on a finished result without taking it (None while pending).
    pub fn with<R>(&self, f: impl FnOnce(Option<&mut T>) -> R) -> Option<R> {
        match &mut *self.0.0.lock().unwrap() {
            Slot::Done(Some(value)) => Some(f(value.as_mut())),
            Slot::Done(None) => Some(f(None)),
            Slot::Pending => None,
        }
    }

    /// Takes a finished result: Some(None) when the job panicked or was taken.
    pub fn take(&self) -> Option<Option<T>> {
        match &mut *self.0.0.lock().unwrap() {
            Slot::Done(value) => Some(value.take().flatten()),
            Slot::Pending => None,
        }
    }
}

/// Runs F on a new thread.
pub fn spawn<T: Send + 'static>(name: &str, f: impl FnOnce() -> T + Send + 'static) -> Task<T> {
    let task = Task::pending();
    let out = task.clone();
    let result = std::thread::Builder::new().name(name.into()).spawn(move || {
        let value = catch_unwind(AssertUnwindSafe(f)).ok();
        out.complete(value);
    });
    if result.is_err() {
        task.complete(None);
    }
    task
}

type Job = Box<dyn FnOnce() + Send>;

struct SerialInner {
    name: String,
    queue: std::collections::VecDeque<Job>,
    running: bool,
    closed: bool,
    thread: Option<std::thread::JoinHandle<()>>,
}

/// Lazy single-worker executor: spawns on demand and exits after 3 s idle so
/// thread stacks, TLS, and allocator heaps are freed when not in use.
pub struct Serial {
    shared: Arc<(Mutex<SerialInner>, Condvar)>,
}

impl Serial {
    pub fn new(name: &str) -> Self {
        Self {
            shared: Arc::new((
                Mutex::new(SerialInner {
                    name: name.to_string(),
                    queue: std::collections::VecDeque::new(),
                    running: false,
                    closed: false,
                    thread: None,
                }),
                Condvar::new(),
            )),
        }
    }

    pub fn submit<T: Send + 'static>(&self, f: impl FnOnce() -> T + Send + 'static) -> Task<T> {
        let task = Task::pending();
        let out = task.clone();
        let job: Job = Box::new(move || {
            let value = catch_unwind(AssertUnwindSafe(f)).ok();
            out.complete(value);
        });
        let (lock, cond) = &*self.shared;
        let mut inner = lock.lock().unwrap();
        if inner.closed {
            drop(inner);
            task.complete(None);
            return task;
        }
        inner.queue.push_back(job);
        if !inner.running {
            let prev = inner.thread.take();
            let shared2 = self.shared.clone();
            let name = inner.name.clone();
            inner.running = true;
            drop(inner);
            if let Some(h) = prev {
                let _ = h.join();
            }
            let handle = std::thread::Builder::new()
                .name(name)
                .spawn(move || {
                    let (lock, cond) = &*shared2;
                    loop {
                        let job = {
                            let mut g = lock.lock().unwrap();
                            if g.queue.is_empty() && !g.closed {
                                let (g2, _) = cond.wait_timeout(g, Duration::from_secs(3)).unwrap();
                                g = g2;
                            }
                            match g.queue.pop_front() {
                                Some(j) => j,
                                None => {
                                    g.running = false;
                                    break;
                                }
                            }
                        };
                        job();
                    }
                })
                .ok();
            let mut g = lock.lock().unwrap();
            if g.running {
                g.thread = handle;
            }
        } else {
            cond.notify_one();
        }
        task
    }

    /// `shutdown(wait=True)`.
    pub fn shutdown(&mut self) {
        let (lock, cond) = &*self.shared;
        let thread = {
            let mut inner = lock.lock().unwrap();
            inner.closed = true;
            cond.notify_all();
            inner.thread.take()
        };
        if let Some(thread) = thread {
            let _ = thread.join();
        }
    }
}

impl Drop for Serial {
    fn drop(&mut self) {
        self.shutdown();
    }
}
