//! Effect menu: categories and the five most recently used entries.
//!
//! IDs are stable (settings JSON). Labels stay the existing menu
//! text, including the shortcut suffix.

use vpaint_core::EffectSpec;

use crate::app::EditorApp;

/// Number of entries under “Recently used”.
pub(crate) const MAX_RECENT_EFFECTS: usize = 5;

/// Menu category. The order is the display order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EffectCategory {
    Color,
    Tone,
    Blur,
    Photo,
    Stylize,
    Glitch,
    Dither,
    LineArt,
    Distort,
    Render,
    Ai,
}

impl EffectCategory {
    pub(crate) const ALL: [Self; 11] = [
        Self::Color,
        Self::Tone,
        Self::Blur,
        Self::Photo,
        Self::Stylize,
        Self::Glitch,
        Self::Dither,
        Self::LineArt,
        Self::Distort,
        Self::Render,
        Self::Ai,
    ];

    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Color => "Color",
            Self::Tone => "Tone",
            Self::Blur => "Blur",
            Self::Photo => "Photo",
            Self::Stylize => "Stylize",
            Self::Glitch => "Glitch",
            Self::Dither => "Dither",
            Self::LineArt => "Line Art",
            Self::Distort => "Distort",
            Self::Render => "Render",
            Self::Ai => "AI Effects",
        }
    }
}

/// One effect-menu entry (not the parameterized [`EffectSpec`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum EffectMenuId {
    Invert,
    Grayscale,
    BrightnessContrast,
    Sepia,
    Levels,
    Posterize,
    Curves,
    HueSaturation,
    Exposure,
    TemperatureTint,
    Desaturate,
    InvertAlpha,
    AutoLevel,
    BlackAndWhite,
    ColorBalance,
    HighlightsShadows,
    Threshold,
    Blur,
    MotionBlur,
    RadialBlur,
    ZoomBlur,
    Median,
    SurfaceBlur,
    Fragment,
    Soften,
    RedEye,
    ReduceNoise,
    Sharpen,
    Glow,
    OilPaint,
    PencilSketch,
    InkSketch,
    Vignette,
    DropShadow,
    Outline,
    Bevel,
    Pixelate,
    Emboss,
    EdgeDetect,
    Noise,
    Bulge,
    Twist,
    Tile,
    Lens,
    Dents,
    PolarInversion,
    Clouds,
    Julia,
    Mandelbrot,
    Solarize,
    Vibrance,
    Colorize,
    GradientMap,
    OklchTint,
    PaletteMap,
    ColorTransfer,
    HistogramMatch,
    CubeLut,
    SelectiveChroma,
    Scanlines,
    ChromaticAberration,
    FrostedGlass,
    Wave,
    Kaleidoscope,
    Halftone,
    Duotone,
    Slice,
    Thermal,
    Mirror,
    Offset,
    Shear,
    Ripple,
    Bayer,
    BlockShift,
    SplitTone,
    BleachBypass,
    Cyanotype,
    NightVision,
    XdogInk,
    SobelLines,
    Hatching,
    Contour,
    Neonfy,
    HighlightStreak,
    PixelSort,
    TrackingTear,
    RgbSplit,
    ChromaBleed,
    EchoTrail,
    EdgeDisplace,
    MacroblockCopy,
    BitCrush,
    SignalDropout,
    Atkinson,
    FloydSteinberg,
    PaletteDither,
    BlueNoise,
    AiUpscale,
    AiDenoise,
    AiSharpen,
    AiColorize,
    ObjectEraser,
    RemoveBackground,
    AiModels,
}

impl EffectMenuId {
    pub(crate) const ALL: [Self; 104] = [
        Self::Invert,
        Self::Grayscale,
        Self::BrightnessContrast,
        Self::Sepia,
        Self::Levels,
        Self::Posterize,
        Self::Curves,
        Self::HueSaturation,
        Self::Exposure,
        Self::TemperatureTint,
        Self::Desaturate,
        Self::InvertAlpha,
        Self::AutoLevel,
        Self::BlackAndWhite,
        Self::ColorBalance,
        Self::HighlightsShadows,
        Self::Threshold,
        Self::Blur,
        Self::MotionBlur,
        Self::RadialBlur,
        Self::ZoomBlur,
        Self::Median,
        Self::SurfaceBlur,
        Self::Fragment,
        Self::Soften,
        Self::RedEye,
        Self::ReduceNoise,
        Self::Sharpen,
        Self::Glow,
        Self::OilPaint,
        Self::PencilSketch,
        Self::InkSketch,
        Self::Vignette,
        Self::DropShadow,
        Self::Outline,
        Self::Bevel,
        Self::Pixelate,
        Self::Emboss,
        Self::EdgeDetect,
        Self::Noise,
        Self::Bulge,
        Self::Twist,
        Self::Tile,
        Self::Lens,
        Self::Dents,
        Self::PolarInversion,
        Self::Clouds,
        Self::Julia,
        Self::Mandelbrot,
        Self::Solarize,
        Self::Vibrance,
        Self::Colorize,
        Self::GradientMap,
        Self::OklchTint,
        Self::PaletteMap,
        Self::ColorTransfer,
        Self::HistogramMatch,
        Self::CubeLut,
        Self::SelectiveChroma,
        Self::Scanlines,
        Self::ChromaticAberration,
        Self::FrostedGlass,
        Self::Wave,
        Self::Kaleidoscope,
        Self::Halftone,
        Self::Duotone,
        Self::Slice,
        Self::Thermal,
        Self::Mirror,
        Self::Offset,
        Self::Shear,
        Self::Ripple,
        Self::Bayer,
        Self::BlockShift,
        Self::SplitTone,
        Self::BleachBypass,
        Self::Cyanotype,
        Self::NightVision,
        Self::XdogInk,
        Self::SobelLines,
        Self::Hatching,
        Self::Contour,
        Self::Neonfy,
        Self::HighlightStreak,
        Self::PixelSort,
        Self::TrackingTear,
        Self::RgbSplit,
        Self::ChromaBleed,
        Self::EchoTrail,
        Self::EdgeDisplace,
        Self::MacroblockCopy,
        Self::BitCrush,
        Self::SignalDropout,
        Self::Atkinson,
        Self::FloydSteinberg,
        Self::PaletteDither,
        Self::BlueNoise,
        Self::AiUpscale,
        Self::AiDenoise,
        Self::AiSharpen,
        Self::AiColorize,
        Self::ObjectEraser,
        Self::RemoveBackground,
        Self::AiModels,
    ];

