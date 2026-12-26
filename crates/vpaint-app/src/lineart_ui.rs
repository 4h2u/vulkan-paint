//! Dialogs for the Line Art category. Pixel math lives in `vpaint-core`.

use vpaint_core::EffectSpec;

use crate::app::EditorApp;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct XdogParams {
    pub(crate) sigma: f32,
    pub(crate) tau: f32,
    pub(crate) epsilon: f32,
    pub(crate) phi: f32,
    pub(crate) paper: u8,
}

impl Default for XdogParams {
    fn default() -> Self {
        Self {
            sigma: 1.2,
            tau: 0.98,
            epsilon: 0.0,
            phi: 8.0,
            paper: 0,
        }
    }
}

impl XdogParams {
    pub(crate) fn sanitized(self) -> Self {
        let spec = self.into_spec().sanitized();
        match spec {
            EffectSpec::XdogInk {
                sigma,
                tau,
                epsilon,
                phi,
                paper,
            } => Self {
                sigma,
                tau,
                epsilon,
                phi,
                paper,
            },
            _ => Self::default(),
        }
    }

    pub(crate) fn into_spec(self) -> EffectSpec {
        EffectSpec::XdogInk {
            sigma: self.sigma,
            tau: self.tau,
            epsilon: self.epsilon,
            phi: self.phi,
            paper: self.paper,
        }
    }

    fn comic() -> Self {
        Self {
            sigma: 1.0,
            tau: 0.97,
            epsilon: 0.0,
            phi: 16.0,
            paper: 0,
        }
    }

