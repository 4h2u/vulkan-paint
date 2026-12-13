use serde::{Deserialize, Serialize};

/// Editor tool selection. The enum is serialized (snake_case) with the project
/// file, so variant names are part of the `.vpaint` format.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tool {
    #[default]
    Brush,
    Eraser,
    RectSelect,
    EllipseSelect,
    LassoSelect,
    /// Color-keyed click selection (see [`crate::selection::magic_wand`]).
    MagicWand,
    Move,
    Fill,
    /// Linear/radial gradient tool (see [`crate::gradient::paint_gradient`]).
    Gradient,
    /// Clone-stamp tool (see [`crate::clone_stamp`]).
    CloneStamp,
    /// Replace-colour tool (see [`crate::recolor`]).
    Recolor,
    Eyedropper,
    /// Filled/outlined rectangle shape tool (see [`crate::shapes::paint_rect`]).
    RectangleShape,
    /// Filled/outlined ellipse shape tool.
    EllipseShape,
    /// Stroked line shape tool (see [`crate::shapes::paint_line_shape`]).
    LineShape,
    /// Text tool (rasterised by the app).
    Text,
    /// Hard 1-pixel Bresenham pencil (see [`crate::brush::paint_pencil_line`]).
    Pencil,
    /// Freeform polygon shape (see [`crate::shapes::paint_polygon_shape`]).
    FreeformShape,
}

impl Tool {
    pub const ALL: [Self; 18] = [
        Self::Brush,
        Self::Eraser,
        Self::RectSelect,
        Self::EllipseSelect,
        Self::LassoSelect,
        Self::MagicWand,
        Self::Move,
        Self::Fill,
        Self::Gradient,
        Self::CloneStamp,
        Self::Recolor,
        Self::Eyedropper,
        Self::RectangleShape,
        Self::EllipseShape,
        Self::LineShape,
        Self::Text,
        Self::Pencil,
        Self::FreeformShape,
    ];

    pub const COUNT: usize = Self::ALL.len();

    pub const fn label(self) -> &'static str {
        match self {
            Self::Brush => "Brush",
            Self::Eraser => "Eraser",
            Self::RectSelect => "Rectangle Select",
            Self::EllipseSelect => "Ellipse Select",
            Self::LassoSelect => "Lasso Select",
            Self::MagicWand => "Magic Wand",
            Self::Move => "Move",
            Self::Fill => "Fill",
            Self::Gradient => "Gradient",
            Self::CloneStamp => "Clone Stamp",
            Self::Recolor => "Recolor",
            Self::Eyedropper => "Eyedropper",
            Self::RectangleShape => "Rectangle",
            Self::EllipseShape => "Ellipse",
            Self::LineShape => "Line",
            Self::Text => "Text",
            Self::Pencil => "Pencil",
            Self::FreeformShape => "Freeform Shape",
        }
    }

    pub const fn is_selection(self) -> bool {
        matches!(
            self,
            Self::RectSelect | Self::EllipseSelect | Self::LassoSelect | Self::MagicWand
        )
    }

    pub const fn is_paint(self) -> bool {
        matches!(
            self,
            Self::Brush
                | Self::Eraser
                | Self::Fill
                | Self::Gradient
                | Self::CloneStamp
                | Self::Recolor
                | Self::Pencil
        )
    }

    /// Shape tools driven by [`crate::shapes`] helpers.
    pub const fn is_shape(self) -> bool {
        matches!(
            self,
            Self::RectangleShape | Self::EllipseShape | Self::LineShape | Self::FreeformShape
        )
    }

    pub const fn is_text(self) -> bool {
        matches!(self, Self::Text)
    }

    /// Single-key shortcut from the UI contract (`B/E/M/F/I`). Selection tools
    /// cycle via the toolbar instead, so they have no unique key.
    pub const fn shortcut(self) -> Option<char> {
        match self {
            Self::Brush => Some('b'),
            Self::Eraser => Some('e'),
            Self::MagicWand => Some('w'),
            Self::Move => Some('m'),
            Self::Fill => Some('f'),
            Self::Gradient => Some('g'),
            Self::CloneStamp => Some('s'),
            Self::Recolor => Some('r'),
            Self::Eyedropper => Some('i'),
            Self::RectangleShape => Some('u'),
            Self::EllipseShape => Some('o'),
            Self::LineShape => Some('l'),
            Self::Text => Some('t'),
            Self::Pencil => Some('p'),
            Self::FreeformShape => Some('k'),
            Self::RectSelect | Self::EllipseSelect | Self::LassoSelect => None,
        }
    }

    pub fn from_shortcut(key: char) -> Option<Self> {
        match key.to_ascii_lowercase() {
            'b' => Some(Self::Brush),
            'e' => Some(Self::Eraser),
            'w' => Some(Self::MagicWand),
            'm' => Some(Self::Move),
            'f' => Some(Self::Fill),
            'g' => Some(Self::Gradient),
            's' => Some(Self::CloneStamp),
            'r' => Some(Self::Recolor),
            'i' => Some(Self::Eyedropper),
            'u' => Some(Self::RectangleShape),
            'o' => Some(Self::EllipseShape),
            'l' => Some(Self::LineShape),
            't' => Some(Self::Text),
            'p' => Some(Self::Pencil),
            'k' => Some(Self::FreeformShape),
            _ => None,
        }
    }
}