    pub(crate) const fn category(self) -> EffectCategory {
        match self {
            Self::Invert
            | Self::Grayscale
            | Self::BrightnessContrast
            | Self::Levels
            | Self::Posterize
            | Self::Curves
            | Self::Exposure
            | Self::InvertAlpha
            | Self::AutoLevel
            | Self::BlackAndWhite
            | Self::HighlightsShadows
            | Self::Threshold
            | Self::Solarize => EffectCategory::Tone,
            Self::Sepia
            | Self::HueSaturation
            | Self::TemperatureTint
            | Self::Desaturate
            | Self::ColorBalance
            | Self::Vibrance
            | Self::Colorize
            | Self::GradientMap
            | Self::OklchTint
            | Self::PaletteMap
            | Self::ColorTransfer
            | Self::HistogramMatch
            | Self::CubeLut
            | Self::SelectiveChroma
            | Self::Duotone
            | Self::Thermal
            | Self::SplitTone
            | Self::Cyanotype
            | Self::NightVision => EffectCategory::Color,
            Self::Blur
            | Self::MotionBlur
            | Self::RadialBlur
            | Self::ZoomBlur
            | Self::Median
            | Self::SurfaceBlur
            | Self::Fragment
            | Self::Soften => EffectCategory::Blur,
            Self::RedEye | Self::ReduceNoise | Self::Sharpen | Self::BleachBypass => {
                EffectCategory::Photo
            }
            Self::Glow
            | Self::OilPaint
            | Self::Vignette
            | Self::DropShadow
            | Self::Outline
            | Self::Bevel
            | Self::Pixelate
            | Self::Emboss
            | Self::EdgeDetect
            | Self::Noise
            | Self::FrostedGlass
            | Self::Halftone
            | Self::Neonfy => EffectCategory::Stylize,
            Self::Scanlines
            | Self::Slice
            | Self::BlockShift
            | Self::ChromaticAberration
            | Self::HighlightStreak
            | Self::PixelSort
            | Self::TrackingTear
            | Self::RgbSplit
            | Self::ChromaBleed
            | Self::EchoTrail
            | Self::EdgeDisplace
            | Self::MacroblockCopy
            | Self::BitCrush
            | Self::SignalDropout => EffectCategory::Glitch,
            Self::Bayer
            | Self::Atkinson
            | Self::FloydSteinberg
            | Self::PaletteDither
            | Self::BlueNoise => EffectCategory::Dither,
            Self::PencilSketch
            | Self::InkSketch
            | Self::XdogInk
            | Self::SobelLines
            | Self::Hatching
            | Self::Contour => EffectCategory::LineArt,
            Self::Bulge
            | Self::Twist
            | Self::Tile
            | Self::Lens
            | Self::Dents
            | Self::PolarInversion
            | Self::Wave
            | Self::Kaleidoscope
            | Self::Mirror
            | Self::Offset
            | Self::Shear
            | Self::Ripple => EffectCategory::Distort,
            Self::Clouds | Self::Julia | Self::Mandelbrot => EffectCategory::Render,
            Self::AiUpscale
            | Self::AiDenoise
            | Self::AiSharpen
            | Self::AiColorize
            | Self::ObjectEraser
            | Self::RemoveBackground
            | Self::AiModels => EffectCategory::Ai,
        }
    }

    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Invert => "Invert    Ctrl+Shift+I",
            Self::Grayscale => "Grayscale",
            Self::BrightnessContrast => "Brightness / Contrast…    Ctrl+Shift+T",
            Self::Sepia => "Sepia    Ctrl+Shift+E",
            Self::Levels => "Levels…    Ctrl+L",
            Self::Posterize => "Posterize…    Ctrl+Shift+P",
            Self::Curves => "Curves…    Ctrl+Shift+M",
            Self::HueSaturation => "Hue/Saturation…    Ctrl+Shift+U",
            Self::Exposure => "Exposure…",
            Self::TemperatureTint => "Temperature/Tint…",
            Self::Desaturate => "Desaturate…",
            Self::InvertAlpha => "Invert Alpha    Ctrl+Alt+I",
            Self::AutoLevel => "Auto Contrast    Ctrl+Shift+L",
            Self::BlackAndWhite => "Black and White…    Ctrl+Shift+G",
            Self::ColorBalance => "Color Balance…",
            Self::HighlightsShadows => "Highlights & Shadows…",
            Self::Threshold => "Threshold…",
            Self::Blur => "Gaussian Blur…",
            Self::MotionBlur => "Motion Blur…",
            Self::RadialBlur => "Radial Blur…",
            Self::ZoomBlur => "Zoom Blur…",
            Self::Median => "Median…",
            Self::SurfaceBlur => "Surface Blur…",
            Self::Fragment => "Fragment…",
            Self::Soften => "Blur…",
            Self::RedEye => "Red Eye Removal…",
            Self::ReduceNoise => "Reduce Noise…",
            Self::Sharpen => "Sharpen…",
            Self::Glow => "Glow…",
            Self::OilPaint => "Oil Paint…",
            Self::PencilSketch => "Pencil Sketch…",
            Self::InkSketch => "Ink Sketch…",
            Self::Vignette => "Vignette…",
            Self::DropShadow => "Drop Shadow…",
            Self::Outline => "Outline…",
            Self::Bevel => "Bevel…",
            Self::Pixelate => "Pixelate…",
            Self::Emboss => "Emboss…",
            Self::EdgeDetect => "Edge Detect…",
            Self::Noise => "Noise…",
            Self::Bulge => "Bulge…",
            Self::Twist => "Twist…",
            Self::Tile => "Tile…",
            Self::Lens => "Lens…",
            Self::Dents => "Dents…",
            Self::PolarInversion => "Polar Inversion…",
            Self::Clouds => "Clouds…",
            Self::Julia => "Julia Fractal…",
            Self::Mandelbrot => "Mandelbrot…",
            Self::Solarize => "Solarize…",
            Self::Vibrance => "Vibrance…",
            Self::Colorize => "Colorize…",
            Self::GradientMap => "Gradient Map…",
            Self::OklchTint => "OkLCh Tint…",
            Self::PaletteMap => "Palette Map…",
            Self::ColorTransfer => "Color Transfer…",
            Self::HistogramMatch => "Histogram Match…",
            Self::CubeLut => "3D LUT (.cube)…",
            Self::SelectiveChroma => "Selective Hue/Chroma…",
            Self::Scanlines => "Scanlines…",
            Self::ChromaticAberration => "Chromatic Aberration…",
            Self::FrostedGlass => "Frosted Glass…",
            Self::Wave => "Wave…",
            Self::Kaleidoscope => "Kaleidoscope…",
            Self::Halftone => "Halftone Dots…",
            Self::Duotone => "Duotone…",
            Self::Slice => "Slice…",
            Self::Thermal => "Warmth…",
            Self::Mirror => "Flip…",
            Self::Offset => "Offset…",
            Self::Shear => "Shear…",
            Self::Ripple => "Ripple…",
            Self::Bayer => "Ordered Dither…",
            Self::BlockShift => "Block Shift…",
            Self::SplitTone => "Split Tone…",
            Self::BleachBypass => "Bleach Bypass…",
            Self::Cyanotype => "Cyanotype…",
            Self::NightVision => "Night Vision…",
            Self::HighlightStreak => "Highlight Streak…",
            Self::PixelSort => "Pixel Sort…",
            Self::TrackingTear => "Tracking Tear…",
            Self::RgbSplit => "RGB Split…",
            Self::ChromaBleed => "Chroma Bleed…",
            Self::EchoTrail => "Echo Trail…",
            Self::EdgeDisplace => "Edge Displace…",
            Self::MacroblockCopy => "Macroblock Copy…",
            Self::BitCrush => "Bit Crush…",
            Self::SignalDropout => "Signal Dropout…",
            Self::Atkinson => "Atkinson Dither…",
            Self::FloydSteinberg => "Floyd–Steinberg Dither…",
            Self::PaletteDither => "Palette Dither…",
            Self::BlueNoise => "Blue-Noise Dither…",
            Self::AiUpscale => "AI Upscale…",
            Self::AiDenoise => "AI Denoise…",
            Self::AiSharpen => "AI Sharpen…",
            Self::AiColorize => "External AI Colorize…",
            Self::ObjectEraser => "Object Eraser…",
            Self::RemoveBackground => "Remove Background…",
            Self::AiModels => "AI Models…",
            Self::XdogInk => "XDoG Ink…",
            Self::SobelLines => "Sobel Lines…",
            Self::Hatching => "Hatching…",
            Self::Contour => "Contour…",
            Self::Neonfy => "Neonfy…",
        }
    }

    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Invert => "invert",
            Self::Grayscale => "grayscale",
            Self::BrightnessContrast => "brightness_contrast",
            Self::Sepia => "sepia",
            Self::Levels => "levels",
            Self::Posterize => "posterize",
            Self::Curves => "curves",
            Self::HueSaturation => "hue_saturation",
            Self::Exposure => "exposure",
            Self::TemperatureTint => "temperature_tint",
            Self::Desaturate => "desaturate",
            Self::InvertAlpha => "invert_alpha",
            Self::AutoLevel => "auto_level",
            Self::BlackAndWhite => "black_and_white",
            Self::ColorBalance => "color_balance",
            Self::HighlightsShadows => "highlights_shadows",
            Self::Threshold => "threshold",
            Self::Blur => "blur",
            Self::MotionBlur => "motion_blur",
            Self::RadialBlur => "radial_blur",
            Self::ZoomBlur => "zoom_blur",
            Self::Median => "median",
            Self::SurfaceBlur => "surface_blur",
            Self::Fragment => "fragment",
            Self::Soften => "soften",
            Self::RedEye => "red_eye",
            Self::ReduceNoise => "reduce_noise",
            Self::Sharpen => "sharpen",
            Self::Glow => "glow",
            Self::OilPaint => "oil_paint",
            Self::PencilSketch => "pencil_sketch",
            Self::InkSketch => "ink_sketch",
            Self::Vignette => "vignette",
            Self::DropShadow => "drop_shadow",
            Self::Outline => "outline",
            Self::Bevel => "bevel",
            Self::Pixelate => "pixelate",
            Self::Emboss => "emboss",
            Self::EdgeDetect => "edge_detect",
            Self::Noise => "noise",
            Self::Bulge => "bulge",
            Self::Twist => "twist",
            Self::Tile => "tile",
            Self::Lens => "lens",
            Self::Dents => "dents",
            Self::PolarInversion => "polar_inversion",
            Self::Clouds => "clouds",
            Self::Julia => "julia",
            Self::Mandelbrot => "mandelbrot",
            Self::Solarize => "solarize",
            Self::Vibrance => "vibrance",
            Self::Colorize => "colorize",
            Self::GradientMap => "gradient_map",
            Self::OklchTint => "oklch_tint",
            Self::PaletteMap => "palette_map",
            Self::ColorTransfer => "color_transfer",
            Self::HistogramMatch => "histogram_match",
            Self::CubeLut => "cube_lut",
            Self::SelectiveChroma => "selective_chroma",
            Self::Scanlines => "scanlines",
            Self::ChromaticAberration => "chromatic_aberration",
            Self::FrostedGlass => "frosted_glass",
            Self::Wave => "wave",
            Self::Kaleidoscope => "kaleidoscope",
            Self::Halftone => "halftone",
            Self::Duotone => "duotone",
            Self::Slice => "slice",
            Self::Thermal => "thermal",
            Self::Mirror => "mirror",
            Self::Offset => "offset",
            Self::Shear => "shear",
            Self::Ripple => "ripple",
            Self::Bayer => "bayer",
            Self::BlockShift => "block_shift",
            Self::SplitTone => "split_tone",
            Self::BleachBypass => "bleach_bypass",
            Self::Cyanotype => "cyanotype",
            Self::NightVision => "night_vision",
            Self::XdogInk => "xdog_ink",
            Self::SobelLines => "sobel_lines",
            Self::Hatching => "hatching",
            Self::Contour => "contour",
            Self::Neonfy => "neonfy",
            Self::HighlightStreak => "highlight_streak",
            Self::PixelSort => "pixel_sort",
            Self::TrackingTear => "tracking_tear",
            Self::RgbSplit => "rgb_split",
            Self::ChromaBleed => "chroma_bleed",
            Self::EchoTrail => "echo_trail",
            Self::EdgeDisplace => "edge_displace",
            Self::MacroblockCopy => "macroblock_copy",
            Self::BitCrush => "bit_crush",
            Self::SignalDropout => "signal_dropout",
            Self::Atkinson => "atkinson",
            Self::FloydSteinberg => "floyd_steinberg",
            Self::PaletteDither => "palette_dither",
            Self::BlueNoise => "blue_noise",
            Self::AiUpscale => "ai_upscale",
            Self::AiDenoise => "ai_denoise",
            Self::AiSharpen => "ai_sharpen",
            Self::AiColorize => "ai_colorize",
            Self::ObjectEraser => "object_eraser",
            Self::RemoveBackground => "remove_background",
            Self::AiModels => "ai_models",
        }
    }

    pub(crate) fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|id| id.as_str() == value)
    }

    /// Menu entry for an applied spec. Variants without a menu entry
    /// (Laplacian sharpen, directional emboss) return `None`.
    pub(crate) fn from_spec(spec: &EffectSpec) -> Option<Self> {
        Some(match spec {
            EffectSpec::Invert => Self::Invert,
            EffectSpec::Grayscale => Self::Grayscale,
            EffectSpec::BrightnessContrast { .. } => Self::BrightnessContrast,
            EffectSpec::Sepia => Self::Sepia,
            EffectSpec::GaussianBlur { .. } => Self::Blur,
            EffectSpec::Levels { .. } => Self::Levels,
            EffectSpec::Posterize { .. } => Self::Posterize,
            EffectSpec::Pixelate { .. } => Self::Pixelate,
            EffectSpec::EdgeDetect { .. } => Self::EdgeDetect,
            EffectSpec::Threshold { .. } => Self::Threshold,
            EffectSpec::Noise { .. } => Self::Noise,
            EffectSpec::Sharpen { .. } => Self::Sharpen,
            EffectSpec::Emboss { .. } => Self::Emboss,
            EffectSpec::Curves { .. } => Self::Curves,
            EffectSpec::Glow { .. } => Self::Glow,
            EffectSpec::OilPaint { .. } => Self::OilPaint,
            EffectSpec::MotionBlur { .. } => Self::MotionBlur,
            EffectSpec::PencilSketch { .. } => Self::PencilSketch,
            EffectSpec::HueSaturation { .. } => Self::HueSaturation,
            EffectSpec::Exposure { .. } => Self::Exposure,
            EffectSpec::TemperatureTint { .. } => Self::TemperatureTint,
            EffectSpec::Desaturate { .. } => Self::Desaturate,
            EffectSpec::InvertAlpha => Self::InvertAlpha,
            EffectSpec::AutoLevel => Self::AutoLevel,
            EffectSpec::Vignette { .. } => Self::Vignette,
            EffectSpec::InkSketch { .. } => Self::InkSketch,
            EffectSpec::Clouds { .. } => Self::Clouds,
            EffectSpec::DropShadow { .. } => Self::DropShadow,
            EffectSpec::Outline { .. } => Self::Outline,
            EffectSpec::SharpenLaplacian { .. } | EffectSpec::DirectionalEmboss { .. } => {
                return None;
            }
            EffectSpec::RadialBlur { .. } => Self::RadialBlur,
            EffectSpec::ZoomBlur { .. } => Self::ZoomBlur,
            EffectSpec::Bulge { .. } => Self::Bulge,
            EffectSpec::Twist { .. } => Self::Twist,
            EffectSpec::BlackAndWhite { .. } => Self::BlackAndWhite,
            EffectSpec::MedianBlur { .. } => Self::Median,
            EffectSpec::SurfaceBlur { .. } => Self::SurfaceBlur,
            EffectSpec::RedEyeRemoval { .. } => Self::RedEye,
            EffectSpec::FragmentBlur { .. } => Self::Fragment,
            EffectSpec::Tile { .. } => Self::Tile,
            EffectSpec::ColorBalance { .. } => Self::ColorBalance,
            EffectSpec::HighlightsShadows { .. } => Self::HighlightsShadows,
            EffectSpec::JuliaFractal { .. } => Self::Julia,
            EffectSpec::Mandelbrot { .. } => Self::Mandelbrot,
            EffectSpec::Lens { .. } => Self::Lens,
            EffectSpec::Dents { .. } => Self::Dents,
            EffectSpec::Bevel { .. } => Self::Bevel,
            EffectSpec::PolarInversion { .. } => Self::PolarInversion,
            EffectSpec::Soften { .. } => Self::Soften,
            EffectSpec::ReduceNoise { .. } => Self::ReduceNoise,
            EffectSpec::Solarize { .. } => Self::Solarize,
            EffectSpec::Vibrance { .. } => Self::Vibrance,
            EffectSpec::Colorize { .. } => Self::Colorize,
            EffectSpec::GradientMap { .. } => Self::GradientMap,
            EffectSpec::OklchTint { .. } => Self::OklchTint,
            EffectSpec::PaletteMap { .. } => Self::PaletteMap,
            EffectSpec::ColorTransfer { .. } => Self::ColorTransfer,
            EffectSpec::HistogramMatch { .. } => Self::HistogramMatch,
            EffectSpec::CubeLut { .. } => Self::CubeLut,
            EffectSpec::SelectiveChroma { .. } => Self::SelectiveChroma,
            EffectSpec::Scanlines { .. } => Self::Scanlines,
            EffectSpec::ChromaticAberration { .. } => Self::ChromaticAberration,
            EffectSpec::FrostedGlass { .. } => Self::FrostedGlass,
            EffectSpec::Wave { .. } => Self::Wave,
            EffectSpec::Kaleidoscope { .. } => Self::Kaleidoscope,
            EffectSpec::Halftone { .. } => Self::Halftone,
            EffectSpec::Duotone { .. } => Self::Duotone,
            EffectSpec::Slice { .. } => Self::Slice,
            EffectSpec::Thermal { .. } => Self::Thermal,
            EffectSpec::Mirror { .. } => Self::Mirror,
            EffectSpec::Offset { .. } => Self::Offset,
            EffectSpec::Shear { .. } => Self::Shear,
            EffectSpec::Ripple { .. } => Self::Ripple,
            EffectSpec::Bayer { .. } => Self::Bayer,
            EffectSpec::BlockShift { .. } => Self::BlockShift,
            EffectSpec::SplitTone { .. } => Self::SplitTone,
            EffectSpec::BleachBypass { .. } => Self::BleachBypass,
            EffectSpec::Cyanotype { .. } => Self::Cyanotype,
            EffectSpec::NightVision { .. } => Self::NightVision,
            EffectSpec::XdogInk { .. } => Self::XdogInk,
            EffectSpec::SobelLines { .. } => Self::SobelLines,
            EffectSpec::Hatching { .. } => Self::Hatching,
            EffectSpec::Contour { .. } => Self::Contour,
            EffectSpec::Neonfy { .. } => Self::Neonfy,
            EffectSpec::HighlightStreak { .. } => Self::HighlightStreak,
            EffectSpec::PixelSort { .. } => Self::PixelSort,
            EffectSpec::TrackingTear { .. } => Self::TrackingTear,
            EffectSpec::RgbSplit { .. } => Self::RgbSplit,
            EffectSpec::ChromaBleed { .. } => Self::ChromaBleed,
            EffectSpec::EchoTrail { .. } => Self::EchoTrail,
            EffectSpec::EdgeDisplace { .. } => Self::EdgeDisplace,
            EffectSpec::MacroblockCopy { .. } => Self::MacroblockCopy,
            EffectSpec::BitCrush { .. } => Self::BitCrush,
            EffectSpec::SignalDropout { .. } => Self::SignalDropout,
            EffectSpec::Atkinson { .. } => Self::Atkinson,
            EffectSpec::FloydSteinberg { .. } => Self::FloydSteinberg,
            EffectSpec::PaletteDither { .. } => Self::PaletteDither,
            EffectSpec::BlueNoise { .. } => Self::BlueNoise,
        })
    }

    pub(crate) fn in_category(category: EffectCategory) -> impl Iterator<Item = Self> {
        Self::ALL
            .into_iter()
            .filter(move |id| id.category() == category)
    }
}

