//! Optional external colorization. No weights are bundled or downloaded.
//!
//! The editor writes a temporary PNG, runs a user-configured command, and
//! imports the output. DDColor, DeOldify, Zhang 2016 and ColTran are command
//! presets only. Their licenses and weights stay with the user.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum AiPreset {
    Custom,
    DdColor,
    DeOldify,
    Zhang2016,
    ColTran,
}

impl Default for AiPreset {
    fn default() -> Self {
        Self::Custom
    }
}

impl AiPreset {
    pub(crate) const ALL: [Self; 5] = [
        Self::Custom,
        Self::DdColor,
        Self::DeOldify,
        Self::Zhang2016,
        Self::ColTran,
    ];

    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Custom => "Custom command",
            Self::DdColor => "DDColor",
            Self::DeOldify => "DeOldify",
            Self::Zhang2016 => "Zhang 2016",
            Self::ColTran => "ColTran",
        }
    }

    pub(crate) const fn note(self) -> &'static str {
        match self {
            Self::Custom => "Your program. Weights are never downloaded.",
            Self::DdColor => "Apache-2.0 upstream. Supply your own weights and command.",
            Self::DeOldify => "MIT upstream. Supply your own weights. Not linked.",
            Self::Zhang2016 => "Research colorization. Supply a local script and checkpoint.",
            Self::ColTran => "Apache-2.0 research code. Supply a local checkpoint.",
        }
    }

    pub(crate) const fn default_args(self) -> &'static str {
        match self {
            Self::Custom => "{input} {output}",
            Self::DdColor => "--input {input} --output {output} --model {model}",
            Self::DeOldify => "--input {input} --output {output} --weights {model}",
            Self::Zhang2016 => "--input {input} --output {output} --model {model}",
            Self::ColTran => "--input {input} --output {output} --model {model}",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ExternalColorizeSpec {
    pub(crate) program: String,
    pub(crate) args: String,
    pub(crate) model: String,
    pub(crate) timeout: Duration,
}

pub(crate) fn build_arguments(
    template: &str,
    input: &Path,
    output: &Path,
    model: &str,
) -> Result<Vec<String>, String> {
    if !template.contains("{input}") || !template.contains("{output}") {
        return Err("The command must contain {input} and {output}.".to_owned());
    }
    if template.contains("{model}") && model.trim().is_empty() {
        return Err("This preset needs a local model path. Nothing is downloaded.".to_owned());
    }
    let expanded = template
        .replace("{input}", &input.display().to_string())
        .replace("{output}", &output.display().to_string())
        .replace("{model}", model.trim());
    let args = crate::ops::split_external_command(&expanded);
    if args.is_empty() {
        return Err("The command has no arguments.".to_owned());
    }
    Ok(args)
}

pub(crate) fn validate_program(program: &str) -> Result<(), String> {
    let program = program.trim();
    if program.is_empty() {
        return Err("Set the external program path before running.".to_owned());
    }
    if program.contains('\0') {
        return Err("The program path is invalid.".to_owned());
    }
    Ok(())
}

/// Run a command until it exits, the timeout elapses, or `cancel` is set.
pub(crate) fn run_command(
    program: &str,
    args: &[String],
    timeout: Duration,
    cancel: &AtomicBool,
) -> Result<(), String> {
    validate_program(program)?;
    let mut child = Command::new(program.trim())
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("Could not start {program}: {error}"))?;
    let started = Instant::now();
    loop {
        if cancel.load(Ordering::Relaxed) {
            let _ = child.kill();
            let _ = child.wait();
            return Err("Colorization cancelled.".to_owned());
        }
        if started.elapsed() > timeout {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!(
                "Colorization timed out after {} seconds.",
                timeout.as_secs()
            ));
        }
        match child.try_wait() {
            Ok(Some(status)) if status.success() => return Ok(()),
            Ok(Some(status)) => {
                let mut stderr = String::new();
                if let Some(mut pipe) = child.stderr.take() {
                    let _ = std::io::Read::read_to_string(&mut pipe, &mut stderr);
                }
                let stderr = stderr.trim();
                if stderr.is_empty() {
                    return Err(format!("External colorizer exited with {status}."));
                }
                return Err(format!("External colorizer exited with {status}: {stderr}"));
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(40)),
            Err(error) => return Err(format!("Could not wait for the colorizer: {error}")),
        }
    }
}

pub(crate) struct AiJob {
    cancel: Arc<AtomicBool>,
    result: Arc<Mutex<Option<Result<PathBuf, String>>>>,
}