impl std::fmt::Display for Tool {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.label())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_tool_has_a_label_and_unique_position() {
        assert_eq!(Tool::ALL.len(), Tool::COUNT);
        let mut labels: Vec<&str> = Tool::ALL.iter().map(|t| t.label()).collect();
        labels.sort_unstable();
        labels.dedup();
        assert_eq!(labels.len(), Tool::COUNT, "labels must be unique");
    }

    #[test]
    fn tool_classification() {
        assert!(Tool::RectSelect.is_selection());
        assert!(Tool::EllipseSelect.is_selection());
        assert!(Tool::LassoSelect.is_selection());
        assert!(Tool::MagicWand.is_selection());
        assert!(!Tool::Brush.is_selection());
        assert!(Tool::Brush.is_paint());
        assert!(Tool::Eraser.is_paint());
        assert!(Tool::Fill.is_paint());
        assert!(Tool::Gradient.is_paint());
        assert!(Tool::CloneStamp.is_paint());
        assert!(!Tool::CloneStamp.is_selection());
        assert!(Tool::Recolor.is_paint());
        assert_eq!(Tool::Recolor.shortcut(), Some('r'));
        assert!(!Tool::Gradient.is_selection());
        assert!(!Tool::Gradient.is_shape());
        assert!(!Tool::Move.is_paint());
        assert!(Tool::RectangleShape.is_shape());
        assert!(Tool::EllipseShape.is_shape());
        assert!(Tool::LineShape.is_shape());
        assert!(!Tool::Text.is_shape());
        assert!(Tool::Text.is_text());
        assert!(Tool::Pencil.is_paint());
        assert!(!Tool::Pencil.is_shape());
        assert_eq!(Tool::Pencil.shortcut(), Some('p'));
        assert!(Tool::FreeformShape.is_shape());
        assert!(!Tool::FreeformShape.is_paint());
        assert_eq!(Tool::FreeformShape.shortcut(), Some('k'));
        assert!(!Tool::Brush.is_shape());
    }

    #[test]
    fn shortcuts_roundtrip() {
        for tool in Tool::ALL {
            if let Some(key) = tool.shortcut() {
                assert_eq!(Tool::from_shortcut(key), Some(tool));
                assert_eq!(Tool::from_shortcut(key.to_ascii_uppercase()), Some(tool));
            }
        }
        assert_eq!(Tool::from_shortcut('x'), None);
        assert_eq!(Tool::default(), Tool::Brush);
    }

    #[test]
    fn serde_names_are_stable() {
        assert_eq!(
            serde_json::to_string(&Tool::LassoSelect).unwrap(),
            "\"lasso_select\""
        );
        assert_eq!(
            serde_json::to_string(&Tool::FreeformShape).unwrap(),
            "\"freeform_shape\""
        );
        assert_eq!(serde_json::to_string(&Tool::Pencil).unwrap(), "\"pencil\"");
        let back: Tool = serde_json::from_str("\"rect_select\"").unwrap();
        assert_eq!(back, Tool::RectSelect);
    }
}
