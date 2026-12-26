//! Shared AI job, cache and backend model.
//!
//! Shader effects run on the editor's existing wgpu 24 device. A future neural
//! sidecar is a separate process and is not linked here. This module does not
//! download weights and does not claim cross-process zero-copy.
//!
//! GPU buffer reuse lives next to the device in `vpaint-gpu`. What this module
//! owns is the CPU-side contract: cache keys, a byte-budget LRU, a cancellable
//! job thread, and stage timings.

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::surface::Surface;

/// Which implementation may run an effect. Only [`BackendKind::Shader`] shares
/// the app wgpu device. [`BackendKind::Sidecar`] is a hook, not a runtime.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BackendKind {
    Shader,
    Cpu,
    Sidecar,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BackendCaps {
    pub kind: BackendKind,
    pub shares_app_wgpu_device: bool,
    pub available: bool,
    pub note: &'static str,
}

pub const fn shader_backend() -> BackendCaps {
    BackendCaps {
        kind: BackendKind::Shader,
        shares_app_wgpu_device: true,
        available: true,
        note: "Anime4K and later shader effects use the eframe wgpu 24 device. No second Vulkan stack.",
    }
}

pub const fn cpu_backend() -> BackendCaps {
    BackendCaps {
        kind: BackendKind::Cpu,
        shares_app_wgpu_device: false,
        available: true,
        note: "CPU reference. Used when the device is missing or a shader dispatch fails.",
    }
}