impl AiJob {
    pub(crate) fn spawn(
        program: String,
        args: Vec<String>,
        output: PathBuf,
        timeout: Duration,
    ) -> Self {
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&cancel);
        let result = Arc::new(Mutex::new(None));
        let slot = Arc::clone(&result);
        let _ = std::thread::Builder::new()
            .name("vpaint-ai-colorize".to_owned())
            .spawn(move || {
                let outcome = run_command(&program, &args, timeout, &flag).map(|()| output);
                *slot.lock().unwrap_or_else(|poison| poison.into_inner()) = Some(outcome);
            });
        Self { cancel, result }
    }

    pub(crate) fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    pub(crate) fn poll(&self) -> Option<Result<PathBuf, String>> {
        self.result
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .take()
    }
}

impl crate::app::EditorApp {
    pub(crate) fn open_ai_colorize_dialog(&mut self) {
        if self.active_is_group() {
            self.status = "External colorization needs a bitmap layer.".to_owned();
            return;
        }
        self.show_ai_colorize_dialog = true;
    }

    pub(crate) fn show_ai_colorize_dialog(&mut self, ctx: &egui::Context) {
        if !self.show_ai_colorize_dialog {
            return;
        }
        let mut open = true;
        let mut close = false;
        let mut run = false;
        let mut cancel_job = false;
        egui::Window::new("External AI colorize")
            .id(egui::Id::new("vpaint_ai_colorize_dialog"))
            .collapsible(false)
            .resizable(true)
            .open(&mut open)
            .show(ctx, |ui| {
                ui.set_min_width(460.0);
                ui.label("Optional external program. No weights are bundled or downloaded.");
                ui.horizontal(|ui| {
                    ui.label("Preset:");
                    for preset in AiPreset::ALL {
                        if crate::theme::selectable(ui, self.ai_colorize_preset == preset, preset.label())
                            .clicked()
                        {
                            self.ai_colorize_preset = preset;
                            if preset != AiPreset::Custom {
                                self.ai_colorize_args = preset.default_args().to_owned();
                            }
                            self.settings_dirty = true;
                        }
                    }
                });
                ui.label(self.ai_colorize_preset.note());
                ui.horizontal(|ui| {
                    ui.label("Program:");
                    if ui
                        .add(
                            egui::TextEdit::singleline(&mut self.ai_colorize_program)
                                .hint_text("python"),
                        )
                        .changed()
                    {
                        self.settings_dirty = true;
                    }
                });
                ui.horizontal(|ui| {
                    ui.label("Arguments:");
                    if ui
                        .add(
                            egui::TextEdit::singleline(&mut self.ai_colorize_args)
                                .hint_text("{input} {output}"),
                        )
                        .changed()
                    {
                        self.settings_dirty = true;
                    }
                });
                ui.horizontal(|ui| {
                    ui.label("Model path:");
                    if ui
                        .add(
                            egui::TextEdit::singleline(&mut self.ai_colorize_model)
                                .hint_text("/path/to/weights"),
                        )
                        .changed()
                    {
                        self.settings_dirty = true;
                    }
                });
                ui.label(&self.ai_colorize_status);
                ui.horizontal(|ui| {
                    let busy = self.ai_job.is_some();
                    if ui
                        .add_enabled(!busy, crate::theme::CornerButton::new("Run"))
                        .clicked()
                    {
                        run = true;
                    }
                    if ui
                        .add_enabled(busy, crate::theme::CornerButton::new("Cancel"))
                        .clicked()
                    {
                        cancel_job = true;
                    }
                    if crate::theme::button(ui, "Close").clicked() {
                        close = true;
                    }
                });
            });
        if run {
            self.start_ai_colorize();
        }
        if cancel_job {
            if let Some(job) = &self.ai_job {
                job.cancel();
            }
            self.ai_colorize_status = "Cancelling…".to_owned();
        }
        if close || !open {
            self.show_ai_colorize_dialog = false;
        }
    }

    pub(crate) fn poll_ai_colorize(&mut self) {
        let Some(job) = self.ai_job.take() else {
            return;
        };
        match job.poll() {
            None => {
                self.ai_job = Some(job);
            }
            Some(Ok(path)) => self.finish_ai_colorize(&path),
            Some(Err(error)) => {
                self.error = Some(error);
                self.ai_colorize_status = "External colorizer failed.".to_owned();
            }
        }
    }

