//! AI framework contract: jobs, cache keys, backend caps, and AI Upscale still
//! reports one labeled history step. No weights and no second GPU stack.

use std::sync::atomic::Ordering;
use std::time::Duration;

use vpaint_core::{
    AiPayload, AiUpscaleScope, AiUpscaleSpec, BackendKind, CacheKey, Document, EffectCache,
    History, JobPhase, JobService, JobState, Rgba8, Surface, shader_backend, sidecar_hook,
    wait_job,
};

#[test]
fn shader_backend_is_the_only_device_owner_and_sidecar_is_unlinked() {
    let shader = shader_backend();
    assert_eq!(shader.kind, BackendKind::Shader);
    assert!(shader.shares_app_wgpu_device);
    let sidecar = sidecar_hook();
    assert!(!sidecar.available);
    assert!(!sidecar.shares_app_wgpu_device);
    assert!(sidecar.note.contains("not DMA-BUF"));
}

#[test]
fn cache_key_changes_with_selection_params_and_size() {
    let base = CacheKey {
        effect: CacheKey::effect_id("ai-upscale"),
        document_rev: 1,
        layer_rev: 2,
        selection_rev: 0,
        params: 2,
        out_w: 8,
        out_h: 8,
        phase: JobPhase::Final,
    };
    let mut selected = base;
    selected.selection_rev = 9;
    let mut scaled = base;
    scaled.params = 4;
    scaled.out_w = 16;
    assert_ne!(base, selected);
    assert_ne!(base, scaled);
    let mut cache = EffectCache::new(64);
    cache.insert(base, AiPayload::Note("final".into()), 8);
    assert!(cache.get(&selected).is_none());
    assert!(cache.get(&base).is_some());
}

#[test]
fn preview_job_can_be_cancelled_before_it_finishes() {
    let mut jobs = JobService::new();
    let id = jobs.submit("ai-upscale", JobPhase::Preview, |cancel, progress| {
        progress.store(20, Ordering::Relaxed);
        while !cancel.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(4));
        }
        Ok(AiPayload::Note("late".into()))
    });
    jobs.cancel(id);
    assert_eq!(
        wait_job(&mut jobs, id, Duration::from_secs(2)),
        Some(JobState::Cancelled)
    );
}

#[test]
fn ai_upscale_apply_is_still_one_undo_step() {
    let mut doc = Document::new(2, 2);
    doc.active_layer_mut().surface = Surface::new(2, 2, Rgba8::new(20, 40, 60, 255));
    let before = doc.snapshot();
    let mut history = History::new(8);
    history.begin_transition_labeled(before, "AI Upscale 2×");
    doc.ai_upscale(AiUpscaleSpec {
        factor: 2,
        scope: AiUpscaleScope::Document,
    })
    .expect("upscale");
    assert_eq!((doc.width(), doc.height()), (4, 4));
    assert!(history.can_undo());
    doc.restore(history.undo(&doc).expect("one undo snapshot"));
    assert_eq!((doc.width(), doc.height()), (2, 2));
    assert!(!history.can_undo());
}
