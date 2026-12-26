//! AI Denoise, AI Sharpen, Object Eraser and Remove Background.
//!
//! Denoise and Sharpen are shader filters on the existing wgpu device, with a
//! CPU reference. They are not neural models. Erase and background removal
//! call a user-supplied sidecar. Nothing is downloaded. `vpaint-ai` is not
//! linked; the argv contract matches that crate.

use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use vpaint_core::{AiRestoreKind, AiUpscaleScope, Layer, Surface};

use crate::app::EditorApp;

#[derive(Clone, Debug)]
pub(crate) struct AiToolState {
    pub(crate) strength: f32,
    pub(crate) scope: AiUpscaleScope,
    pub(crate) program: String,
    pub(crate) eraser_model: String,
    pub(crate) matte_model: String,
    pub(crate) import_path: String,
}

impl Default for AiToolState {
    fn default() -> Self {
        Self {
            strength: 0.55,
            scope: AiUpscaleScope::ActiveLayer,
            program: String::new(),
            eraser_model: String::new(),
            matte_model: String::new(),
            import_path: String::new(),
        }
    }
}

impl EditorApp {
    pub(crate) fn apply_ai_restore(&mut self, kind: AiRestoreKind) {
        let strength = crate::ai_effects_ui::sanitize(kind, self.ai_tool_state.strength);
        let scope = self.ai_tool_state.scope;
        if scope == AiUpscaleScope::ActiveLayer && self.active_is_group() {
            self.error = Some("AI restore needs a bitmap layer, not a group.".into());
            return;
        }
        let before = self.doc.snapshot();
        let mut working = self.doc.clone();
        let mut gpu_note = None;
        let selection = working.selection().cloned();
        let active = working.active_layer().id;
        let gpu = &mut self.gpu;
        let result = apply_to_layers(
            working.layers_mut(),
            scope,
            active,
            selection.as_ref(),
            &mut |surface| match gpu.apply_ai_restore(surface, kind, strength) {
                Some(Ok(out)) => Ok(out),
                Some(Err(message)) => {
                    gpu_note = Some(message);
                    Ok(vpaint_core::ai_restore(surface, kind, strength))
                }
                None => Ok(vpaint_core::ai_restore(surface, kind, strength)),
            },
        );
        match result {
            Ok(()) => {
                self.history.begin_transition_labeled(before, kind.label());
                self.doc = working;
                self.dirty = true;
                self.gpu_dirty = true;
                self.error = gpu_note
                    .as_ref()
                    .map(|message| format!("{message} (used CPU fallback)"));
                self.status = format!(
                    "{} applied.{}{}",
                    kind.label(),
                    if gpu_note.is_some() {
                        " CPU fallback."
                    } else {
                        ""
                    },
                    if self.gpu.is_gpu() && gpu_note.is_none() {
                        " GPU shader."
                    } else {
                        " CPU reference."
                    }
                );
                let _ = self.ai_jobs.record_inline(
                    kind.label(),
                    vpaint_core::JobPhase::Final,
                    Vec::new(),
                    Ok(()),
                );
            }
            Err(err) => {
                self.error = Some(err.clone());
                self.status = err;
            }
        }
    }

    pub(crate) fn apply_ai_sidecar(&mut self, effect: &str, model: &str) {
        if self.active_is_group() {
            self.error = Some(format!("{effect} needs a bitmap layer."));
            return;
        }
        let program = self.ai_tool_state.program.trim().to_owned();
        if let Err(err) = validate_sidecar(&program, model) {
            self.error = Some(err.clone());
            self.status = err;
            return;
        }
        let before = self.doc.snapshot();
        let source = self.doc.active_layer().surface.clone();
        let selection = self.doc.selection().cloned();
        match run_sidecar(&program, effect, model, &source, Duration::from_secs(120)) {
            Ok(output) => {
                let Some(masked) =
                    crate::effects::compose_masked_effect(&source, &output, selection.as_ref())
                else {
                    self.error = Some(format!("{effect} output size did not match the layer."));
                    return;
                };
                let layer = self.doc.active_layer_mut();
                layer.surface = masked;
                self.history.begin_transition_labeled(before, effect);
                self.dirty = true;
                self.gpu_dirty = true;
                self.status = format!("{effect} applied via local sidecar. No download.");
                self.error = None;
            }
            Err(err) => {
                self.error = Some(err.clone());
                self.status = err;
            }
        }
    }

