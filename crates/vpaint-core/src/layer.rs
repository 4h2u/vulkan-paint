use serde::{Deserialize, Serialize};

use crate::{blend::BlendMode, surface::Surface};

pub type LayerId = u64;

/// One image layer. Pixels are straight-alpha `RGBA8` and have the document
/// size; `opacity` and `blend_mode` are applied by the compositor, not by
/// painting into the layer.
#[derive(Clone, Debug, PartialEq)]
pub struct Layer {
    pub id: LayerId,
    pub name: String,
    pub visible: bool,
    pub opacity: f32,
    pub blend_mode: BlendMode,
    pub surface: Surface,
}

impl Layer {
    pub fn new(id: LayerId, name: impl Into<String>, surface: Surface) -> Self {
        Self {
            id,
            name: name.into(),
            visible: true,
            opacity: 1.0,
            blend_mode: BlendMode::Normal,
            surface,
        }
    }

    pub fn from_surface(id: LayerId, name: impl Into<String>, surface: Surface) -> Self {
        Self::new(id, name, surface)
    }

    /// Clamp the opacity to `[0, 1]`; NaN is ignored so a bad slider value cannot
    /// poison the compositor.
    pub fn set_opacity(&mut self, opacity: f32) {
        if opacity.is_finite() {
            self.opacity = opacity.clamp(0.0, 1.0);
        }
    }

    pub fn set_blend_mode(&mut self, mode: BlendMode) {
        self.blend_mode = mode;
    }

    /// A layer contributes to the composite only if it is visible and has
    /// non-zero opacity.
    pub fn contributes(&self) -> bool {
        self.visible && self.opacity > 0.0
    }
}

/// Serializable layer metadata without the pixel payload; used by the project
/// format and the UI layer panel.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LayerMeta {
    pub id: LayerId,
    pub name: String,
    pub visible: bool,
    pub opacity: f32,
    pub blend_mode: BlendMode,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_layer_defaults() {
        let layer = Layer::new(7, "Paint", Surface::transparent(2, 2));
        assert_eq!(layer.id, 7);
        assert_eq!(layer.name, "Paint");
        assert!(layer.visible);
        assert_eq!(layer.opacity, 1.0);
        assert_eq!(layer.blend_mode, BlendMode::Normal);
        assert!(layer.contributes());
    }

    #[test]
    fn set_opacity_clamps_and_ignores_nan() {
        let mut layer = Layer::from_surface(1, "L", Surface::transparent(1, 1));
        layer.set_opacity(0.5);
        assert_eq!(layer.opacity, 0.5);
        layer.set_opacity(2.0);
        assert_eq!(layer.opacity, 1.0);
        layer.set_opacity(f32::NAN);
        assert_eq!(layer.opacity, 1.0);
        layer.set_opacity(-1.0);
        assert_eq!(layer.opacity, 0.0);
        assert!(!layer.contributes());
        layer.visible = false;
        assert!(!layer.contributes());
    }

    #[test]
    fn layer_meta_serializes_blend_mode_by_name() {
        let layer = Layer::new(3, "Top", Surface::transparent(1, 1));
        let meta = LayerMeta {
            id: layer.id,
            name: layer.name.clone(),
            visible: layer.visible,
            opacity: layer.opacity,
            blend_mode: BlendMode::Screen,
        };
        let json = serde_json::to_string(&meta).unwrap();
        assert!(json.contains("\"screen\""), "json: {json}");
        let back: LayerMeta = serde_json::from_str(&json).unwrap();
        assert_eq!(back, meta);
    }
}
