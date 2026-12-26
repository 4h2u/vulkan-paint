//! CPU-side AI benchmark helpers.
//!
//! These numbers are wall-clock samples of the job/cache framework, not a
//! claim about the 780M shader. Warm up, then report median and p95. Do not
//! fail CI on a threshold: clocks move, and debug builds are not comparable.
//!
//! Release is the only profile worth quoting. GPU upscale timing lives in
//! `vpaint-ai-bench`, which calls into this report format.

use std::thread;
use std::time::{Duration, Instant};

use crate::ai_framework::{
    AiPayload, CacheKey, EffectCache, JobPhase, JobService, JobState, wait_job,
};

/// One measured row. Times are microseconds of the sampled operation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BenchRow {
    pub suite: String,
    pub case_name: String,
    pub width: u32,
    pub height: u32,
    pub factor: u32,
    pub variant: String,
    pub phase: String,
    pub samples: u32,
    pub median_us: u128,
    pub p95_us: u128,
    pub cpu_fallback: bool,
    pub parity_max_delta: Option<u8>,
    pub cache_hits: u64,
    pub cache_misses: u64,
    pub cache_evictions: u64,
    pub cache_invalidations: u64,
    pub pool_hits: u64,
    pub pool_misses: u64,
    pub pool_live_bytes: u64,
    pub max_binding_bytes: u64,
    pub note: String,
}

impl BenchRow {
    pub fn framework(suite: &str, case_name: &str, samples: &[u128], note: &str) -> Self {
        Self {
            suite: suite.to_owned(),
            case_name: case_name.to_owned(),
            width: 0,
            height: 0,
            factor: 0,
            variant: "n/a".to_owned(),
            phase: "cpu".to_owned(),
            samples: samples.len() as u32,
            median_us: median(samples),
            p95_us: percentile(samples, 95),
            cpu_fallback: false,
            parity_max_delta: None,
            cache_hits: 0,
            cache_misses: 0,
            cache_evictions: 0,
            cache_invalidations: 0,
            pool_hits: 0,
            pool_misses: 0,
            pool_live_bytes: 0,
            max_binding_bytes: 0,
            note: note.to_owned(),
        }
    }
}

pub fn median(samples: &[u128]) -> u128 {
    percentile(samples, 50)
}

/// Nearest-rank percentile. `p` is 0–100. Empty input is 0.
pub fn percentile(samples: &[u128], p: u32) -> u128 {
    if samples.is_empty() {
        return 0;
    }
    let mut sorted = samples.to_vec();
    sorted.sort_unstable();
    let rank = ((u128::from(p) * sorted.len() as u128) + 99) / 100;
    let index = rank.saturating_sub(1).min(sorted.len() as u128 - 1) as usize;
    sorted[index]
}

pub fn csv_report(rows: &[BenchRow]) -> String {
    let mut out = String::from(
        "suite,case,width,height,factor,variant,phase,samples,median_us,p95_us,cpu_fallback,parity_max_delta,cache_hits,cache_misses,cache_evictions,cache_invalidations,pool_hits,pool_misses,pool_live_bytes,max_binding_bytes,note\n",
    );
    for row in rows {
        let parity = row
            .parity_max_delta
            .map(|delta| delta.to_string())
            .unwrap_or_default();
        out.push_str(&format!(
            "{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{}\n",
            csv_cell(&row.suite),
            csv_cell(&row.case_name),
            row.width,
            row.height,
            row.factor,
            csv_cell(&row.variant),
            csv_cell(&row.phase),
            row.samples,
            row.median_us,
            row.p95_us,
            row.cpu_fallback,
            parity,
            row.cache_hits,
            row.cache_misses,
            row.cache_evictions,
            row.cache_invalidations,
            row.pool_hits,
            row.pool_misses,
            row.pool_live_bytes,
            row.max_binding_bytes,
            csv_cell(&row.note),
        ));
    }
    out
}

pub fn markdown_report(rows: &[BenchRow], heading: &str) -> String {
    let mut out = format!("# {heading}\n\n");
    out.push_str(
        "Wall times are microseconds after warmup. Median and p95 are nearest-rank. \
         Debug builds are not comparable. `cpu_fallback=true` means the GPU path was \
         refused or absent; it is not a pass/fail gate. A 2900×4096 case that falls \
         back is expected until tiling lands — this harness does not tile.\n\n",
    );
    out.push_str("| case | size | factor | variant | phase | n | median µs | p95 µs | CPU fallback | parity | note |\n");
    out.push_str("|---|---:|---:|---|---|---:|---:|---:|---|---:|---|\n");
    for row in rows {
        let parity = row
            .parity_max_delta
            .map(|delta| delta.to_string())
            .unwrap_or_else(|| "-".to_owned());
        out.push_str(&format!(
            "| {} | {}×{} | {} | {} | {} | {} | {} | {} | {} | {} | {} |\n",
            row.case_name.replace('|', "/"),
            row.width,
            row.height,
            row.factor,
            row.variant,
            row.phase,
            row.samples,
            row.median_us,
            row.p95_us,
            row.cpu_fallback,
            parity,
            row.note.replace('|', "/"),
        ));
    }
    out
}