    pub(crate) fn ai_denoise_dialog(&mut self, ctx: &egui::Context) {
        self.restore_dialog(ctx, AiRestoreKind::Denoise, "AI Denoise");
    }

    pub(crate) fn ai_sharpen_dialog(&mut self, ctx: &egui::Context) {
        self.restore_dialog(ctx, AiRestoreKind::Sharpen, "AI Sharpen");
    }

    fn restore_dialog(&mut self, ctx: &egui::Context, kind: AiRestoreKind, title: &str) {
        let id = match kind {
            AiRestoreKind::Denoise => "vpaint_ai_denoise_dialog",
            AiRestoreKind::Sharpen => "vpaint_ai_sharpen_dialog",
        };
        let mut reset = false;
        let (apply, close) = crate::effects::effect_dialog_frame(ctx, title, id, |ui| {
            self.effect_layer_caption(ui);
            ui.separator();
            ui.label(vpaint_core::AI_RESTORE_ATTRIBUTION);
            crate::theme::note_slider(ui.ctx());
            ui.add(
                egui::Slider::new(
                    &mut self.ai_tool_state.strength,
                    0.0..=match kind {
                        AiRestoreKind::Denoise => 1.0,
                        AiRestoreKind::Sharpen => 1.5,
                    },
                )
                .text("Strength"),
            );
            ui.horizontal(|ui| {
                ui.label("Apply to:");
                crate::theme::selectable_value(
                    ui,
                    &mut self.ai_tool_state.scope,
                    AiUpscaleScope::ActiveLayer,
                    "Active layer",
                );
                crate::theme::selectable_value(
                    ui,
                    &mut self.ai_tool_state.scope,
                    AiUpscaleScope::Document,
                    "Document",
                );
            });
            ui.label("Shader on the existing GPU. Not a neural model. Alpha is kept.");
            match crate::effects::effect_dialog_buttons(ui) {
                crate::effects::EffectDialogClick::Reset => {
                    reset = true;
                    (false, false)
                }
                crate::effects::EffectDialogClick::Apply => (true, false),
                crate::effects::EffectDialogClick::Cancel => (false, true),
                crate::effects::EffectDialogClick::None => (false, false),
            }
        });
        if reset {
            let defaults = AiToolState::default();
            self.ai_tool_state.strength = defaults.strength;
            self.ai_tool_state.scope = defaults.scope;
        }
        if apply {
            self.show_ai_denoise_dialog = false;
            self.show_ai_sharpen_dialog = false;
            self.apply_ai_restore(kind);
        } else if close {
            self.show_ai_denoise_dialog = false;
            self.show_ai_sharpen_dialog = false;
        }
    }

    pub(crate) fn ai_eraser_dialog(&mut self, ctx: &egui::Context) {
        self.fill_installed_sidecar(vpaint_core::ai_models::AiTask::Inpaint);
        self.sidecar_dialog(
            ctx,
            "Object Eraser",
            "inpaint",
            "MI-GAN (MIT). Supply a local sidecar and weights. Nothing is downloaded.",
            true,
        );
    }

    pub(crate) fn ai_matte_dialog(&mut self, ctx: &egui::Context) {
        self.fill_installed_sidecar(vpaint_core::ai_models::AiTask::Matte);
        self.sidecar_dialog(
            ctx,
            "Remove Background",
            "matte",
            "U²-Net (Apache-2.0). Supply a local sidecar and weights. Nothing is downloaded.",
            false,
        );
    }

