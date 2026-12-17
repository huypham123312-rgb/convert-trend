use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use tokio::sync::{Notify, OwnedSemaphorePermit, Semaphore};
use vertex_core::CancelToken;

const MAX_WAITING: usize = 32;

struct Signal {
    token: CancelToken,
    wake: Notify,
}

impl Signal {
    fn cancel(&self) {
        self.token.cancel();
        self.wake.notify_one();
    }
}

#[derive(Default)]
struct JobList {
    closing: bool,
    active: HashMap<String, Arc<Signal>>,
}

pub(crate) struct Jobs {
    list: Mutex<JobList>,
    slots: Arc<Semaphore>,
    capacity: usize,
    drained: Notify,
}

pub(crate) enum Shutdown {
    Ready,
    Wait,
    InProgress,
}

impl Jobs {
    pub(crate) fn new(workers: usize) -> Self {
        Self {
            list: Mutex::default(),
            slots: Arc::new(Semaphore::new(workers)),
            capacity: workers + MAX_WAITING,
            drained: Notify::new(),
        }
    }

    pub(crate) fn register(self: &Arc<Self>, id: &str) -> Result<JobGuard, &'static str> {
        let mut list = self.list.lock().unwrap_or_else(|p| p.into_inner());
        if list.closing {
            return Err("Convert Trend is shutting down");
        }
        if list.active.len() >= self.capacity {
            return Err(
                "Hàng đợi đã đầy. Vui lòng thử lại / Conversion queue is full. Try again shortly",
            );
        }
        if list.active.contains_key(id) {
            return Err("Duplicate conversion job ID");
        }
        let signal = Arc::new(Signal {
            token: CancelToken::new(),
            wake: Notify::new(),
        });
        list.active.insert(id.to_owned(), signal.clone());
        crate::drag_detector::begin_job();
        Ok(JobGuard {
            id: id.into(),
            jobs: self.clone(),
            signal,
        })
    }

    pub(crate) fn cancel(&self, id: &str) -> bool {
        let list = self.list.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(signal) = list.active.get(id) {
            signal.cancel();
            true
        } else {
            false
        }
    }

    pub(crate) fn shutdown(&self) -> Shutdown {
        let mut list = self.list.lock().unwrap_or_else(|p| p.into_inner());
        let already_closing = std::mem::replace(&mut list.closing, true);
        if list.active.is_empty() {
            return Shutdown::Ready;
        }
        if already_closing {
            return Shutdown::InProgress;
        }
        for signal in list.active.values() {
            signal.cancel();
        }
        Shutdown::Wait
    }

    pub(crate) async fn wait_for_shutdown(&self) {
        self.drained.notified().await;
    }
}

pub(crate) struct JobGuard {
    id: String,
    jobs: Arc<Jobs>,
    signal: Arc<Signal>,
}

impl JobGuard {
    pub(crate) fn token(&self) -> &CancelToken {
        &self.signal.token
    }

    pub(crate) async fn acquire(&self) -> Option<OwnedSemaphorePermit> {
        tokio::select! {
            biased;
            _ = self.signal.wake.notified() => None,
            permit = self.jobs.slots.clone().acquire_owned() => permit.ok(),
        }
    }
}

impl Drop for JobGuard {
    fn drop(&mut self) {
        let mut list = self.jobs.list.lock().unwrap_or_else(|p| p.into_inner());
        self.signal.cancel();
        list.active.remove(&self.id);
        crate::drag_detector::finish_job();
        if list.closing && list.active.is_empty() {
            self.jobs.drained.notify_one();
        }
    }
}