fn csv_cell(text: &str) -> String {
    if text.contains([',', '"', '\n']) {
        format!("\"{}\"", text.replace('"', "\"\""))
    } else {
        text.to_owned()
    }
}

fn time_call<F>(warmup: u32, samples: u32, mut body: F) -> Vec<u128>
where
    F: FnMut(),
{
    for _ in 0..warmup {
        body();
    }
    let mut out = Vec::with_capacity(samples as usize);
    for _ in 0..samples {
        let started = Instant::now();
        body();
        out.push(started.elapsed().as_micros());
    }
    out
}

/// Cache and job microbenchmarks. No GPU, no weights, no network.
pub fn run_framework_benches(quick: bool) -> Vec<BenchRow> {
    let samples = if quick { 20 } else { 80 };
    let warmup = if quick { 4 } else { 16 };
    let mut rows = Vec::new();

    let key_samples = time_call(warmup, samples, || {
        let _ = CacheKey::effect_id("ai-upscale");
        let _ = CacheKey {
            effect: CacheKey::effect_id("ai-upscale"),
            document_rev: 1,
            layer_rev: 2,
            selection_rev: 3,
            params: 4,
            out_w: 512,
            out_h: 512,
            phase: JobPhase::Preview,
        };
    });
    rows.push(BenchRow::framework(
        "framework",
        "cache-key",
        &key_samples,
        "effect id hash plus key construction; not a shader",
    ));

    let mut cache = EffectCache::new(4096);
    let insert_samples = time_call(warmup, samples, || {
        for i in 0..32u64 {
            cache.insert(bench_key(i), AiPayload::Note("x".into()), 64);
        }
    });
    let after_insert = cache.stats();
    let mut row = BenchRow::framework(
        "framework",
        "cache-insert-evict",
        &insert_samples,
        "32 inserts into a 4096-byte budget; LRU evicts",
    );
    row.cache_evictions = after_insert.evictions;
    row.cache_misses = after_insert.misses;
    rows.push(row);

    let get_samples = time_call(warmup, samples, || {
        let _ = cache.get(&bench_key(31));
        let _ = cache.get(&bench_key(0));
    });
    let after_get = cache.stats();
    let mut row = BenchRow::framework(
        "framework",
        "cache-get-hit-miss",
        &get_samples,
        "one likely hit and one miss per sample",
    );
    row.cache_hits = after_get.hits;
    row.cache_misses = after_get.misses;
    rows.push(row);

    cache.insert(bench_key(100), AiPayload::Note("keep".into()), 8);
    let invalidate_samples = time_call(1, samples.min(8), || {
        cache.insert(bench_key(101), AiPayload::Note("stale".into()), 8);
        cache.invalidate_revision(0, None);
        cache.insert(bench_key(100), AiPayload::Note("keep".into()), 8);
    });
    let after_inv = cache.stats();
    let mut row = BenchRow::framework(
        "framework",
        "cache-invalidate",
        &invalidate_samples,
        "revision invalidation counter, separate from LRU evictions",
    );
    row.cache_invalidations = after_inv.invalidations;
    rows.push(row);

    let mut jobs = JobService::new();
    let latency = time_call(2, samples.min(12), || {
        let id = jobs.submit("bench", JobPhase::Preview, |_cancel, progress| {
            progress.store(100, std::sync::atomic::Ordering::Relaxed);
            Ok(AiPayload::Empty)
        });
        let _ = wait_job(&mut jobs, id, Duration::from_secs(2));
    });
    rows.push(BenchRow::framework(
        "framework",
        "job-submit-latency",
        &latency,
        "one no-op job, submit to terminal state; includes thread hop",
    ));

    let started = Instant::now();
    let batch = if quick { 8 } else { 32 };
    let mut ids = Vec::new();
    for _ in 0..batch {
        ids.push(jobs.submit("bench-batch", JobPhase::Final, |_, _| Ok(AiPayload::Empty)));
    }
    for id in ids {
        let _ = wait_job(&mut jobs, id, Duration::from_secs(2));
    }
    let batch_us = started.elapsed().as_micros();
    rows.push(BenchRow::framework(
        "framework",
        "job-throughput",
        &[batch_us],
        &format!("{batch} final jobs, total wall time, one sample"),
    ));

    let cancel_id = jobs.submit("bench-cancel", JobPhase::Preview, |cancel, _| {
        while !cancel.load(std::sync::atomic::Ordering::Relaxed) {
            thread::sleep(Duration::from_millis(2));
        }
        Err("cancelled".into())
    });
    let cancel_started = Instant::now();
    jobs.cancel(cancel_id);
    let state = wait_job(&mut jobs, cancel_id, Duration::from_secs(2));
    let cancel_us = cancel_started.elapsed().as_micros();
    rows.push(BenchRow::framework(
        "framework",
        "job-cancel",
        &[cancel_us],
        &format!(
            "cancel to terminal state ({})",
            state
                .as_ref()
                .map(|state| format!("{state:?}"))
                .unwrap_or_else(|| "missing".into())
        ),
    ));
    if state != Some(JobState::Cancelled) {
        rows.last_mut()
            .unwrap()
            .note
            .push_str("; expected Cancelled");
    }
    rows
}