/// Persistent external worker. Not constructed, not linked, not zero-copy.
pub const fn sidecar_hook() -> BackendCaps {
    BackendCaps {
        kind: BackendKind::Sidecar,
        shares_app_wgpu_device: false,
        available: false,
        note: "Future persistent sidecar. One raw ROI copy, not DMA-BUF and not ort/Burn/CubeCL in-process.",
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum JobPhase {
    Preview,
    Final,
}

/// Cache identity. A change to any field must miss.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CacheKey {
    pub effect: u64,
    pub document_rev: u64,
    pub layer_rev: u64,
    pub selection_rev: u64,
    pub params: u64,
    pub out_w: u32,
    pub out_h: u32,
    pub phase: JobPhase,
}

impl CacheKey {
    pub fn effect_id(name: &str) -> u64 {
        let mut hash = 0xcbf29ce484222325u64;
        for byte in name.as_bytes() {
            hash ^= u64::from(*byte);
            hash = hash.wrapping_mul(0x100000001B3);
        }
        hash
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AiPayload {
    Empty,
    Note(String),
    Surface(Surface),
}

#[derive(Debug)]
struct CacheEntry {
    payload: AiPayload,
    bytes: u64,
}

/// Bounded LRU of effect outputs. Evicts the oldest key until `budget` fits.
#[derive(Debug)]
pub struct EffectCache {
    budget: u64,
    bytes: u64,
    order: VecDeque<CacheKey>,
    entries: HashMap<CacheKey, CacheEntry>,
    hits: u64,
    misses: u64,
    evictions: u64,
    invalidations: u64,
}

impl EffectCache {
    pub fn new(budget: u64) -> Self {
        Self {
            budget,
            bytes: 0,
            order: VecDeque::new(),
            entries: HashMap::new(),
            hits: 0,
            misses: 0,
            evictions: 0,
            invalidations: 0,
        }
    }

    pub fn budget(&self) -> u64 {
        self.budget
    }

    pub fn bytes(&self) -> u64 {
        self.bytes
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn stats(&self) -> CacheStats {
        CacheStats {
            hits: self.hits,
            misses: self.misses,
            evictions: self.evictions,
            invalidations: self.invalidations,
            bytes: self.bytes,
            entries: self.entries.len(),
            budget: self.budget,
        }
    }

    pub fn get(&mut self, key: &CacheKey) -> Option<&AiPayload> {
        if !self.entries.contains_key(key) {
            self.misses += 1;
            return None;
        }
        self.hits += 1;
        self.order.retain(|item| item != key);
        self.order.push_back(*key);
        self.entries.get(key).map(|entry| &entry.payload)
    }

    pub fn insert(&mut self, key: CacheKey, payload: AiPayload, bytes: u64) {
        if let Some(old) = self.entries.remove(&key) {
            self.bytes = self.bytes.saturating_sub(old.bytes);
            self.order.retain(|item| *item != key);
        }
        if bytes > self.budget {
            self.evictions += 1;
            return;
        }
        self.entries.insert(
            key,
            CacheEntry {
                payload,
                bytes,
            },
        );
        self.order.push_back(key);
        self.bytes = self.bytes.saturating_add(bytes);
        self.evict_to_budget();
    }

    /// Drop every entry whose document or layer revision no longer matches.
    pub fn invalidate_revision(&mut self, document_rev: u64, layer_rev: Option<u64>) {
        let stale: Vec<CacheKey> = self
            .entries
            .keys()
            .copied()
            .filter(|key| {
                key.document_rev != document_rev
                    || layer_rev.is_some_and(|rev| key.layer_rev != rev)
            })
            .collect();
        let removed = stale.len() as u64;
        for key in stale {
            self.remove(&key);
        }
        self.invalidations = self.invalidations.saturating_add(removed);
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.order.clear();
        self.bytes = 0;
    }

    fn remove(&mut self, key: &CacheKey) {
        if let Some(old) = self.entries.remove(key) {
            self.bytes = self.bytes.saturating_sub(old.bytes);
            self.order.retain(|item| item != key);
            self.evictions += 1;
        }
    }

    fn evict_to_budget(&mut self) {
        while self.bytes > self.budget {
            let Some(oldest) = self.order.pop_front() else {
                break;
            };
            if let Some(old) = self.entries.remove(&oldest) {
                self.bytes = self.bytes.saturating_sub(old.bytes);
                self.evictions += 1;
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CacheStats {
    pub hits: u64,
    pub misses: u64,
    pub evictions: u64,
    /// Keys dropped by [`EffectCache::invalidate_revision`], not by the LRU.
    pub invalidations: u64,
    pub bytes: u64,
    pub entries: usize,
    pub budget: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StageSample {
    pub name: &'static str,
    pub micros: u128,
}

#[derive(Clone, Debug)]
pub struct StageClock {
    start: Instant,
    last: Instant,
    stages: Vec<StageSample>,
}

impl StageClock {
    pub fn start() -> Self {
        let now = Instant::now();
        Self {
            start: now,
            last: now,
            stages: Vec::new(),
        }
    }

    pub fn mark(&mut self, name: &'static str) {
        let now = Instant::now();
        self.stages.push(StageSample {
            name,
            micros: now.saturating_duration_since(self.last).as_micros(),
        });
        self.last = now;
    }

    pub fn finish(mut self) -> Vec<StageSample> {
        self.mark("total");
        let _ = self.start;
        self.stages
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct JobId(u64);

impl JobId {
    pub const fn get(self) -> u64 {
        self.0
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum JobState {
    Queued,
    Running { progress: u8 },
    Succeeded,
    Failed(String),
    Cancelled,
}

#[derive(Clone, Debug)]
pub struct JobRecord {
    pub id: JobId,
    pub effect: String,
    pub phase: JobPhase,
    pub state: JobState,
    pub stages: Vec<StageSample>,
}

enum WorkerMsg {
    Run {
        id: u64,
        cancel: Arc<AtomicBool>,
        progress: Arc<AtomicU8>,
        job: Box<dyn FnOnce(&AtomicBool, &AtomicU8) -> Result<AiPayload, String> + Send>,
    },
    Shutdown,
}

struct WorkerDone {
    id: u64,
    cancelled: bool,
    result: Result<AiPayload, String>,
    micros: u128,
}

/// Background CPU jobs. The wgpu device is not sent to this thread.
pub struct JobService {
    next_id: u64,
    tx: Sender<WorkerMsg>,
    events: Receiver<WorkerDone>,
    jobs: HashMap<u64, JobRecord>,
    payloads: HashMap<u64, AiPayload>,
    cancels: HashMap<u64, Arc<AtomicBool>>,
    preview_of: HashMap<String, u64>,
    worker: Option<JoinHandle<()>>,
}

impl JobService {
    pub fn new() -> Self {
        let (tx, rx) = mpsc::channel::<WorkerMsg>();
        let (done_tx, events) = mpsc::channel::<WorkerDone>();
        let worker = thread::Builder::new()
            .name("vpaint-ai-jobs".into())
            .spawn(move || worker_loop(rx, done_tx))
            .ok();
        Self {
            next_id: 1,
            tx,
            events,
            jobs: HashMap::new(),
            payloads: HashMap::new(),
            cancels: HashMap::new(),
            preview_of: HashMap::new(),
            worker,
        }
    }

    pub fn submit<F>(&mut self, effect: &str, phase: JobPhase, job: F) -> JobId
    where
        F: FnOnce(&AtomicBool, &AtomicU8) -> Result<AiPayload, String> + Send + 'static,
    {
        if phase == JobPhase::Preview {
            if let Some(previous) = self.preview_of.get(effect).copied() {
                self.cancel(JobId(previous));
            }
        }
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1).max(1);
        let cancel = Arc::new(AtomicBool::new(false));
        let progress = Arc::new(AtomicU8::new(0));
        self.jobs.insert(
            id,
            JobRecord {
                id: JobId(id),
                effect: effect.to_owned(),
                phase,
                state: JobState::Queued,
                stages: Vec::new(),
            },
        );
        self.cancels.insert(id, Arc::clone(&cancel));
        if phase == JobPhase::Preview {
            self.preview_of.insert(effect.to_owned(), id);
        }
        let _ = self.tx.send(WorkerMsg::Run {
            id,
            cancel,
            progress,
            job: Box::new(job),
        });
        JobId(id)
    }

    pub fn cancel(&mut self, id: JobId) {
        if let Some(flag) = self.cancels.get(&id.0) {
            flag.store(true, Ordering::Relaxed);
        }
        if let Some(record) = self.jobs.get_mut(&id.0) {
            if matches!(record.state, JobState::Queued | JobState::Running { .. }) {
                record.state = JobState::Cancelled;
            }
        }
    }

    pub fn poll(&mut self) {
        while let Ok(done) = self.events.try_recv() {
            let Some(record) = self.jobs.get_mut(&done.id) else {
                continue;
            };
            record.stages = vec![StageSample {
                name: "worker",
                micros: done.micros,
            }];
            if done.cancelled || matches!(record.state, JobState::Cancelled) {
                record.state = JobState::Cancelled;
                self.payloads.remove(&done.id);
            } else {
                match done.result {
                    Ok(payload) => {
                        record.state = JobState::Succeeded;
                        self.payloads.insert(done.id, payload);
                    }
                    Err(err) => record.state = JobState::Failed(err),
                }
            }
        }
    }

    pub fn record(&self, id: JobId) -> Option<&JobRecord> {
        self.jobs.get(&id.0)
    }

    pub fn take_payload(&mut self, id: JobId) -> Option<AiPayload> {
        self.payloads.remove(&id.0)
    }

    /// Record a shader/CPU apply that ran on the UI thread because it owns the
    /// wgpu device. This does not pretend the work was cross-process zero-copy.
    pub fn record_inline(
        &mut self,
        effect: &str,
        phase: JobPhase,
        stages: Vec<StageSample>,
        result: Result<(), String>,
    ) -> JobId {
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1).max(1);
        let state = match result {
            Ok(()) => JobState::Succeeded,
            Err(err) => JobState::Failed(err),
        };
        self.jobs.insert(
            id,
            JobRecord {
                id: JobId(id),
                effect: effect.to_owned(),
                phase,
                state,
                stages,
            },
        );
        JobId(id)
    }

    pub fn preview_id(&self, effect: &str) -> Option<JobId> {
        self.preview_of.get(effect).copied().map(JobId)
    }
}

impl Default for JobService {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for JobService {
    fn drop(&mut self) {
        for flag in self.cancels.values() {
            flag.store(true, Ordering::Relaxed);
        }
        let _ = self.tx.send(WorkerMsg::Shutdown);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn worker_loop(rx: Receiver<WorkerMsg>, done: Sender<WorkerDone>) {
    while let Ok(msg) = rx.recv() {
        match msg {
            WorkerMsg::Shutdown => break,
            WorkerMsg::Run {
                id,
                cancel,
                progress,
                job,
            } => {
                let started = Instant::now();
                if cancel.load(Ordering::Relaxed) {
                    let _ = done.send(WorkerDone {
                        id,
                        cancelled: true,
                        result: Err("cancelled".into()),
                        micros: 0,
                    });
                    continue;
                }
                progress.store(1, Ordering::Relaxed);
                let result = job(&cancel, &progress);
                let cancelled = cancel.load(Ordering::Relaxed);
                progress.store(100, Ordering::Relaxed);
                let _ = done.send(WorkerDone {
                    id,
                    cancelled,
                    result,
                    micros: started.elapsed().as_micros(),
                });
            }
        }
    }
}

/// Wait until a job leaves `Queued`/`Running`, or `timeout` elapses.
pub fn wait_job(service: &mut JobService, id: JobId, timeout: Duration) -> Option<JobState> {
    let start = Instant::now();
    loop {
        service.poll();
        if let Some(record) = service.record(id) {
            match &record.state {
                JobState::Queued | JobState::Running { .. } => {}
                other => return Some(other.clone()),
            }
        }
        if start.elapsed() > timeout {
            return service.record(id).map(|record| record.state.clone());
        }
        thread::sleep(Duration::from_millis(2));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::color::Rgba8;

    fn key(document_rev: u64, params: u64) -> CacheKey {
        CacheKey {
            effect: CacheKey::effect_id("ai-upscale"),
            document_rev,
            layer_rev: 1,
            selection_rev: params,
            params,
            out_w: 4,
            out_h: 4,
            phase: JobPhase::Preview,
        }
    }

    #[test]
    fn cache_hits_lru_budget_and_revision_invalidation() {
        let mut cache = EffectCache::new(24);
        let a = key(1, 2);
        let b = key(1, 4);
        cache.insert(a, AiPayload::Note("a".into()), 16);
        cache.insert(b, AiPayload::Note("b".into()), 16);
        assert_eq!(cache.len(), 1, "budget evicts the older 16-byte entry");
        assert!(cache.bytes() <= 24);
        assert!(cache.get(&a).is_none());
        assert!(matches!(cache.get(&b), Some(AiPayload::Note(_))));
        assert_eq!(cache.stats().hits, 1);
        cache.insert(a, AiPayload::Note("a2".into()), 8);
        cache.invalidate_revision(9, None);
        assert!(cache.is_empty());
        cache.insert(a, AiPayload::Note("huge".into()), 10_000);
        assert!(cache.is_empty(), "an entry larger than the budget is refused");
    }

    #[test]
    fn backends_do_not_invent_a_second_gpu_stack() {
        assert!(shader_backend().shares_app_wgpu_device);
        assert!(!cpu_backend().shares_app_wgpu_device);
        let sidecar = sidecar_hook();
        assert!(!sidecar.available);
        assert!(!sidecar.shares_app_wgpu_device);
        assert!(sidecar.note.contains("not DMA-BUF"));
    }

    #[test]
    fn preview_job_completes_and_cancel_drops_the_payload() {
        let mut jobs = JobService::new();
        let id = jobs.submit("ai-upscale", JobPhase::Preview, |cancel, progress| {
            progress.store(40, Ordering::Relaxed);
            if cancel.load(Ordering::Relaxed) {
                return Err("cancelled".into());
            }
            Ok(AiPayload::Surface(Surface::new(1, 1, Rgba8::BLACK)))
        });
        let state = wait_job(&mut jobs, id, Duration::from_secs(2)).expect("record");
        assert_eq!(state, JobState::Succeeded);
        assert!(matches!(
            jobs.take_payload(id),
            Some(AiPayload::Surface(_))
        ));

        let slow = jobs.submit("ai-upscale", JobPhase::Preview, |cancel, _| {
            while !cancel.load(Ordering::Relaxed) {
                thread::sleep(Duration::from_millis(5));
            }
            Ok(AiPayload::Note("should be dropped".into()))
        });
        jobs.cancel(slow);
        let state = wait_job(&mut jobs, slow, Duration::from_secs(2)).expect("cancel");
        assert_eq!(state, JobState::Cancelled);
        assert!(jobs.take_payload(slow).is_none());
    }

    #[test]
    fn inline_final_records_stages_without_a_worker_payload() {
        let mut jobs = JobService::new();
        let mut clock = StageClock::start();
        clock.mark("dispatch");
        let id = jobs.record_inline(
            "ai-upscale",
            JobPhase::Final,
            clock.finish(),
            Ok(()),
        );
        let record = jobs.record(id).unwrap();
        assert_eq!(record.phase, JobPhase::Final);
        assert_eq!(record.state, JobState::Succeeded);
        assert!(record.stages.iter().any(|stage| stage.name == "dispatch"));
    }
}