    fn start_ai_colorize(&mut self) {
        if self.ai_job.is_some() {
            return;
        }
        if self.active_is_group() {
            self.status = "External colorization needs a bitmap layer.".to_owned();
            return;
        }
        let spec = ExternalColorizeSpec {
            program: self.ai_colorize_program.clone(),
            args: self.ai_colorize_args.clone(),
            model: self.ai_colorize_model.clone(),
            timeout: std::time::Duration::from_secs(120),
        };
        if let Err(error) = validate_program(&spec.program) {
            self.error = Some(error);
            return;
        }
        let dir = std::env::temp_dir().join(format!(
            "vpaint-ai-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        if let Err(error) = std::fs::create_dir_all(&dir) {
            self.error = Some(format!("Colorize temp folder: {error}"));
            return;
        }
        let input = dir.join("input.png");
        let output = dir.join("output.png");
        let source = vpaint_core::Document::from_surface(
            self.doc.active_layer().surface.clone(),
            "AI input",
        );
        if let Err(error) = vpaint_io::save_image(&source, &input) {
            self.error = Some(format!("Colorize input: {error:#}"));
            let _ = std::fs::remove_dir_all(&dir);
            return;
        }
        let args = match build_arguments(&spec.args, &input, &output, &spec.model) {
            Ok(args) => args,
            Err(error) => {
                self.error = Some(error);
                let _ = std::fs::remove_dir_all(&dir);
                return;
            }
        };
        self.ai_colorize_dir = Some(dir);
        self.ai_colorize_status = "Running external colorizer…".to_owned();
        self.error = None;
        self.ai_job = Some(AiJob::spawn(spec.program, args, output, spec.timeout));
    }

    fn finish_ai_colorize(&mut self, path: &std::path::Path) {
        let loaded = vpaint_io::load_image(path);
        let dir = self.ai_colorize_dir.take();
        if let Some(dir) = dir {
            let _ = std::fs::remove_dir_all(dir);
        }
        let document = match loaded {
            Ok(document) => document,
            Err(error) => {
                self.error = Some(format!("Colorize output: {error:#}"));
                self.ai_colorize_status = "External colorizer failed.".to_owned();
                return;
            }
        };
        let mut surface = document.active_layer().surface.clone();
        let source = self.doc.active_layer().surface.clone();
        if surface.width() != source.width() || surface.height() != source.height() {
            self.error = Some("Colorize output size does not match the layer.".to_owned());
            return;
        }
        let selection = self.doc.selection().map(|selection| selection.mask().to_vec());
        for (index, pixel) in surface.pixels_mut().iter_mut().enumerate() {
            let original = source.pixels()[index];
            pixel.a = original.a;
            if let Some(mask) = selection.as_ref() {
                let coverage = f32::from(mask.get(index).copied().unwrap_or(255)) / 255.0;
                pixel.r = lerp_u8(original.r, pixel.r, coverage);
                pixel.g = lerp_u8(original.g, pixel.g, coverage);
                pixel.b = lerp_u8(original.b, pixel.b, coverage);
            }
        }
        if surface.pixels() == source.pixels() {
            self.status = "External colorize: no change.".to_owned();
            self.ai_colorize_status = "Finished with no pixel change.".to_owned();
            return;
        }
        self.record_before_labeled("External colorize");
        self.doc.active_layer_mut().surface = surface;
        self.dirty = true;
        self.gpu_dirty = true;
        self.error = None;
        self.ai_colorize_status = "External colorize applied.".to_owned();
        self.status = "External colorize applied".to_owned();
    }
}

fn lerp_u8(from: u8, to: u8, coverage: f32) -> u8 {
    let mixed = f32::from(from) + (f32::from(to) - f32::from(from)) * coverage.clamp(0.0, 1.0);
    mixed.round().clamp(0.0, 255.0) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_do_not_download_and_name_the_four_models() {
        let labels: Vec<_> = AiPreset::ALL.iter().map(|preset| preset.label()).collect();
        assert!(labels.contains(&"DDColor"));
        assert!(labels.contains(&"DeOldify"));
        assert!(labels.contains(&"Zhang 2016"));
        assert!(labels.contains(&"ColTran"));
        for preset in AiPreset::ALL {
            assert!(!preset.note().to_ascii_lowercase().contains("will download"));
            assert!(preset.default_args().contains("{input}"));
            assert!(preset.default_args().contains("{output}"));
        }
    }

    #[test]
    fn arguments_substitute_paths_and_reject_a_missing_model() {
        let input = Path::new("/tmp/in.png");
        let output = Path::new("/tmp/out.png");
        let args = build_arguments(
            "--input {input} --output {output} --model {model}",
            input,
            output,
            "/weights/ddcolor.pt",
        )
        .expect("args");
        assert_eq!(
            args,
            vec![
                "--input",
                "/tmp/in.png",
                "--output",
                "/tmp/out.png",
                "--model",
                "/weights/ddcolor.pt"
            ]
        );
        assert!(build_arguments("{input}", input, output, "").is_err());
        assert!(build_arguments("{input} {output} {model}", input, output, "  ").is_err());
        assert!(validate_program("").is_err());
        assert!(validate_program("python").is_ok());
    }

    #[test]
    fn missing_program_fails_without_panicking() {
        let error = run_command(
            "/no/such/vpaint-colorizer",
            &[],
            Duration::from_secs(1),
            &AtomicBool::new(false),
        )
        .expect_err("missing");
        assert!(error.contains("Could not start"));
    }
}