    fn sidecar_dialog(
        &mut self,
        ctx: &egui::Context,
        title: &str,
        effect: &'static str,
        note: &str,
        eraser: bool,
    ) {
        let id = if eraser {
            "vpaint_ai_eraser_dialog"
        } else {
            "vpaint_ai_matte_dialog"
        };
        let mut reset = false;
        let (apply, close) = crate::effects::effect_dialog_frame(ctx, title, id, |ui| {
            self.effect_layer_caption(ui);
            ui.separator();
            ui.label(note);
            ui.label("Sidecar program");
            ui.text_edit_singleline(&mut self.ai_tool_state.program);
            ui.label("Local model path");
            if eraser {
                ui.text_edit_singleline(&mut self.ai_tool_state.eraser_model);
            } else {
                ui.text_edit_singleline(&mut self.ai_tool_state.matte_model);
            }
            ui.label("Apply runs this local command once. Nothing is downloaded.");
            ui.label(
                "Not linked to ONNX Runtime. A missing program is an error, not a fake AI result.",
            );
            match crate::effects::effect_dialog_buttons(ui) {
                crate::effects::EffectDialogClick::Reset => {
                    reset = true;
                    (false, false)
                }
                crate::effects::EffectDialogClick::Apply => (true, false),
                crate::effects::EffectDialogClick::Cancel => (false, true),
                crate::effects::EffectDialogClick::None => (false, false),
            }
        });
        if reset {
            self.ai_tool_state.program.clear();
            if eraser {
                self.ai_tool_state.eraser_model.clear();
            } else {
                self.ai_tool_state.matte_model.clear();
            }
        }
        if apply {
            let model = if eraser {
                self.ai_tool_state.eraser_model.clone()
            } else {
                self.ai_tool_state.matte_model.clone()
            };
            self.show_ai_eraser_dialog = false;
            self.show_ai_matte_dialog = false;
            self.apply_ai_sidecar(effect, &model);
        } else if close {
            self.show_ai_eraser_dialog = false;
            self.show_ai_matte_dialog = false;
        }
    }

    pub(crate) fn ai_models_dialog(&mut self, ctx: &egui::Context) {
        let mut open = true;
        let root = self.ai_store_root.clone();
        let mut message = String::new();
        egui::Window::new("AI Models")
            .open(&mut open)
            .show(ctx, |ui| {
                ui.label(
                    "Installs a runtime pack and a model pack into the user data directory. Nothing is downloaded automatically. The editor does not link a neural runtime.",
                );
                ui.label("Local import path");
                ui.text_edit_singleline(&mut self.ai_tool_state.import_path);
                ui.checkbox(
                    &mut self.ai_license_accepted,
                    "I accept the MIT / Apache-2.0 license of the selected pack.",
                );
                let installed = vpaint_core::ai_models::list_installed(&root).unwrap_or_default();
                for pack in vpaint_core::ai_models::builtin_registry() {
                    let present = installed.iter().any(|item| item.id == pack.id);
                    ui.separator();
                    ui.label(format!(
                        "{} {} ({}) — {}",
                        pack.id,
                        pack.version,
                        pack.license.label(),
                        pack.note
                    ));
                    if present {
                        if ui.button(format!("Verify {}", pack.id)).clicked() {
                            message = match vpaint_core::ai_models::verify(&root, pack.id) {
                                Ok(_) => format!("{} checksum matches.", pack.id),
                                Err(err) => err.to_string(),
                            };
                        }
                        if ui.button(format!("Uninstall {}", pack.id)).clicked() {
                            message = match vpaint_core::ai_models::uninstall(&root, pack.id) {
                                Ok(()) => format!("{} removed.", pack.id),
                                Err(err) => err.to_string(),
                            };
                        }
                    } else if pack.test_only
                        && ui.button(format!("Install test pack {}", pack.id)).clicked()
                    {
                        let bytes: &[u8] = if pack.id == "test-runtime" {
                            vpaint_core::ai_models::test_runtime_bytes()
                        } else if pack.task == Some(vpaint_core::ai_models::AiTask::Matte) {
                            vpaint_core::ai_models::test_model_bytes(
                                vpaint_core::ai_models::AiTask::Matte,
                            )
                        } else {
                            vpaint_core::ai_models::test_model_bytes(
                                vpaint_core::ai_models::AiTask::Inpaint,
                            )
                        };
                        message = match vpaint_core::ai_models::install_bytes(
                            &root,
                            &pack,
                            bytes,
                            self.ai_license_accepted,
                            &std::sync::atomic::AtomicBool::new(false),
                        ) {
                            Ok(item) => format!("Installed {} at {}", pack.id, item.path.display()),
                            Err(err) => err.to_string(),
                        };
                    } else if !pack.test_only {
                        ui.label("No verified HTTPS URL. Import a local file; this build does not download.");
                        if ui.button(format!("Import local {}", pack.id)).clicked() {
                            message = match vpaint_core::ai_models::import_file(
                                &root,
                                &pack,
                                std::path::Path::new(&self.ai_tool_state.import_path),
                                self.ai_license_accepted,
                                &std::sync::atomic::AtomicBool::new(false),
                            ) {
                                Ok(item) => format!("Imported {} to {}", pack.id, item.path.display()),
                                Err(err) => err.to_string(),
                            };
                        }
                    }
                }
                if !message.is_empty() {
                    ui.label(&message);
                }
            });
        if !open {
            self.show_ai_models_dialog = false;
        }
    }