/// Newest first, duplicates move to the front, capped at [`MAX_RECENT_EFFECTS`].
pub(crate) fn push_recent(recent: &mut Vec<EffectMenuId>, id: EffectMenuId) {
    recent.retain(|existing| *existing != id);
    recent.insert(0, id);
    recent.truncate(MAX_RECENT_EFFECTS);
}

/// Settings list: drop unknown ids, drop duplicates, cap 5, order stays.
pub(crate) fn sanitize_recent_ids(ids: Vec<String>) -> Vec<String> {
    let mut cleaned = Vec::with_capacity(ids.len().min(MAX_RECENT_EFFECTS));
    for id in ids {
        let Some(parsed) = EffectMenuId::parse(&id) else {
            continue;
        };
        let token = parsed.as_str();
        if cleaned.iter().any(|existing| existing == token) {
            continue;
        }
        cleaned.push(token.to_owned());
        if cleaned.len() >= MAX_RECENT_EFFECTS {
            break;
        }
    }
    cleaned
}

pub(crate) fn ids_from_settings(ids: &[String]) -> Vec<EffectMenuId> {
    ids.iter()
        .filter_map(|id| EffectMenuId::parse(id))
        .collect()
}

impl EditorApp {
    pub(crate) fn note_recent_effect(&mut self, id: EffectMenuId) {
        let before = self.recent_effects.clone();
        push_recent(&mut self.recent_effects, id);
        if self.recent_effects != before {
            self.settings_dirty = true;
        }
    }

