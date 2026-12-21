//! Dialogs for the still-image glitch effects.
//!
//! Defaults are the neon-portrait values. `subtle()` is the lighter preset.
//! Identity parameters apply no undo step, matching the other effect dialogs.

use eframe::egui;

use vpaint_core::glitch_effects::{
    BITCRUSH_DEFAULT_AMOUNT, BITCRUSH_DEFAULT_MASK, BITCRUSH_DEFAULT_SHIFT_B,
    BITCRUSH_DEFAULT_SHIFT_G, BITCRUSH_DEFAULT_SHIFT_R, BITCRUSH_DEFAULT_XOR_X,
    BITCRUSH_DEFAULT_XOR_Y, BITCRUSH_MAX_SHIFT, CHROMA_BLEED_DEFAULT_RADIUS,
    CHROMA_BLEED_DEFAULT_SUBSAMPLE, CHROMA_BLEED_MAX_RADIUS, DROPOUT_DEFAULT_BARS,
    DROPOUT_DEFAULT_CHANCE, DROPOUT_DEFAULT_MODE, DROPOUT_DEFAULT_SEED, DROPOUT_DEFAULT_WIDTH,
    DROPOUT_MAX_BARS, DROPOUT_MAX_WIDTH, ECHO_DEFAULT_COUNT, ECHO_DEFAULT_DECAY, ECHO_DEFAULT_DX,
    ECHO_DEFAULT_DY, ECHO_MAX_COUNT, ECHO_MAX_OFFSET, EDGE_DISPLACE_DEFAULT_AMOUNT,
    EDGE_DISPLACE_DEFAULT_AXIS, EDGE_DISPLACE_DEFAULT_SHIFT, EDGE_DISPLACE_DEFAULT_THRESHOLD,
    EDGE_DISPLACE_MAX_AMOUNT, EDGE_DISPLACE_MAX_SHIFT, HIGHLIGHT_STREAK_DEFAULT_AXIS,
    HIGHLIGHT_STREAK_DEFAULT_DECAY, HIGHLIGHT_STREAK_DEFAULT_LENGTH,
    HIGHLIGHT_STREAK_DEFAULT_THRESHOLD, HIGHLIGHT_STREAK_MAX_LENGTH, MACROBLOCK_DEFAULT_AMOUNT,
    MACROBLOCK_DEFAULT_CELL, MACROBLOCK_DEFAULT_CHANCE, MACROBLOCK_DEFAULT_SEED,
    MACROBLOCK_MAX_AMOUNT, MACROBLOCK_MAX_CELL, MACROBLOCK_MIN_CELL, PIXEL_SORT_DEFAULT_AMOUNT,
    PIXEL_SORT_DEFAULT_DIRECTION, PIXEL_SORT_DEFAULT_HI, PIXEL_SORT_DEFAULT_LO,
    PIXEL_SORT_DEFAULT_MODE, RGB_SPLIT_DEFAULT_BX, RGB_SPLIT_DEFAULT_BY, RGB_SPLIT_DEFAULT_GX,
    RGB_SPLIT_DEFAULT_GY, RGB_SPLIT_DEFAULT_RX, RGB_SPLIT_DEFAULT_RY, RGB_SPLIT_MAX,
    TRACKING_DEFAULT_AMOUNT, TRACKING_DEFAULT_BAND, TRACKING_DEFAULT_BAR, TRACKING_DEFAULT_CHANCE,
    TRACKING_DEFAULT_SEED, TRACKING_DEFAULT_SKEW, TRACKING_DEFAULT_WRAP, TRACKING_MAX_AMOUNT,
    TRACKING_MAX_BAND, TRACKING_MAX_BAR, TRACKING_MAX_SKEW, TRACKING_MIN_BAND,
};
use vpaint_core::{EffectSpec, blend_amount_byte};

use crate::app::EditorApp;
use crate::effects::{EffectDialogClick, effect_dialog_buttons, effect_dialog_frame};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct HighlightStreakParams {
    pub(crate) length: u32,
    pub(crate) threshold: u8,
    pub(crate) decay: u8,
    pub(crate) axis: u32,
}

impl Default for HighlightStreakParams {
    fn default() -> Self {
        Self {
            length: HIGHLIGHT_STREAK_DEFAULT_LENGTH,
            threshold: HIGHLIGHT_STREAK_DEFAULT_THRESHOLD,
            decay: HIGHLIGHT_STREAK_DEFAULT_DECAY,
            axis: HIGHLIGHT_STREAK_DEFAULT_AXIS,
        }
    }
}

impl HighlightStreakParams {
    pub(crate) fn subtle() -> Self {
        Self {
            length: 8,
            threshold: 240,
            decay: 160,
            axis: 2,
        }
    }

    pub(crate) fn is_noop(&self) -> bool {
        self.length == 0 || self.decay == 0
    }