    fn fill_installed_sidecar(&mut self, task: vpaint_core::ai_models::AiTask) {
        if !self.ai_tool_state.program.trim().is_empty() {
            return;
        }
        let Ok(Some((runtime, model))) =
            vpaint_core::ai_models::resolve_pair(&self.ai_store_root, task)
        else {
            return;
        };
        self.ai_tool_state.program = runtime.display().to_string();
        match task {
            vpaint_core::ai_models::AiTask::Inpaint => {
                self.ai_tool_state.eraser_model = model.display().to_string();
            }
            vpaint_core::ai_models::AiTask::Matte => {
                self.ai_tool_state.matte_model = model.display().to_string();
            }
        }
    }
}

fn sanitize(kind: AiRestoreKind, strength: f32) -> f32 {
    vpaint_core::ai_restore::sanitize_strength(kind, strength)
}

fn apply_to_layers(
    layers: &mut [Layer],
    scope: AiUpscaleScope,
    active: vpaint_core::LayerId,
    selection: Option<&vpaint_core::Selection>,
    run: &mut dyn FnMut(&Surface) -> Result<Surface, String>,
) -> Result<(), String> {
    for layer in layers {
        if layer.is_group() {
            apply_to_layers(&mut layer.children, scope, active, selection, run)?;
            continue;
        }
        if scope == AiUpscaleScope::ActiveLayer && layer.id != active {
            continue;
        }
        let effected = run(&layer.surface)?;
        layer.surface = crate::effects::compose_masked_effect(&layer.surface, &effected, selection)
            .ok_or_else(|| "AI effect size did not match the layer.".to_owned())?;
    }
    Ok(())
}

pub(crate) fn validate_sidecar(program: &str, model: &str) -> Result<(), String> {
    if program.is_empty() {
        return Err("Set a local sidecar program. Nothing is downloaded.".into());
    }
    if program.contains([' ', ';', '|', '&', '\n']) {
        return Err("Sidecar program must be a path, not a shell command.".into());
    }
    let name = Path::new(program)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or(program);
    if matches!(name, "curl" | "wget" | "cargo" | "pip" | "pip3") {
        return Err(format!(
            "{name} is not a sidecar. Weights are never downloaded."
        ));
    }
    if model.trim().is_empty() {
        return Err("Set a local model path. Nothing is downloaded.".into());
    }
    let lower = model.trim().to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        return Err("Model path must be a local file, not a URL.".into());
    }
    Ok(())
}