    /// Menu or Recently click: remember it and trigger the same action as before.
    pub(crate) fn invoke_effect_menu(&mut self, id: EffectMenuId) {
        self.note_recent_effect(id);
        match id {
            EffectMenuId::Invert => self.request_direct_effect(EffectSpec::Invert),
            EffectMenuId::Grayscale => self.request_direct_effect(EffectSpec::Grayscale),
            EffectMenuId::BrightnessContrast => self.open_brightness_contrast_dialog(),
            EffectMenuId::Sepia => self.request_direct_effect(EffectSpec::Sepia),
            EffectMenuId::Levels => self.open_levels_dialog(),
            EffectMenuId::Posterize => self.open_posterize_dialog(),
            EffectMenuId::Curves => self.open_curves_dialog(),
            EffectMenuId::HueSaturation => self.open_hue_saturation_dialog(),
            EffectMenuId::Exposure => self.open_exposure_dialog(),
            EffectMenuId::TemperatureTint => self.open_temperature_tint_dialog(),
            EffectMenuId::Desaturate => self.open_desaturate_dialog(),
            EffectMenuId::InvertAlpha => self.request_direct_effect(EffectSpec::InvertAlpha),
            EffectMenuId::AutoLevel => self.request_direct_effect(EffectSpec::AutoLevel),
            EffectMenuId::BlackAndWhite => self.open_black_and_white_dialog(),
            EffectMenuId::ColorBalance => self.open_color_balance_dialog(),
            EffectMenuId::HighlightsShadows => self.open_highlights_shadows_dialog(),
            EffectMenuId::Threshold => self.open_threshold_dialog(),
            EffectMenuId::Blur => self.open_blur_dialog(),
            EffectMenuId::MotionBlur => self.open_motion_blur_dialog(),
            EffectMenuId::RadialBlur => self.open_radial_blur_dialog(),
            EffectMenuId::ZoomBlur => self.open_zoom_blur_dialog(),
            EffectMenuId::Median => self.open_median_dialog(),
            EffectMenuId::SurfaceBlur => self.open_surface_blur_dialog(),
            EffectMenuId::Fragment => self.open_fragment_blur_dialog(),
            EffectMenuId::Soften => self.open_soften_dialog(),
            EffectMenuId::RedEye => self.open_red_eye_dialog(),
            EffectMenuId::ReduceNoise => self.open_reduce_noise_dialog(),
            EffectMenuId::Sharpen => self.open_sharpen_dialog(),
            EffectMenuId::Glow => self.open_glow_dialog(),
            EffectMenuId::OilPaint => self.open_oil_paint_dialog(),
            EffectMenuId::PencilSketch => self.open_pencil_sketch_dialog(),
            EffectMenuId::InkSketch => self.open_ink_sketch_dialog(),
            EffectMenuId::XdogInk => self.open_xdog_dialog(),
            EffectMenuId::SobelLines => self.open_sobel_line_dialog(),
            EffectMenuId::Hatching => self.open_hatching_dialog(),
            EffectMenuId::Contour => self.open_contour_dialog(),
            EffectMenuId::Neonfy => self.open_neonfy_dialog(),
            EffectMenuId::Vignette => self.open_vignette_dialog(),
            EffectMenuId::DropShadow => self.open_drop_shadow_dialog(),
            EffectMenuId::Outline => self.open_outline_dialog(),
            EffectMenuId::Bevel => self.open_bevel_dialog(),
            EffectMenuId::Pixelate => self.open_pixelate_dialog(),
            EffectMenuId::Emboss => self.open_emboss_dialog(),
            EffectMenuId::EdgeDetect => self.open_edge_detect_dialog(),
            EffectMenuId::Noise => self.open_noise_dialog(),
            EffectMenuId::Bulge => self.open_bulge_dialog(),
            EffectMenuId::Twist => self.open_twist_dialog(),
            EffectMenuId::Tile => self.open_tile_dialog(),
            EffectMenuId::Lens => self.open_lens_dialog(),
            EffectMenuId::Dents => self.open_dents_dialog(),
            EffectMenuId::PolarInversion => self.open_polar_inversion_dialog(),
            EffectMenuId::Clouds => self.open_clouds_dialog(),
            EffectMenuId::Julia => self.open_julia_dialog(),
            EffectMenuId::Mandelbrot => self.open_mandelbrot_dialog(),
            EffectMenuId::Solarize => self.open_solarize_dialog(),
            EffectMenuId::Vibrance => self.open_vibrance_dialog(),
            EffectMenuId::Colorize => self.open_colorize_dialog(),
            EffectMenuId::GradientMap => self.open_gradient_map_dialog(),
            EffectMenuId::OklchTint => self.open_oklch_tint_dialog(),
            EffectMenuId::PaletteMap => self.open_palette_map_dialog(),
            EffectMenuId::ColorTransfer => self.open_color_transfer_dialog(),
            EffectMenuId::HistogramMatch => self.open_histogram_match_dialog(),
            EffectMenuId::CubeLut => self.open_cube_lut_dialog(),
            EffectMenuId::SelectiveChroma => self.open_selective_chroma_dialog(),
            EffectMenuId::Scanlines => self.open_scanlines_dialog(),
            EffectMenuId::ChromaticAberration => self.open_chromatic_dialog(),
            EffectMenuId::FrostedGlass => self.open_frosted_dialog(),
            EffectMenuId::Wave => self.open_wave_dialog(),
            EffectMenuId::Kaleidoscope => self.open_kaleidoscope_dialog(),
            EffectMenuId::Halftone => self.open_halftone_dialog(),
            EffectMenuId::Duotone => self.open_duotone_dialog(),
            EffectMenuId::Slice => self.open_slice_dialog(),
            EffectMenuId::Thermal => self.open_thermal_dialog(),
            EffectMenuId::Mirror => self.open_mirror_dialog(),
            EffectMenuId::Offset => self.open_offset_dialog(),
            EffectMenuId::Shear => self.open_shear_dialog(),
            EffectMenuId::Ripple => self.open_ripple_dialog(),
            EffectMenuId::Bayer => self.open_bayer_dialog(),
            EffectMenuId::BlockShift => self.open_block_shift_dialog(),
            EffectMenuId::SplitTone => self.open_split_tone_dialog(),
            EffectMenuId::BleachBypass => self.open_bleach_dialog(),
            EffectMenuId::Cyanotype => self.open_cyanotype_dialog(),
            EffectMenuId::NightVision => self.open_night_dialog(),
            EffectMenuId::HighlightStreak => self.open_highlight_streak_dialog(),
            EffectMenuId::PixelSort => self.open_pixel_sort_dialog(),
            EffectMenuId::TrackingTear => self.open_tracking_tear_dialog(),
            EffectMenuId::RgbSplit => self.open_rgb_split_dialog(),
            EffectMenuId::ChromaBleed => self.open_chroma_bleed_dialog(),
            EffectMenuId::EchoTrail => self.open_echo_trail_dialog(),
            EffectMenuId::EdgeDisplace => self.open_edge_displace_dialog(),
            EffectMenuId::MacroblockCopy => self.open_macroblock_dialog(),
            EffectMenuId::BitCrush => self.open_bit_crush_dialog(),
            EffectMenuId::SignalDropout => self.open_signal_dropout_dialog(),
            EffectMenuId::Atkinson => self.open_atkinson_dialog(),
            EffectMenuId::FloydSteinberg => self.open_floyd_steinberg_dialog(),
            EffectMenuId::PaletteDither => self.open_palette_dither_dialog(),
            EffectMenuId::BlueNoise => self.open_blue_noise_dialog(),
            EffectMenuId::AiUpscale => self.open_ai_upscale_dialog(),
            EffectMenuId::AiDenoise => self.show_ai_denoise_dialog = true,
            EffectMenuId::AiSharpen => self.show_ai_sharpen_dialog = true,
            EffectMenuId::AiColorize => self.open_ai_colorize_dialog(),
            EffectMenuId::ObjectEraser => self.show_ai_eraser_dialog = true,
            EffectMenuId::RemoveBackground => self.show_ai_matte_dialog = true,
            EffectMenuId::AiModels => self.show_ai_models_dialog = true,
        }
    }