    fn soft() -> Self {
        Self {
            sigma: 1.8,
            tau: 0.94,
            epsilon: 0.01,
            phi: 3.0,
            paper: 1,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct SobelLineParams {
    pub(crate) strength: f32,
    pub(crate) threshold: f32,
    pub(crate) paper: u8,
}

impl Default for SobelLineParams {
    fn default() -> Self {
        Self {
            strength: 1.2,
            threshold: 0.12,
            paper: 0,
        }
    }
}

impl SobelLineParams {
    pub(crate) fn into_spec(self) -> EffectSpec {
        EffectSpec::SobelLines {
            strength: self.strength,
            threshold: self.threshold,
            paper: self.paper,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct HatchingParams {
    pub(crate) angle: f32,
    pub(crate) spacing: f32,
    pub(crate) thickness: f32,
    pub(crate) density: f32,
    pub(crate) cross: u8,
}

impl Default for HatchingParams {
    fn default() -> Self {
        Self {
            angle: 45.0,
            spacing: 5.0,
            thickness: 1.2,
            density: 0.85,
            cross: 0,
        }
    }
}

impl HatchingParams {
    pub(crate) fn into_spec(self) -> EffectSpec {
        EffectSpec::Hatching {
            angle: self.angle,
            spacing: self.spacing,
            thickness: self.thickness,
            density: self.density,
            cross: self.cross,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ContourParams {
    pub(crate) levels: u32,
    pub(crate) thickness: u32,
}

impl Default for ContourParams {
    fn default() -> Self {
        Self {
            levels: 5,
            thickness: 1,
        }
    }
}

impl ContourParams {
    pub(crate) fn into_spec(self) -> EffectSpec {
        EffectSpec::Contour {
            levels: self.levels,
            thickness: self.thickness,
        }
    }
}

impl EditorApp {
    pub(crate) fn open_xdog_dialog(&mut self) {
        self.xdog_params = XdogParams::default();
        self.show_xdog_dialog = true;
    }

    pub(crate) fn open_sobel_line_dialog(&mut self) {
        self.sobel_line_params = SobelLineParams::default();
        self.show_sobel_line_dialog = true;
    }

    pub(crate) fn open_hatching_dialog(&mut self) {
        self.hatching_params = HatchingParams::default();
        self.show_hatching_dialog = true;
    }

    pub(crate) fn open_contour_dialog(&mut self) {
        self.contour_params = ContourParams::default();
        self.show_contour_dialog = true;
    }

    pub(crate) fn show_lineart_dialogs(&mut self, ctx: &egui::Context) {
        if self.show_xdog_dialog {
            self.show_xdog_window(ctx);
        }
        if self.show_sobel_line_dialog {
            self.show_sobel_line_window(ctx);
        }
        if self.show_hatching_dialog {
            self.show_hatching_window(ctx);
        }
        if self.show_contour_dialog {
            self.show_contour_window(ctx);
        }
    }

    fn show_xdog_window(&mut self, ctx: &egui::Context) {
        let mut open = true;
        let mut apply = false;
        let mut cancel = false;
        let mut preset = None;
        egui::Window::new("XDoG Ink")
            .id(egui::Id::new("vpaint_effect_xdog_dialog"))
            .collapsible(false)
            .resizable(true)
            .min_size(egui::vec2(380.0, 220.0))
            .scroll(true)
            .open(&mut open)
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(ctx.screen_rect().center())
            .show(ctx, |ui| {
                ui.set_min_width(440.0);
                self.effect_preview_section(ui, self.xdog_params.into_spec());
                ui.separator();
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(&mut self.xdog_params.sigma, 0.4..=6.0)
                        .text("Radius")
                        .step_by(0.05)
                        .fixed_decimals(2),
                );
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(&mut self.xdog_params.tau, 0.8..=1.0)
                        .text("Sharpness")
                        .step_by(0.01)
                        .fixed_decimals(2),
                );
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(&mut self.xdog_params.epsilon, -0.05..=0.1)
                        .text("Threshold")
                        .step_by(0.005)
                        .fixed_decimals(3),
                );
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(&mut self.xdog_params.phi, 0.5..=20.0)
                        .text("Contrast")
                        .step_by(0.1)
                        .fixed_decimals(1),
                );
                let mut keep = self.xdog_params.paper != 0;
                if ui
                    .checkbox(&mut keep, "Keep source colour (off = white paper)")
                    .changed()
                {
                    self.xdog_params.paper = u8::from(keep);
                }
                ui.label("Difference of two blurs, soft step. Alpha is copied.");
                ui.horizontal(|ui| {
                    if crate::theme::button(ui, "Comic").clicked() {
                        preset = Some(XdogParams::comic());
                    }
                    if crate::theme::button(ui, "Soft").clicked() {
                        preset = Some(XdogParams::soft());
                    }
                    if crate::theme::button(ui, "Reset").clicked() {
                        preset = Some(XdogParams::default());
                    }
                });
                dialog_actions(ui, &mut apply, &mut cancel);
            });
        if let Some(next) = preset {
            self.xdog_params = next;
        }
        self.finish_lineart_dialog(open, apply, cancel, LineartWhich::Xdog);
    }

    fn show_sobel_line_window(&mut self, ctx: &egui::Context) {
        let mut open = true;
        let mut apply = false;
        let mut cancel = false;
        egui::Window::new("Sobel Lines")
            .id(egui::Id::new("vpaint_effect_sobel_lines_dialog"))
            .collapsible(false)
            .resizable(true)
            .scroll(true)
            .open(&mut open)
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(ctx.screen_rect().center())
            .show(ctx, |ui| {
                ui.set_min_width(420.0);
                self.effect_preview_section(ui, self.sobel_line_params.into_spec());
                ui.separator();
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(&mut self.sobel_line_params.strength, 0.0..=4.0)
                        .text("Strength")
                        .step_by(0.05)
                        .fixed_decimals(2),
                );
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(&mut self.sobel_line_params.threshold, 0.0..=1.0)
                        .text("Threshold")
                        .step_by(0.01)
                        .fixed_decimals(2),
                );
                let mut keep = self.sobel_line_params.paper != 0;
                if ui
                    .checkbox(&mut keep, "Keep source colour (off = white paper)")
                    .changed()
                {
                    self.sobel_line_params.paper = u8::from(keep);
                }
                ui.label("Sobel magnitude on luma. Strength 0 is unchanged.");
                dialog_actions(ui, &mut apply, &mut cancel);
            });
        self.finish_lineart_dialog(open, apply, cancel, LineartWhich::Sobel);
    }

    fn show_hatching_window(&mut self, ctx: &egui::Context) {
        let mut open = true;
        let mut apply = false;
        let mut cancel = false;
        egui::Window::new("Hatching")
            .id(egui::Id::new("vpaint_effect_hatching_dialog"))
            .collapsible(false)
            .resizable(true)
            .scroll(true)
            .open(&mut open)
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(ctx.screen_rect().center())
            .show(ctx, |ui| {
                ui.set_min_width(420.0);
                self.effect_preview_section(ui, self.hatching_params.into_spec());
                ui.separator();
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(&mut self.hatching_params.angle, -180.0..=180.0)
                        .text("Angle")
                        .step_by(1.0)
                        .fixed_decimals(0),
                );
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(&mut self.hatching_params.spacing, 2.0..=16.0)
                        .text("Spacing")
                        .step_by(0.5)
                        .fixed_decimals(1),
                );
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(&mut self.hatching_params.thickness, 1.0..=3.0)
                        .text("Thickness")
                        .step_by(0.1)
                        .fixed_decimals(1),
                );
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(&mut self.hatching_params.density, 0.0..=1.0)
                        .text("Density")
                        .step_by(0.01)
                        .fixed_decimals(2),
                );
                let mut cross = self.hatching_params.cross != 0;
                if ui.checkbox(&mut cross, "Cross-hatch").changed() {
                    self.hatching_params.cross = u8::from(cross);
                }
                ui.horizontal(|ui| {
                    if crate::theme::button(ui, "45°").clicked() {
                        self.hatching_params.angle = 45.0;
                        self.hatching_params.cross = 0;
                    }
                    if crate::theme::button(ui, "Cross").clicked() {
                        self.hatching_params.cross = 1;
                    }
                });
                ui.label("Dark areas get more strokes. White paper.");
                dialog_actions(ui, &mut apply, &mut cancel);
            });
        self.finish_lineart_dialog(open, apply, cancel, LineartWhich::Hatching);
    }

    fn show_contour_window(&mut self, ctx: &egui::Context) {
        let mut open = true;
        let mut apply = false;
        let mut cancel = false;
        egui::Window::new("Contour")
            .id(egui::Id::new("vpaint_effect_contour_dialog"))
            .collapsible(false)
            .resizable(true)
            .scroll(true)
            .open(&mut open)
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(ctx.screen_rect().center())
            .show(ctx, |ui| {
                ui.set_min_width(400.0);
                self.effect_preview_section(ui, self.contour_params.into_spec());
                ui.separator();
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(&mut self.contour_params.levels, 2..=12)
                        .text("Levels")
                        .step_by(1.0),
                );
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(&mut self.contour_params.thickness, 1..=3)
                        .text("Thickness")
                        .step_by(1.0),
                );
                ui.label("A line where neighbouring luminance bands differ.");
                dialog_actions(ui, &mut apply, &mut cancel);
            });
        self.finish_lineart_dialog(open, apply, cancel, LineartWhich::Contour);
    }

    fn finish_lineart_dialog(
        &mut self,
        open: bool,
        apply: bool,
        cancel: bool,
        which: LineartWhich,
    ) {
        if apply {
            let spec = match which {
                LineartWhich::Xdog => self.xdog_params.sanitized().into_spec(),
                LineartWhich::Sobel => self.sobel_line_params.into_spec(),
                LineartWhich::Hatching => self.hatching_params.into_spec(),
                LineartWhich::Contour => self.contour_params.into_spec(),
            };
            self.close_lineart(which);
            self.apply_effect_to_active_layer(spec);
        } else if cancel || !open {
            self.close_lineart(which);
        }
    }

    fn close_lineart(&mut self, which: LineartWhich) {
        match which {
            LineartWhich::Xdog => self.show_xdog_dialog = false,
            LineartWhich::Sobel => self.show_sobel_line_dialog = false,
            LineartWhich::Hatching => self.show_hatching_dialog = false,
            LineartWhich::Contour => self.show_contour_dialog = false,
        }
    }
}

enum LineartWhich {
    Xdog,
    Sobel,
    Hatching,
    Contour,
}

fn dialog_actions(ui: &mut egui::Ui, apply: &mut bool, cancel: &mut bool) {
    if ui.input(|input| input.key_pressed(egui::Key::Escape)) {
        *cancel = true;
    }
    ui.horizontal(|ui| {
        if crate::theme::button(ui, "Apply").clicked() {
            *apply = true;
        }
        if crate::theme::button(ui, "Cancel").clicked() {
            *cancel = true;
        }
    });
}