fn run_sidecar(
    program: &str,
    effect: &str,
    model: &str,
    source: &Surface,
    timeout: Duration,
) -> Result<Surface, String> {
    validate_sidecar(program, model)?;
    let dir = std::env::temp_dir().join(format!("vpaint-ai-{}", std::process::id()));
    std::fs::create_dir_all(&dir).map_err(|err| err.to_string())?;
    let input = dir.join(format!("{effect}-in.png"));
    let output = dir.join(format!("{effect}-out.png"));
    let _ = std::fs::remove_file(&output);
    write_png(&input, source)?;
    let args = sidecar_args(effect, &input, &output, Path::new(model.trim()));
    let mut child = Command::new(program)
        .args(&args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|err| format!("Could not start sidecar: {err}"))?;
    let started = Instant::now();
    loop {
        if started.elapsed() > timeout {
            let _ = child.kill();
            return Err("Sidecar timed out.".into());
        }
        match child.try_wait() {
            Ok(Some(status)) if status.success() => break,
            Ok(Some(status)) => {
                return Err(format!(
                    "Sidecar failed ({status}). No AI result was invented."
                ));
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(10)),
            Err(err) => return Err(err.to_string()),
        }
    }
    let loaded = vpaint_io::load_image(&output).map_err(|err| format!("Sidecar output: {err}"))?;
    if loaded.width() != source.width() || loaded.height() != source.height() {
        return Err("Sidecar output size does not match the layer.".into());
    }
    Ok(loaded.active_layer().surface.clone())
}

fn write_png(path: &Path, source: &Surface) -> Result<(), String> {
    let mut doc = vpaint_core::Document::new(source.width(), source.height());
    doc.active_layer_mut().surface = source.clone();
    vpaint_io::save_image(&doc, path).map_err(|err| err.to_string())
}