fn bench_key(n: u64) -> CacheKey {
    CacheKey {
        effect: CacheKey::effect_id("bench"),
        document_rev: n,
        layer_rev: 1,
        selection_rev: 0,
        params: 2,
        out_w: 8,
        out_h: 8,
        phase: JobPhase::Preview,
    }
}

/// Sizes the GPU harness must know about. Heavy rows are opt-in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UpscaleBenchCase {
    pub width: u32,
    pub height: u32,
    pub factor: u32,
    pub heavy: bool,
}

pub fn upscale_bench_cases(full: bool) -> Vec<UpscaleBenchCase> {
    let all = [
        UpscaleBenchCase {
            width: 512,
            height: 512,
            factor: 2,
            heavy: false,
        },
        UpscaleBenchCase {
            width: 512,
            height: 512,
            factor: 4,
            heavy: false,
        },
        UpscaleBenchCase {
            width: 1280,
            height: 720,
            factor: 2,
            heavy: true,
        },
        UpscaleBenchCase {
            width: 1280,
            height: 720,
            factor: 4,
            heavy: true,
        },
        UpscaleBenchCase {
            width: 1450,
            height: 2048,
            factor: 2,
            heavy: true,
        },
        UpscaleBenchCase {
            width: 1450,
            height: 2048,
            factor: 4,
            heavy: true,
        },
        UpscaleBenchCase {
            width: 2900,
            height: 4096,
            factor: 2,
            heavy: true,
        },
        UpscaleBenchCase {
            width: 2900,
            height: 4096,
            factor: 4,
            heavy: true,
        },
    ];
    all.into_iter().filter(|case| full || !case.heavy).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percentile_is_nearest_rank_and_stable() {
        assert_eq!(median(&[10, 1, 3]), 3);
        assert_eq!(percentile(&[1, 2, 3, 4, 100], 95), 100);
        assert_eq!(percentile(&[], 95), 0);
    }

    #[test]
    fn report_contains_required_columns_and_no_threshold() {
        let row = BenchRow::framework("framework", "cache-get", &[10, 12, 11], "note, with comma");
        let csv = csv_report(&[row.clone()]);
        assert!(csv.starts_with("suite,case,"));
        assert!(csv.contains("median_us"));
        assert!(csv.contains("cpu_fallback"));
        assert!(csv.contains("\"note, with comma\""));
        let md = markdown_report(&[row], "AI bench");
        assert!(md.contains("not a pass/fail gate"));
        assert!(md.contains("2900×4096"));
        assert!(md.contains("| cache-get |"));
    }

    #[test]
    fn quick_cases_skip_the_large_images() {
        let quick = upscale_bench_cases(false);
        assert!(quick.iter().all(|case| case.width <= 512));
        let full = upscale_bench_cases(true);
        assert!(
            full.iter()
                .any(|case| case.width == 2900 && case.height == 4096)
        );
        assert!(
            full.iter()
                .any(|case| case.factor == 4 && case.width == 2900)
        );
    }

    #[test]
    fn framework_benches_record_hit_miss_and_invalidation() {
        let rows = run_framework_benches(true);
        assert!(
            rows.iter()
                .any(|row| row.case_name == "cache-get-hit-miss" && row.cache_hits > 0)
        );
        assert!(
            rows.iter()
                .any(|row| row.case_name == "cache-invalidate" && row.cache_invalidations > 0)
        );
        assert!(
            rows.iter()
                .any(|row| row.case_name == "job-cancel" && row.note.contains("Cancelled"))
        );
    }
}