    pub(crate) fn show_effects_menu(&mut self, ui: &mut egui::Ui) {
        let has_active = !self.active_is_group();
        let mut preview = self.show_effect_preview;
        if ui
            .checkbox(&mut preview, "Preview before applying")
            .on_hover_text(
                "CPU thumbnail (max. 256 px) in effect dialogs; direct effects ask first",
            )
            .changed()
        {
            self.show_effect_preview = preview;
        }
        ui.separator();
        ui.label("Recently Used");
        if self.recent_effects.is_empty() {
            ui.add_enabled(false, crate::theme::CornerButton::new("None yet"));
        } else {
            let recent = self.recent_effects.clone();
            for id in recent {
                if ui
                    .add_enabled(has_active, crate::theme::CornerButton::new(id.label()))
                    .clicked()
                {
                    self.invoke_effect_menu(id);
                    ui.close_menu();
                }
            }
        }
        ui.separator();
        for category in EffectCategory::ALL {
            ui.menu_button(category.label(), |ui| {
                for id in EffectMenuId::in_category(category) {
                    if ui
                        .add_enabled(has_active, crate::theme::CornerButton::new(id.label()))
                        .clicked()
                    {
                        self.invoke_effect_menu(id);
                        ui.close_menu();
                    }
                }
            });
        }
        ui.separator();
        if ui
            .add_enabled(
                has_active && self.last_effect.is_some(),
                crate::theme::CornerButton::new("Repeat Last Effect    Ctrl+F"),
            )
            .clicked()
        {
            self.repeat_last_effect();
            ui.close_menu();
        }
        ui.label("Applies to the active layer; a selection masks it.");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_covers_every_menu_spec_once() {
        let mut seen = std::collections::BTreeSet::new();
        for spec in EffectSpec::ALL {
            match EffectMenuId::from_spec(&spec) {
                Some(id) => {
                    assert!(
                        seen.insert(id.as_str()),
                        "spec maps to a duplicate menu id {}",
                        id.as_str()
                    );
                }
                None => {
                    assert!(
                        matches!(
                            spec,
                            EffectSpec::SharpenLaplacian { .. }
                                | EffectSpec::DirectionalEmboss { .. }
                        ),
                        "unmapped spec has no menu exemption"
                    );
                }
            }
        }
        let ai_only = EffectMenuId::ALL
            .iter()
            .filter(|id| id.category() == EffectCategory::Ai)
            .count();
        assert_eq!(seen.len() + ai_only, EffectMenuId::ALL.len());
        for id in EffectMenuId::ALL {
            if id.category() != EffectCategory::Ai {
                assert!(seen.contains(id.as_str()));
            }
            assert!(!id.label().is_empty());
            assert_eq!(EffectMenuId::parse(id.as_str()), Some(id));
        }
        let mut labels = std::collections::BTreeSet::new();
        for id in EffectMenuId::ALL {
            assert!(labels.insert(id.label()), "duplicate label {}", id.label());
        }
        for category in EffectCategory::ALL {
            assert!(
                EffectMenuId::in_category(category).next().is_some(),
                "empty category {}",
                category.label()
            );
        }
    }

    #[test]
    fn push_recent_moves_duplicates_and_caps() {
        let mut recent = Vec::new();
        for id in [
            EffectMenuId::Invert,
            EffectMenuId::Blur,
            EffectMenuId::Sepia,
            EffectMenuId::Clouds,
            EffectMenuId::Emboss,
            EffectMenuId::Invert,
        ] {
            push_recent(&mut recent, id);
        }
        assert_eq!(recent.len(), MAX_RECENT_EFFECTS);
        assert_eq!(recent[0], EffectMenuId::Invert);
        assert_eq!(
            recent,
            vec![
                EffectMenuId::Invert,
                EffectMenuId::Emboss,
                EffectMenuId::Clouds,
                EffectMenuId::Sepia,
                EffectMenuId::Blur,
            ]
        );
    }

    #[test]
    fn invoke_records_recent_and_opens_the_same_dialog() {
        let mut app = EditorApp::test_new(vpaint_core::Document::new(4, 4));
        app.invoke_effect_menu(EffectMenuId::Blur);
        assert_eq!(app.recent_effects, vec![EffectMenuId::Blur]);
        assert!(app.show_blur_dialog);
        app.invoke_effect_menu(EffectMenuId::Invert);
        assert_eq!(
            app.recent_effects,
            vec![EffectMenuId::Invert, EffectMenuId::Blur]
        );
        assert_eq!(
            app.current_settings().recent_effects,
            vec!["invert".to_owned(), "blur".to_owned()]
        );
        assert!(app.pending_direct_effect.is_some() || app.last_effect == Some(EffectSpec::Invert));
    }

    #[test]
    fn dither_category_contains_all_dithers_but_not_halftone() {
        assert!(EffectCategory::ALL.contains(&EffectCategory::Dither));
        for id in [
            EffectMenuId::Bayer,
            EffectMenuId::Atkinson,
            EffectMenuId::FloydSteinberg,
            EffectMenuId::PaletteDither,
            EffectMenuId::BlueNoise,
        ] {
            assert_eq!(id.category(), EffectCategory::Dither);
        }
        assert_eq!(EffectMenuId::Halftone.category(), EffectCategory::Stylize);
        assert_eq!(EffectCategory::Ai.label(), "AI Effects");
        for id in [
            EffectMenuId::AiUpscale,
            EffectMenuId::AiDenoise,
            EffectMenuId::AiSharpen,
            EffectMenuId::AiColorize,
            EffectMenuId::ObjectEraser,
            EffectMenuId::RemoveBackground,
            EffectMenuId::AiModels,
        ] {
            assert_eq!(id.category(), EffectCategory::Ai);
        }
    }

    #[test]
    fn sanitize_drops_unknown_and_duplicates() {
        let cleaned = sanitize_recent_ids(vec![
            "nope".to_owned(),
            "invert".to_owned(),
            "invert".to_owned(),
            "blur".to_owned(),
            "sepia".to_owned(),
            "clouds".to_owned(),
            "emboss".to_owned(),
            "noise".to_owned(),
        ]);
        assert_eq!(cleaned, vec!["invert", "blur", "sepia", "clouds", "emboss"]);
    }
}