pub(crate) fn sidecar_args(effect: &str, input: &Path, output: &Path, model: &Path) -> Vec<String> {
    vec![
        "--effect".into(),
        effect.into(),
        "--input".into(),
        input.display().to_string(),
        "--output".into(),
        output.display().to_string(),
        "--model".into(),
        model.display().to_string(),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use vpaint_core::{Document, History, Rgba8};

    #[test]
    fn sidecar_validation_refuses_downloads() {
        assert!(
            validate_sidecar("", "model.bin")
                .unwrap_err()
                .contains("Nothing is downloaded")
        );
        assert!(validate_sidecar("curl", "model.bin").is_err());
        assert!(validate_sidecar("/usr/bin/sidecar", "https://example.invalid/w").is_err());
        assert!(validate_sidecar("/usr/bin/sidecar", "/tmp/migan.onnx").is_ok());
    }

    #[test]
    fn installed_runtime_and_model_fill_the_eraser_paths() {
        let root = std::env::temp_dir().join(format!("vpaint-wire-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let registry = vpaint_core::ai_models::builtin_registry();
        let runtime = registry.iter().find(|pack| pack.id == "test-runtime").unwrap();
        let model = registry.iter().find(|pack| pack.id == "test-migan").unwrap();
        let cancel = std::sync::atomic::AtomicBool::new(false);
        vpaint_core::ai_models::install_bytes(
            &root,
            runtime,
            vpaint_core::ai_models::test_runtime_bytes(),
            true,
            &cancel,
        )
        .unwrap();
        vpaint_core::ai_models::install_bytes(
            &root,
            model,
            vpaint_core::ai_models::test_model_bytes(vpaint_core::ai_models::AiTask::Inpaint),
            true,
            &cancel,
        )
        .unwrap();
        let mut app = EditorApp::test_new(Document::new(2, 2));
        app.ai_store_root = root.clone();
        app.fill_installed_sidecar(vpaint_core::ai_models::AiTask::Inpaint);
        assert!(app.ai_tool_state.program.contains("runtime.bin"));
        assert!(app.ai_tool_state.eraser_model.contains("model.bin"));
        app.ai_tool_state.program = "/keep/manual".into();
        app.fill_installed_sidecar(vpaint_core::ai_models::AiTask::Inpaint);
        assert_eq!(app.ai_tool_state.program, "/keep/manual");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn denoise_apply_is_one_undo_and_keeps_size() {
        let mut app = EditorApp::test_new(Document::new(3, 3));
        app.doc.active_layer_mut().surface = Surface::new(3, 3, Rgba8::new(10, 20, 30, 255));
        app.ai_tool_state.strength = 0.4;
        app.apply_ai_restore(AiRestoreKind::Denoise);
        assert_eq!((app.doc.width(), app.doc.height()), (3, 3));
        assert!(app.history.can_undo());
        app.doc.restore(app.history.undo(&app.doc).unwrap());
        assert_eq!(
            app.doc.active_layer().surface.pixels(),
            Surface::new(3, 3, Rgba8::new(10, 20, 30, 255)).pixels()
        );
        assert!(!app.history.can_undo());
    }

    #[test]
    fn denoise_selection_leaves_the_outside_untouched() {
        let mut app = EditorApp::test_new(Document::new(6, 2));
        let mut surface = Surface::new(6, 2, Rgba8::new(128, 128, 128, 255));
        surface.set(vpaint_core::Point::new(1, 0), Rgba8::new(255, 0, 0, 255));
        surface.set(vpaint_core::Point::new(5, 0), Rgba8::new(0, 255, 0, 255));
        app.doc.active_layer_mut().surface = surface.clone();
        app.doc.set_selection(Some(vpaint_core::Selection::rectangle(
            6,
            2,
            vpaint_core::Rect::new(0, 0, 2, 2),
        )));
        app.ai_tool_state.strength = 1.0;
        app.apply_ai_restore(AiRestoreKind::Denoise);
        let out = &app.doc.active_layer().surface;
        assert_eq!(out.get(vpaint_core::Point::new(5, 0)).unwrap(), surface.get(vpaint_core::Point::new(5, 0)).unwrap());
        assert_ne!(
            out.get(vpaint_core::Point::new(1, 0)).unwrap(),
            surface.get(vpaint_core::Point::new(1, 0)).unwrap()
        );
    }

    #[test]
    fn fake_sidecar_copies_pixels_without_a_network() {
        let dir = std::env::temp_dir().join(format!("vpaint-ai-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let script = dir.join("fake-sidecar");
        std::fs::write(
            &script,
            "#!/bin/sh\ninput=\noutput=\nwhile [ $# -gt 0 ]; do\n  case \"$1\" in\n    --input) input=$2; shift 2;;\n    --output) output=$2; shift 2;;\n    *) shift;;\n  esac\ndone\ncp \"$input\" \"$output\"\n",
        )
        .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mut perms = std::fs::metadata(&script).unwrap().permissions();
            perms.set_mode(0o755);
            std::fs::set_permissions(&script, perms).unwrap();
        }
        let mut app = EditorApp::test_new(Document::new(2, 2));
        app.doc.active_layer_mut().surface = Surface::new(2, 2, Rgba8::new(9, 8, 7, 255));
        app.ai_tool_state.program = script.display().to_string();
        app.apply_ai_sidecar(
            "inpaint",
            &dir.join("local-migan.onnx").display().to_string(),
        );
        assert!(app.error.is_none(), "{:?}", app.error);
        assert_eq!(
            app.doc
                .active_layer()
                .surface
                .get(vpaint_core::Point::new(0, 0)),
            Some(Rgba8::new(9, 8, 7, 255))
        );
        assert!(app.history.can_undo());
        let _ = History::new(1);
        let _ = std::path::PathBuf::from(&app.ai_tool_state.program);
        let _ = std::fs::remove_dir_all(dir);
    }
}