    pub(crate) fn into_spec(self) -> EffectSpec {
        EffectSpec::HighlightStreak {
            length: self.length,
            threshold: self.threshold,
            decay: self.decay,
            axis: self.axis,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct PixelSortParams {
    pub(crate) lo: u8,
    pub(crate) hi: u8,
    pub(crate) direction: u32,
    pub(crate) mode: u32,
    pub(crate) amount: f32,
}

impl Default for PixelSortParams {
    fn default() -> Self {
        Self {
            lo: PIXEL_SORT_DEFAULT_LO,
            hi: PIXEL_SORT_DEFAULT_HI,
            direction: PIXEL_SORT_DEFAULT_DIRECTION,
            mode: PIXEL_SORT_DEFAULT_MODE,
            amount: PIXEL_SORT_DEFAULT_AMOUNT,
        }
    }
}

impl PixelSortParams {
    pub(crate) fn subtle() -> Self {
        Self {
            lo: 0,
            hi: 230,
            direction: 1,
            mode: 1,
            amount: 0.45,
        }
    }

    pub(crate) fn is_noop(&self) -> bool {
        blend_amount_byte(self.amount) == 0
    }

    pub(crate) fn into_spec(self) -> EffectSpec {
        EffectSpec::PixelSort {
            lo: self.lo,
            hi: self.hi,
            direction: self.direction,
            mode: self.mode,
            amount: self.amount,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct TrackingTearParams {
    pub(crate) band: u32,
    pub(crate) chance: u8,
    pub(crate) amount: u32,
    pub(crate) bar: u8,
    pub(crate) skew: u8,
    pub(crate) wrap: u8,
    pub(crate) seed: u32,
}

impl Default for TrackingTearParams {
    fn default() -> Self {
        Self {
            band: TRACKING_DEFAULT_BAND,
            chance: TRACKING_DEFAULT_CHANCE,
            amount: TRACKING_DEFAULT_AMOUNT,
            bar: TRACKING_DEFAULT_BAR,
            skew: TRACKING_DEFAULT_SKEW,
            wrap: TRACKING_DEFAULT_WRAP,
            seed: TRACKING_DEFAULT_SEED,
        }
    }
}

impl TrackingTearParams {
    pub(crate) fn subtle() -> Self {
        Self {
            band: 8,
            chance: 16,
            amount: 12,
            bar: 1,
            skew: 1,
            wrap: 0,
            seed: 1,
        }
    }

    pub(crate) fn is_noop(&self) -> bool {
        self.chance == 0
    }

    pub(crate) fn into_spec(self) -> EffectSpec {
        EffectSpec::TrackingTear {
            band: self.band,
            chance: self.chance,
            amount: self.amount,
            bar: self.bar,
            skew: self.skew,
            wrap: self.wrap,
            seed: self.seed,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct RgbSplitParams {
    pub(crate) rx: i32,
    pub(crate) ry: i32,
    pub(crate) gx: i32,
    pub(crate) gy: i32,
    pub(crate) bx: i32,
    pub(crate) by: i32,
}

impl Default for RgbSplitParams {
    fn default() -> Self {
        Self {
            rx: RGB_SPLIT_DEFAULT_RX,
            ry: RGB_SPLIT_DEFAULT_RY,
            gx: RGB_SPLIT_DEFAULT_GX,
            gy: RGB_SPLIT_DEFAULT_GY,
            bx: RGB_SPLIT_DEFAULT_BX,
            by: RGB_SPLIT_DEFAULT_BY,
        }
    }
}

impl RgbSplitParams {
    pub(crate) fn subtle() -> Self {
        Self {
            rx: -2,
            ry: 1,
            gx: 0,
            gy: 0,
            bx: 2,
            by: -1,
        }
    }

    pub(crate) fn is_noop(&self) -> bool {
        self.rx == 0 && self.ry == 0 && self.gx == 0 && self.gy == 0 && self.bx == 0 && self.by == 0
    }

    pub(crate) fn into_spec(self) -> EffectSpec {
        EffectSpec::RgbSplit {
            rx: self.rx,
            ry: self.ry,
            gx: self.gx,
            gy: self.gy,
            bx: self.bx,
            by: self.by,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ChromaBleedParams {
    pub(crate) radius: u32,
    pub(crate) subsample: u8,
}

impl Default for ChromaBleedParams {
    fn default() -> Self {
        Self {
            radius: CHROMA_BLEED_DEFAULT_RADIUS,
            subsample: CHROMA_BLEED_DEFAULT_SUBSAMPLE,
        }
    }
}

impl ChromaBleedParams {
    pub(crate) fn subtle() -> Self {
        Self {
            radius: 2,
            subsample: 0,
        }
    }

    pub(crate) fn is_noop(&self) -> bool {
        self.radius == 0 && self.subsample == 0
    }

    pub(crate) fn into_spec(self) -> EffectSpec {
        EffectSpec::ChromaBleed {
            radius: self.radius,
            subsample: self.subsample,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct EchoTrailParams {
    pub(crate) dx: i32,
    pub(crate) dy: i32,
    pub(crate) count: u32,
    pub(crate) decay: u8,
}

impl Default for EchoTrailParams {
    fn default() -> Self {
        Self {
            dx: ECHO_DEFAULT_DX,
            dy: ECHO_DEFAULT_DY,
            count: ECHO_DEFAULT_COUNT,
            decay: ECHO_DEFAULT_DECAY,
        }
    }
}

impl EchoTrailParams {
    pub(crate) fn subtle() -> Self {
        Self {
            dx: 0,
            dy: 2,
            count: 2,
            decay: 120,
        }
    }

    pub(crate) fn is_noop(&self) -> bool {
        self.count == 0 || self.decay == 0 || (self.dx == 0 && self.dy == 0)
    }

    pub(crate) fn into_spec(self) -> EffectSpec {
        EffectSpec::EchoTrail {
            dx: self.dx,
            dy: self.dy,
            count: self.count,
            decay: self.decay,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct EdgeDisplaceParams {
    pub(crate) amount: u32,
    pub(crate) threshold: u8,
    pub(crate) max_shift: u32,
    pub(crate) axis: u32,
}

impl Default for EdgeDisplaceParams {
    fn default() -> Self {
        Self {
            amount: EDGE_DISPLACE_DEFAULT_AMOUNT,
            threshold: EDGE_DISPLACE_DEFAULT_THRESHOLD,
            max_shift: EDGE_DISPLACE_DEFAULT_SHIFT,
            axis: EDGE_DISPLACE_DEFAULT_AXIS,
        }
    }
}

impl EdgeDisplaceParams {
    pub(crate) fn subtle() -> Self {
        Self {
            amount: 3,
            threshold: 48,
            max_shift: 4,
            axis: 2,
        }
    }

    pub(crate) fn is_noop(&self) -> bool {
        self.amount == 0 || self.max_shift == 0
    }

    pub(crate) fn into_spec(self) -> EffectSpec {
        EffectSpec::EdgeDisplace {
            amount: self.amount,
            threshold: self.threshold,
            max_shift: self.max_shift,
            axis: self.axis,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct MacroblockCopyParams {
    pub(crate) cell: u32,
    pub(crate) chance: u8,
    pub(crate) amount: u32,
    pub(crate) seed: u32,
}

impl Default for MacroblockCopyParams {
    fn default() -> Self {
        Self {
            cell: MACROBLOCK_DEFAULT_CELL,
            chance: MACROBLOCK_DEFAULT_CHANCE,
            amount: MACROBLOCK_DEFAULT_AMOUNT,
            seed: MACROBLOCK_DEFAULT_SEED,
        }
    }
}

impl MacroblockCopyParams {
    pub(crate) fn subtle() -> Self {
        Self {
            cell: 8,
            chance: 8,
            amount: 1,
            seed: 1,
        }
    }

    pub(crate) fn is_noop(&self) -> bool {
        self.chance == 0 || self.amount == 0
    }

    pub(crate) fn into_spec(self) -> EffectSpec {
        EffectSpec::MacroblockCopy {
            cell: self.cell,
            chance: self.chance,
            amount: self.amount,
            seed: self.seed,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct BitCrushParams {
    pub(crate) shift_r: u8,
    pub(crate) shift_g: u8,
    pub(crate) shift_b: u8,
    pub(crate) mask: u8,
    pub(crate) xor_x: u8,
    pub(crate) xor_y: u8,
    pub(crate) amount: f32,
}

impl Default for BitCrushParams {
    fn default() -> Self {
        Self {
            shift_r: BITCRUSH_DEFAULT_SHIFT_R,
            shift_g: BITCRUSH_DEFAULT_SHIFT_G,
            shift_b: BITCRUSH_DEFAULT_SHIFT_B,
            mask: BITCRUSH_DEFAULT_MASK,
            xor_x: BITCRUSH_DEFAULT_XOR_X,
            xor_y: BITCRUSH_DEFAULT_XOR_Y,
            amount: BITCRUSH_DEFAULT_AMOUNT,
        }
    }
}

impl BitCrushParams {
    pub(crate) fn subtle() -> Self {
        Self {
            shift_r: 1,
            shift_g: 0,
            shift_b: 0,
            mask: 7,
            xor_x: 1,
            xor_y: 0,
            amount: 0.35,
        }
    }

    pub(crate) fn is_noop(&self) -> bool {
        blend_amount_byte(self.amount) == 0
    }

    pub(crate) fn into_spec(self) -> EffectSpec {
        EffectSpec::BitCrush {
            shift_r: self.shift_r,
            shift_g: self.shift_g,
            shift_b: self.shift_b,
            mask: self.mask,
            xor_x: self.xor_x,
            xor_y: self.xor_y,
            amount: self.amount,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct SignalDropoutParams {
    pub(crate) chance: u8,
    pub(crate) max_bars: u8,
    pub(crate) max_width: u32,
    pub(crate) mode: u32,
    pub(crate) seed: u32,
    pub(crate) axis: u32,
}

impl Default for SignalDropoutParams {
    fn default() -> Self {
        Self {
            chance: DROPOUT_DEFAULT_CHANCE,
            max_bars: DROPOUT_DEFAULT_BARS,
            max_width: DROPOUT_DEFAULT_WIDTH,
            mode: DROPOUT_DEFAULT_MODE,
            seed: DROPOUT_DEFAULT_SEED,
            axis: 0,
        }
    }
}

impl SignalDropoutParams {
    pub(crate) fn subtle() -> Self {
        Self {
            chance: 8,
            max_bars: 1,
            max_width: 24,
            mode: 3,
            seed: 1,
            axis: 0,
        }
    }

    pub(crate) fn is_noop(&self) -> bool {
        self.chance == 0
    }

    pub(crate) fn into_spec(self) -> EffectSpec {
        EffectSpec::SignalDropout {
            chance: self.chance,
            max_bars: self.max_bars,
            max_width: self.max_width,
            mode: self.mode,
            seed: self.seed,
            axis: self.axis,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct GlitchDialogs {
    pub(crate) show_highlight: bool,
    pub(crate) highlight: HighlightStreakParams,
    pub(crate) show_pixel_sort: bool,
    pub(crate) pixel_sort: PixelSortParams,
    pub(crate) show_tracking: bool,
    pub(crate) tracking: TrackingTearParams,
    pub(crate) show_rgb_split: bool,
    pub(crate) rgb_split: RgbSplitParams,
    pub(crate) show_chroma: bool,
    pub(crate) chroma: ChromaBleedParams,
    pub(crate) show_echo: bool,
    pub(crate) echo: EchoTrailParams,
    pub(crate) show_edge: bool,
    pub(crate) edge: EdgeDisplaceParams,
    pub(crate) show_macro: bool,
    pub(crate) macroblock: MacroblockCopyParams,
    pub(crate) show_crush: bool,
    pub(crate) crush: BitCrushParams,
    pub(crate) show_dropout: bool,
    pub(crate) dropout: SignalDropoutParams,
}

impl Default for GlitchDialogs {
    fn default() -> Self {
        Self {
            show_highlight: false,
            highlight: HighlightStreakParams::default(),
            show_pixel_sort: false,
            pixel_sort: PixelSortParams::default(),
            show_tracking: false,
            tracking: TrackingTearParams::default(),
            show_rgb_split: false,
            rgb_split: RgbSplitParams::default(),
            show_chroma: false,
            chroma: ChromaBleedParams::default(),
            show_echo: false,
            echo: EchoTrailParams::default(),
            show_edge: false,
            edge: EdgeDisplaceParams::default(),
            show_macro: false,
            macroblock: MacroblockCopyParams::default(),
            show_crush: false,
            crush: BitCrushParams::default(),
            show_dropout: false,
            dropout: SignalDropoutParams::default(),
        }
    }
}

impl GlitchDialogs {
    pub(crate) fn any_open(&self) -> bool {
        self.show_highlight
            || self.show_pixel_sort
            || self.show_tracking
            || self.show_rgb_split
            || self.show_chroma
            || self.show_echo
            || self.show_edge
            || self.show_macro
            || self.show_crush
            || self.show_dropout
    }

    pub(crate) fn close_all(&mut self) {
        self.show_highlight = false;
        self.show_pixel_sort = false;
        self.show_tracking = false;
        self.show_rgb_split = false;
        self.show_chroma = false;
        self.show_echo = false;
        self.show_edge = false;
        self.show_macro = false;
        self.show_crush = false;
        self.show_dropout = false;
    }
}

impl EditorApp {
    pub(crate) fn open_highlight_streak_dialog(&mut self) {
        self.glitch_dialogs.highlight = HighlightStreakParams::default();
        self.glitch_dialogs.show_highlight = true;
    }

    pub(crate) fn open_pixel_sort_dialog(&mut self) {
        self.glitch_dialogs.pixel_sort = PixelSortParams::default();
        self.glitch_dialogs.show_pixel_sort = true;
    }

    pub(crate) fn open_tracking_tear_dialog(&mut self) {
        self.glitch_dialogs.tracking = TrackingTearParams::default();
        self.glitch_dialogs.show_tracking = true;
    }

    pub(crate) fn open_rgb_split_dialog(&mut self) {
        self.glitch_dialogs.rgb_split = RgbSplitParams::default();
        self.glitch_dialogs.show_rgb_split = true;
    }

    pub(crate) fn open_chroma_bleed_dialog(&mut self) {
        self.glitch_dialogs.chroma = ChromaBleedParams::default();
        self.glitch_dialogs.show_chroma = true;
    }

    pub(crate) fn open_echo_trail_dialog(&mut self) {
        self.glitch_dialogs.echo = EchoTrailParams::default();
        self.glitch_dialogs.show_echo = true;
    }

    pub(crate) fn open_edge_displace_dialog(&mut self) {
        self.glitch_dialogs.edge = EdgeDisplaceParams::default();
        self.glitch_dialogs.show_edge = true;
    }

    pub(crate) fn open_macroblock_dialog(&mut self) {
        self.glitch_dialogs.macroblock = MacroblockCopyParams::default();
        self.glitch_dialogs.show_macro = true;
    }

    pub(crate) fn open_bit_crush_dialog(&mut self) {
        self.glitch_dialogs.crush = BitCrushParams::default();
        self.glitch_dialogs.show_crush = true;
    }

    pub(crate) fn open_signal_dropout_dialog(&mut self) {
        self.glitch_dialogs.dropout = SignalDropoutParams::default();
        self.glitch_dialogs.show_dropout = true;
    }

    pub(crate) fn show_glitch_dialogs(&mut self, ctx: &egui::Context) {
        self.show_highlight_window(ctx);
        self.show_pixel_sort_window(ctx);
        self.show_tracking_window(ctx);
        self.show_rgb_split_window(ctx);
        self.show_chroma_window(ctx);
        self.show_echo_window(ctx);
        self.show_edge_window(ctx);
        self.show_macro_window(ctx);
        self.show_crush_window(ctx);
        self.show_dropout_window(ctx);
    }

    fn show_highlight_window(&mut self, ctx: &egui::Context) {
        if !self.glitch_dialogs.show_highlight {
            return;
        }
        let (apply, close) = effect_dialog_frame(
            ctx,
            "Highlight Streak",
            "vpaint_effect_highlight_streak",
            |ui| {
                self.effect_layer_caption(ui);
                self.effect_preview_section(ui, self.glitch_dialogs.highlight.into_spec());
                ui.separator();
                ui.add(
                    egui::Slider::new(
                        &mut self.glitch_dialogs.highlight.length,
                        0..=HIGHLIGHT_STREAK_MAX_LENGTH,
                    )
                    .text("Length"),
                );
                ui.add(
                    egui::Slider::new(&mut self.glitch_dialogs.highlight.threshold, 0..=255)
                        .text("Threshold"),
                );
                ui.add(
                    egui::Slider::new(&mut self.glitch_dialogs.highlight.decay, 0..=255)
                        .text("Decay"),
                );
                ui.add(
                    egui::Slider::new(&mut self.glitch_dialogs.highlight.axis, 0..=3).text("Axis"),
                );
                ui.label("0 +Y, 1 -Y, 2 both vertical, 3 both horizontal. Length 0 or decay 0 is unchanged.");
                if crate::theme::button(ui, "Subtle").clicked() {
                    self.glitch_dialogs.highlight = HighlightStreakParams::subtle();
                }
                match effect_dialog_buttons(ui) {
                    EffectDialogClick::Reset => {
                        self.glitch_dialogs.highlight = HighlightStreakParams::default();
                        (false, false)
                    }
                    EffectDialogClick::Apply => (true, false),
                    EffectDialogClick::Cancel => (false, true),
                    EffectDialogClick::None => (false, false),
                }
            },
        );
        if apply && !self.glitch_dialogs.highlight.is_noop() {
            let spec = self.glitch_dialogs.highlight.into_spec();
            self.glitch_dialogs.show_highlight = false;
            self.apply_effect_to_active_layer(spec);
        } else if apply || close {
            self.glitch_dialogs.show_highlight = false;
        }
    }

    fn show_pixel_sort_window(&mut self, ctx: &egui::Context) {
        if !self.glitch_dialogs.show_pixel_sort {
            return;
        }
        let (apply, close) = effect_dialog_frame(
            ctx,
            "Pixel Sort",
            "vpaint_effect_pixel_sort",
            |ui| {
                self.effect_layer_caption(ui);
                self.effect_preview_section(ui, self.glitch_dialogs.pixel_sort.into_spec());
                ui.separator();
                ui.add(
                    egui::Slider::new(&mut self.glitch_dialogs.pixel_sort.lo, 0..=255).text("Low"),
                );
                ui.add(
                    egui::Slider::new(&mut self.glitch_dialogs.pixel_sort.hi, 0..=255).text("High"),
                );
                ui.add(
                    egui::Slider::new(&mut self.glitch_dialogs.pixel_sort.direction, 0..=1)
                        .text("Direction"),
                );
                ui.add(
                    egui::Slider::new(&mut self.glitch_dialogs.pixel_sort.mode, 0..=1).text("Mode"),
                );
                ui.add(
                    egui::Slider::new(&mut self.glitch_dialogs.pixel_sort.amount, 0.0..=1.0)
                        .text("Amount"),
                );
                ui.label("Direction 1 sorts columns. Mode 1 sorts luma at or above High. Amount 0 is unchanged. CPU only.");
                if crate::theme::button(ui, "Subtle").clicked() {
                    self.glitch_dialogs.pixel_sort = PixelSortParams::subtle();
                }
                match effect_dialog_buttons(ui) {
                    EffectDialogClick::Reset => {
                        self.glitch_dialogs.pixel_sort = PixelSortParams::default();
                        (false, false)
                    }
                    EffectDialogClick::Apply => (true, false),
                    EffectDialogClick::Cancel => (false, true),
                    EffectDialogClick::None => (false, false),
                }
            },
        );
        if apply && !self.glitch_dialogs.pixel_sort.is_noop() {
            let spec = self.glitch_dialogs.pixel_sort.into_spec();
            self.glitch_dialogs.show_pixel_sort = false;
            self.apply_effect_to_active_layer(spec);
        } else if apply || close {
            self.glitch_dialogs.show_pixel_sort = false;
        }
    }

    fn show_tracking_window(&mut self, ctx: &egui::Context) {
        if !self.glitch_dialogs.show_tracking {
            return;
        }
        let (apply, close) =
            effect_dialog_frame(ctx, "Tracking Tear", "vpaint_effect_tracking_tear", |ui| {
                self.effect_layer_caption(ui);
                self.effect_preview_section(ui, self.glitch_dialogs.tracking.into_spec());
                ui.separator();
                ui.add(
                    egui::Slider::new(
                        &mut self.glitch_dialogs.tracking.band,
                        TRACKING_MIN_BAND..=TRACKING_MAX_BAND,
                    )
                    .text("Band"),
                );
                ui.add(
                    egui::Slider::new(&mut self.glitch_dialogs.tracking.chance, 0..=255)
                        .text("Chance"),
                );
                ui.add(
                    egui::Slider::new(
                        &mut self.glitch_dialogs.tracking.amount,
                        0..=TRACKING_MAX_AMOUNT,
                    )
                    .text("Shift"),
                );
                ui.add(
                    egui::Slider::new(&mut self.glitch_dialogs.tracking.bar, 0..=TRACKING_MAX_BAR)
                        .text("Bar"),
                );
                ui.add(
                    egui::Slider::new(
                        &mut self.glitch_dialogs.tracking.skew,
                        0..=TRACKING_MAX_SKEW,
                    )
                    .text("Skew"),
                );
                ui.add(
                    egui::Slider::new(&mut self.glitch_dialogs.tracking.wrap, 0..=1).text("Wrap"),
                );
                ui.add(
                    egui::DragValue::new(&mut self.glitch_dialogs.tracking.seed).prefix("Seed "),
                );
                ui.label("Chance 0 is unchanged. Only some bands tear, unlike Slice.");
                if crate::theme::button(ui, "Subtle").clicked() {
                    self.glitch_dialogs.tracking = TrackingTearParams::subtle();
                }
                match effect_dialog_buttons(ui) {
                    EffectDialogClick::Reset => {
                        self.glitch_dialogs.tracking = TrackingTearParams::default();
                        (false, false)
                    }
                    EffectDialogClick::Apply => (true, false),
                    EffectDialogClick::Cancel => (false, true),
                    EffectDialogClick::None => (false, false),
                }
            });
        if apply && !self.glitch_dialogs.tracking.is_noop() {
            let spec = self.glitch_dialogs.tracking.into_spec();
            self.glitch_dialogs.show_tracking = false;
            self.apply_effect_to_active_layer(spec);
        } else if apply || close {
            self.glitch_dialogs.show_tracking = false;
        }
    }

    fn show_rgb_split_window(&mut self, ctx: &egui::Context) {
        if !self.glitch_dialogs.show_rgb_split {
            return;
        }
        let (apply, close) = effect_dialog_frame(
            ctx,
            "RGB Split",
            "vpaint_effect_rgb_split",
            |ui| {
                self.effect_layer_caption(ui);
                self.effect_preview_section(ui, self.glitch_dialogs.rgb_split.into_spec());
                ui.separator();
                let range = -RGB_SPLIT_MAX..=RGB_SPLIT_MAX;
                ui.add(
                    egui::Slider::new(&mut self.glitch_dialogs.rgb_split.rx, range.clone())
                        .text("Red X"),
                );
                ui.add(
                    egui::Slider::new(&mut self.glitch_dialogs.rgb_split.ry, range.clone())
                        .text("Red Y"),
                );
                ui.add(
                    egui::Slider::new(&mut self.glitch_dialogs.rgb_split.gx, range.clone())
                        .text("Green X"),
                );
                ui.add(
                    egui::Slider::new(&mut self.glitch_dialogs.rgb_split.gy, range.clone())
                        .text("Green Y"),
                );
                ui.add(
                    egui::Slider::new(&mut self.glitch_dialogs.rgb_split.bx, range.clone())
                        .text("Blue X"),
                );
                ui.add(
                    egui::Slider::new(&mut self.glitch_dialogs.rgb_split.by, range).text("Blue Y"),
                );
                ui.label("Positive offset samples that channel from the right or below. All zeros is unchanged.");
                if crate::theme::button(ui, "Subtle").clicked() {
                    self.glitch_dialogs.rgb_split = RgbSplitParams::subtle();
                }
                match effect_dialog_buttons(ui) {
                    EffectDialogClick::Reset => {
                        self.glitch_dialogs.rgb_split = RgbSplitParams::default();
                        (false, false)
                    }
                    EffectDialogClick::Apply => (true, false),
                    EffectDialogClick::Cancel => (false, true),
                    EffectDialogClick::None => (false, false),
                }
            },
        );
        if apply && !self.glitch_dialogs.rgb_split.is_noop() {
            let spec = self.glitch_dialogs.rgb_split.into_spec();
            self.glitch_dialogs.show_rgb_split = false;
            self.apply_effect_to_active_layer(spec);
        } else if apply || close {
            self.glitch_dialogs.show_rgb_split = false;
        }
    }

    fn show_chroma_window(&mut self, ctx: &egui::Context) {
        if !self.glitch_dialogs.show_chroma {
            return;
        }
        let (apply, close) =
            effect_dialog_frame(ctx, "Chroma Bleed", "vpaint_effect_chroma_bleed", |ui| {
                self.effect_layer_caption(ui);
                self.effect_preview_section(ui, self.glitch_dialogs.chroma.into_spec());
                ui.separator();
                ui.add(
                    egui::Slider::new(
                        &mut self.glitch_dialogs.chroma.radius,
                        0..=CHROMA_BLEED_MAX_RADIUS,
                    )
                    .text("Radius"),
                );
                ui.add(
                    egui::Slider::new(&mut self.glitch_dialogs.chroma.subsample, 0..=1)
                        .text("Pair"),
                );
                ui.label(
                    "Luma stays put. Radius 0 and pair 0 is unchanged, with no colour roundtrip.",
                );
                if crate::theme::button(ui, "Subtle").clicked() {
                    self.glitch_dialogs.chroma = ChromaBleedParams::subtle();
                }
                match effect_dialog_buttons(ui) {
                    EffectDialogClick::Reset => {
                        self.glitch_dialogs.chroma = ChromaBleedParams::default();
                        (false, false)
                    }
                    EffectDialogClick::Apply => (true, false),
                    EffectDialogClick::Cancel => (false, true),
                    EffectDialogClick::None => (false, false),
                }
            });
        if apply && !self.glitch_dialogs.chroma.is_noop() {
            let spec = self.glitch_dialogs.chroma.into_spec();
            self.glitch_dialogs.show_chroma = false;
            self.apply_effect_to_active_layer(spec);
        } else if apply || close {
            self.glitch_dialogs.show_chroma = false;
        }
    }

    fn show_echo_window(&mut self, ctx: &egui::Context) {
        if !self.glitch_dialogs.show_echo {
            return;
        }
        let (apply, close) = effect_dialog_frame(
            ctx,
            "Echo Trail",
            "vpaint_effect_echo_trail",
            |ui| {
                self.effect_layer_caption(ui);
                self.effect_preview_section(ui, self.glitch_dialogs.echo.into_spec());
                ui.separator();
                let range = -ECHO_MAX_OFFSET..=ECHO_MAX_OFFSET;
                ui.add(
                    egui::Slider::new(&mut self.glitch_dialogs.echo.dx, range.clone()).text("X"),
                );
                ui.add(egui::Slider::new(&mut self.glitch_dialogs.echo.dy, range).text("Y"));
                ui.add(
                    egui::Slider::new(&mut self.glitch_dialogs.echo.count, 0..=ECHO_MAX_COUNT)
                        .text("Count"),
                );
                ui.add(
                    egui::Slider::new(&mut self.glitch_dialogs.echo.decay, 0..=255).text("Decay"),
                );
                ui.label("Discrete ghosts, not a uniform motion blur. Zero count, decay, or offset is unchanged.");
                if crate::theme::button(ui, "Subtle").clicked() {
                    self.glitch_dialogs.echo = EchoTrailParams::subtle();
                }
                match effect_dialog_buttons(ui) {
                    EffectDialogClick::Reset => {
                        self.glitch_dialogs.echo = EchoTrailParams::default();
                        (false, false)
                    }
                    EffectDialogClick::Apply => (true, false),
                    EffectDialogClick::Cancel => (false, true),
                    EffectDialogClick::None => (false, false),
                }
            },
        );
        if apply && !self.glitch_dialogs.echo.is_noop() {
            let spec = self.glitch_dialogs.echo.into_spec();
            self.glitch_dialogs.show_echo = false;
            self.apply_effect_to_active_layer(spec);
        } else if apply || close {
            self.glitch_dialogs.show_echo = false;
        }
    }

    fn show_edge_window(&mut self, ctx: &egui::Context) {
        if !self.glitch_dialogs.show_edge {
            return;
        }
        let (apply, close) =
            effect_dialog_frame(ctx, "Edge Displace", "vpaint_effect_edge_displace", |ui| {
                self.effect_layer_caption(ui);
                self.effect_preview_section(ui, self.glitch_dialogs.edge.into_spec());
                ui.separator();
                ui.add(
                    egui::Slider::new(
                        &mut self.glitch_dialogs.edge.amount,
                        0..=EDGE_DISPLACE_MAX_AMOUNT,
                    )
                    .text("Amount"),
                );
                ui.add(
                    egui::Slider::new(&mut self.glitch_dialogs.edge.threshold, 0..=255)
                        .text("Threshold"),
                );
                ui.add(
                    egui::Slider::new(
                        &mut self.glitch_dialogs.edge.max_shift,
                        0..=EDGE_DISPLACE_MAX_SHIFT,
                    )
                    .text("Max shift"),
                );
                ui.add(egui::Slider::new(&mut self.glitch_dialogs.edge.axis, 0..=2).text("Axis"));
                ui.label(
                    "0 gradient, 1 horizontal, 2 vertical. Amount 0 or max shift 0 is unchanged.",
                );
                if crate::theme::button(ui, "Subtle").clicked() {
                    self.glitch_dialogs.edge = EdgeDisplaceParams::subtle();
                }
                match effect_dialog_buttons(ui) {
                    EffectDialogClick::Reset => {
                        self.glitch_dialogs.edge = EdgeDisplaceParams::default();
                        (false, false)
                    }
                    EffectDialogClick::Apply => (true, false),
                    EffectDialogClick::Cancel => (false, true),
                    EffectDialogClick::None => (false, false),
                }
            });
        if apply && !self.glitch_dialogs.edge.is_noop() {
            let spec = self.glitch_dialogs.edge.into_spec();
            self.glitch_dialogs.show_edge = false;
            self.apply_effect_to_active_layer(spec);
        } else if apply || close {
            self.glitch_dialogs.show_edge = false;
        }
    }

    fn show_macro_window(&mut self, ctx: &egui::Context) {
        if !self.glitch_dialogs.show_macro {
            return;
        }
        let (apply, close) =
            effect_dialog_frame(ctx, "Macroblock Copy", "vpaint_effect_macroblock", |ui| {
                self.effect_layer_caption(ui);
                self.effect_preview_section(ui, self.glitch_dialogs.macroblock.into_spec());
                ui.separator();
                ui.add(
                    egui::Slider::new(
                        &mut self.glitch_dialogs.macroblock.cell,
                        MACROBLOCK_MIN_CELL..=MACROBLOCK_MAX_CELL,
                    )
                    .text("Cell"),
                );
                ui.add(
                    egui::Slider::new(&mut self.glitch_dialogs.macroblock.chance, 0..=255)
                        .text("Chance"),
                );
                ui.add(
                    egui::Slider::new(
                        &mut self.glitch_dialogs.macroblock.amount,
                        0..=MACROBLOCK_MAX_AMOUNT,
                    )
                    .text("Blocks"),
                );
                ui.add(
                    egui::DragValue::new(&mut self.glitch_dialogs.macroblock.seed).prefix("Seed "),
                );
                ui.label(
                    "Sparse block copies, not Block Shift. Chance 0 or blocks 0 is unchanged.",
                );
                if crate::theme::button(ui, "Subtle").clicked() {
                    self.glitch_dialogs.macroblock = MacroblockCopyParams::subtle();
                }
                match effect_dialog_buttons(ui) {
                    EffectDialogClick::Reset => {
                        self.glitch_dialogs.macroblock = MacroblockCopyParams::default();
                        (false, false)
                    }
                    EffectDialogClick::Apply => (true, false),
                    EffectDialogClick::Cancel => (false, true),
                    EffectDialogClick::None => (false, false),
                }
            });
        if apply && !self.glitch_dialogs.macroblock.is_noop() {
            let spec = self.glitch_dialogs.macroblock.into_spec();
            self.glitch_dialogs.show_macro = false;
            self.apply_effect_to_active_layer(spec);
        } else if apply || close {
            self.glitch_dialogs.show_macro = false;
        }
    }

    fn show_crush_window(&mut self, ctx: &egui::Context) {
        if !self.glitch_dialogs.show_crush {
            return;
        }
        let (apply, close) =
            effect_dialog_frame(ctx, "Bit Crush", "vpaint_effect_bit_crush", |ui| {
                self.effect_layer_caption(ui);
                self.effect_preview_section(ui, self.glitch_dialogs.crush.into_spec());
                ui.separator();
                ui.add(
                    egui::Slider::new(
                        &mut self.glitch_dialogs.crush.shift_r,
                        0..=BITCRUSH_MAX_SHIFT,
                    )
                    .text("Red shift"),
                );
                ui.add(
                    egui::Slider::new(
                        &mut self.glitch_dialogs.crush.shift_g,
                        0..=BITCRUSH_MAX_SHIFT,
                    )
                    .text("Green shift"),
                );
                ui.add(
                    egui::Slider::new(
                        &mut self.glitch_dialogs.crush.shift_b,
                        0..=BITCRUSH_MAX_SHIFT,
                    )
                    .text("Blue shift"),
                );
                ui.add(
                    egui::Slider::new(&mut self.glitch_dialogs.crush.mask, 0..=255)
                        .text("XOR mask"),
                );
                ui.add(
                    egui::Slider::new(&mut self.glitch_dialogs.crush.xor_x, 0..=255).text("XOR X"),
                );
                ui.add(
                    egui::Slider::new(&mut self.glitch_dialogs.crush.xor_y, 0..=255).text("XOR Y"),
                );
                ui.add(
                    egui::Slider::new(&mut self.glitch_dialogs.crush.amount, 0.0..=1.0)
                        .text("Amount"),
                );
                ui.label("Uneven bit steps, not Posterize. Amount 0 is unchanged.");
                if crate::theme::button(ui, "Subtle").clicked() {
                    self.glitch_dialogs.crush = BitCrushParams::subtle();
                }
                match effect_dialog_buttons(ui) {
                    EffectDialogClick::Reset => {
                        self.glitch_dialogs.crush = BitCrushParams::default();
                        (false, false)
                    }
                    EffectDialogClick::Apply => (true, false),
                    EffectDialogClick::Cancel => (false, true),
                    EffectDialogClick::None => (false, false),
                }
            });
        if apply && !self.glitch_dialogs.crush.is_noop() {
            let spec = self.glitch_dialogs.crush.into_spec();
            self.glitch_dialogs.show_crush = false;
            self.apply_effect_to_active_layer(spec);
        } else if apply || close {
            self.glitch_dialogs.show_crush = false;
        }
    }

    fn show_dropout_window(&mut self, ctx: &egui::Context) {
        if !self.glitch_dialogs.show_dropout {
            return;
        }
        let (apply, close) = effect_dialog_frame(
            ctx,
            "Signal Dropout",
            "vpaint_effect_signal_dropout",
            |ui| {
                self.effect_layer_caption(ui);
                self.effect_preview_section(ui, self.glitch_dialogs.dropout.into_spec());
                ui.separator();
                ui.add(
                    egui::Slider::new(&mut self.glitch_dialogs.dropout.chance, 0..=255)
                        .text("Chance"),
                );
                ui.add(
                    egui::Slider::new(
                        &mut self.glitch_dialogs.dropout.max_bars,
                        1..=DROPOUT_MAX_BARS,
                    )
                    .text("Bars"),
                );
                ui.add(
                    egui::Slider::new(
                        &mut self.glitch_dialogs.dropout.max_width,
                        1..=DROPOUT_MAX_WIDTH,
                    )
                    .text("Width"),
                );
                ui.add(
                    egui::Slider::new(&mut self.glitch_dialogs.dropout.mode, 0..=3).text("Mode"),
                );
                ui.add(egui::DragValue::new(&mut self.glitch_dialogs.dropout.seed).prefix("Seed "));
                ui.add(
                    egui::Slider::new(&mut self.glitch_dialogs.dropout.axis, 0..=1).text("Axis"),
                );
                ui.label("Axis 0 horizontal, 1 vertical. Mode 0 black, 1 white, 2 invert, 3 hold. Chance 0 is unchanged.");
                if crate::theme::button(ui, "Subtle").clicked() {
                    self.glitch_dialogs.dropout = SignalDropoutParams::subtle();
                }
                if crate::theme::button(ui, "Vertical").clicked() {
                    self.glitch_dialogs.dropout.axis = 1;
                }
                match effect_dialog_buttons(ui) {
                    EffectDialogClick::Reset => {
                        self.glitch_dialogs.dropout = SignalDropoutParams::default();
                        (false, false)
                    }
                    EffectDialogClick::Apply => (true, false),
                    EffectDialogClick::Cancel => (false, true),
                    EffectDialogClick::None => (false, false),
                }
            },
        );
        if apply && !self.glitch_dialogs.dropout.is_noop() {
            let spec = self.glitch_dialogs.dropout.into_spec();
            self.glitch_dialogs.show_dropout = false;
            self.apply_effect_to_active_layer(spec);
        } else if apply || close {
            self.glitch_dialogs.show_dropout = false;
        }
    }
}
