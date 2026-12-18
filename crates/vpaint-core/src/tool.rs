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
    /// Canvas zoom tool (no pixel painting; app-level view transform).
    Zoom,
    /// Canvas pan tool (no pixel painting; app-level view transform).
    Pan,
    /// Move the current selection mask (app-level, uses
    /// [`crate::selection::Selection::translate`]).
    MoveSelection,
    /// Quadratic Bézier curve shape (see
    /// [`crate::shapes::paint_curve_shape`]).
    CurveShape,
    /// Rounded rectangle in the shape group (`O`).
    RoundedRect,
    /// Crop the document to the dragged rectangle.
    Crop,
    /// Smear existing colour along the stroke.
    Smudge,
    /// Local blur brush.
    BlurBrush,
    /// Local sharpen brush.
    SharpenBrush,
    /// Lighten along the stroke.
    Dodge,
    /// Darken along the stroke.
    Burn,
    /// Guides/measurement; does not mutate pixels.
    Measure,
    Healing,
    Path,
    Liquify,
}

impl Tool {
    pub const ALL: [Self; 33] = [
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
        Self::Zoom,
        Self::Pan,
        Self::MoveSelection,
        Self::CurveShape,
        Self::RoundedRect,
        Self::Crop,
        Self::Smudge,
        Self::BlurBrush,
        Self::SharpenBrush,
        Self::Dodge,
        Self::Burn,
        Self::Measure,
        Self::Healing,
        Self::Path,
        Self::Liquify,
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
            Self::Zoom => "Zoom",
            Self::Pan => "Pan",
            Self::MoveSelection => "Move Selection",
            Self::CurveShape => "Curve",
            Self::RoundedRect => "Rounded Rect",
            Self::Crop => "Crop",
            Self::Smudge => "Smudge",
            Self::BlurBrush => "Blur",
            Self::SharpenBrush => "Sharpen",
            Self::Dodge => "Dodge",
            Self::Burn => "Burn",
            Self::Measure => "Measure",
            Self::Healing => "Healing",
            Self::Path => "Path / Text on path",
            Self::Liquify => "Liquify",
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
                | Self::Smudge
                | Self::BlurBrush
                | Self::SharpenBrush
                | Self::Dodge
                | Self::Burn
        )
    }

    /// Shape tools driven by [`crate::shapes`] helpers.
    pub const fn is_shape(self) -> bool {
        matches!(
            self,
            Self::RectangleShape
                | Self::EllipseShape
                | Self::LineShape
                | Self::CurveShape
                | Self::FreeformShape
                | Self::RoundedRect
        )
    }

    pub const fn is_text(self) -> bool {
        matches!(self, Self::Text)
    }

    /// Paint.NET selection group (`S` cycles through it).
    pub const SELECT_SHORTCUT_GROUP: [Self; 4] = [
        Self::RectSelect,
        Self::LassoSelect,
        Self::EllipseSelect,
        Self::MagicWand,
    ];

    /// Paint.NET shape group (`O` cycles through it).
    pub const SHAPE_SHORTCUT_GROUP: [Self; 6] = [
        Self::LineShape,
        Self::CurveShape,
        Self::RectangleShape,
        Self::EllipseShape,
        Self::FreeformShape,
        Self::RoundedRect,
    ];

    /// Paint.NET move group (`M` cycles through it).
    pub const MOVE_SHORTCUT_GROUP: [Self; 2] = [Self::Move, Self::MoveSelection];

    /// Paint.NET single-key shortcut of the tool.
    ///
    /// Tools inside a shortcut group share the group key: `S` = selection group
    /// ([`Self::SELECT_SHORTCUT_GROUP`]), `O` = shape group
    /// ([`Self::SHAPE_SHORTCUT_GROUP`]) and `M` = move group
    /// ([`Self::MOVE_SHORTCUT_GROUP`]); use [`Self::shortcut_cycle`] for the
    /// repeat/Shift direction. All other tools have unique keys
    /// (`B/E/F/G/P/L/R/K/T/Z/H`).
    pub const fn shortcut(self) -> Option<char> {
        match self {
            Self::Brush => Some('b'),
            Self::Eraser => Some('e'),
            Self::Fill => Some('f'),
            Self::Gradient => Some('g'),
            Self::Pencil => Some('p'),
            Self::CloneStamp => Some('l'),
            Self::Recolor => Some('r'),
            Self::Eyedropper => Some('k'),
            Self::Text => Some('t'),
            Self::Zoom => Some('z'),
            Self::Pan => Some('h'),
            Self::RectSelect | Self::LassoSelect | Self::EllipseSelect | Self::MagicWand => {
                Some('s')
            }
            Self::LineShape
            | Self::CurveShape
            | Self::RectangleShape
            | Self::EllipseShape
            | Self::FreeformShape
            | Self::RoundedRect => Some('o'),
            Self::Move | Self::MoveSelection => Some('m'),
            Self::Crop => Some('c'),
            Self::Smudge => Some('n'),
            Self::BlurBrush => Some('j'),
            Self::SharpenBrush => Some('a'),
            Self::Dodge => Some('d'),
            Self::Burn => Some('q'),
            Self::Measure => None,
            Self::Healing => None,
            Self::Path => None,
            Self::Liquify => None,
        }
    }

    /// Static shortcut group of this tool, in Paint.NET cycling order, or
    /// `None` for tools with a unique key.
    pub const fn shortcut_group(self) -> Option<&'static [Self]> {
        match self {
            Self::RectSelect | Self::LassoSelect | Self::EllipseSelect | Self::MagicWand => {
                Some(&Self::SELECT_SHORTCUT_GROUP)
            }
            Self::LineShape
            | Self::CurveShape
            | Self::RectangleShape
            | Self::EllipseShape
            | Self::FreeformShape
            | Self::RoundedRect => Some(&Self::SHAPE_SHORTCUT_GROUP),
            Self::Move | Self::MoveSelection => Some(&Self::MOVE_SHORTCUT_GROUP),
            _ => None,
        }
    }

    /// Next (`backwards == false`) or previous tool inside this tool's shortcut
    /// group, wrapping around. `None` for tools without a group.
    ///
    /// UI rule: when the key of the current tool is pressed again within the
    /// Paint.NET repeat window, advance with this function (Shift = backwards);
    /// otherwise [`Self::from_shortcut`] selects the first group member.
    pub fn shortcut_cycle(self, backwards: bool) -> Option<Self> {
        let group = self.shortcut_group()?;
        let index = group.iter().position(|tool| *tool == self)?;
        let len = group.len();
        let next = if backwards {
            (index + len - 1) % len
        } else {
            (index + 1) % len
        };
        Some(group[next])
    }

    /// First member of the shortcut group for `key` (or the unique tool).
    pub fn shortcut_group_for(key: char) -> Option<&'static [Self]> {
        match key.to_ascii_lowercase() {
            's' => Some(&Self::SELECT_SHORTCUT_GROUP),
            'o' => Some(&Self::SHAPE_SHORTCUT_GROUP),
            'm' => Some(&Self::MOVE_SHORTCUT_GROUP),
            _ => None,
        }
    }

    /// Paint.NET key mapping; group keys return the first member of the group
    /// (Rectangle Select for `S`, Line for `O`, Move for `M`).
    pub fn from_shortcut(key: char) -> Option<Self> {
        match key.to_ascii_lowercase() {
            'b' => Some(Self::Brush),
            'e' => Some(Self::Eraser),
            'f' => Some(Self::Fill),
            'g' => Some(Self::Gradient),
            'p' => Some(Self::Pencil),
            'l' => Some(Self::CloneStamp),
            'r' => Some(Self::Recolor),
            'k' => Some(Self::Eyedropper),
            't' => Some(Self::Text),
            'z' => Some(Self::Zoom),
            'h' => Some(Self::Pan),
            's' => Some(Self::SELECT_SHORTCUT_GROUP[0]),
            'o' => Some(Self::SHAPE_SHORTCUT_GROUP[0]),
            'm' => Some(Self::MOVE_SHORTCUT_GROUP[0]),
            'c' => Some(Self::Crop),
            'n' => Some(Self::Smudge),
            'j' => Some(Self::BlurBrush),
            'a' => Some(Self::SharpenBrush),
            'd' => Some(Self::Dodge),
            'q' => Some(Self::Burn),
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
        assert_eq!(Tool::FreeformShape.shortcut(), Some('o'));
        assert!(Tool::CurveShape.is_shape());
        assert!(!Tool::CurveShape.is_paint());
        assert_eq!(Tool::CurveShape.shortcut(), Some('o'));
        assert_eq!(Tool::CurveShape.label(), "Curve");
        assert!(!Tool::Brush.is_shape());
        // Paint.NET hotkey additions.
        assert_eq!(Tool::CloneStamp.shortcut(), Some('l'));
        assert_eq!(Tool::Eyedropper.shortcut(), Some('k'));
        assert_eq!(Tool::Zoom.shortcut(), Some('z'));
        assert_eq!(Tool::Pan.shortcut(), Some('h'));
        assert_eq!(Tool::MoveSelection.shortcut(), Some('m'));
        for tool in [Tool::Zoom, Tool::Pan, Tool::MoveSelection] {
            assert!(!tool.is_paint(), "{tool:?} is not a paint tool");
            assert!(!tool.is_selection(), "{tool:?} is not a selection tool");
            assert!(!tool.is_shape(), "{tool:?} is not a shape tool");
            assert!(!tool.is_text(), "{tool:?} is not a text tool");
        }
        assert_eq!(Tool::Zoom.label(), "Zoom");
        assert_eq!(Tool::Pan.label(), "Pan");
        assert_eq!(Tool::MoveSelection.label(), "Move Selection");
    }

    #[test]
    fn shortcuts_roundtrip_and_groups() {
        // Unique tools map back to themselves; group members map to the first
        // group member.
        for tool in Tool::ALL {
            let Some(key) = tool.shortcut() else {
                continue;
            };
            let expected = tool.shortcut_group().map_or(tool, |group| group[0]);
            assert_eq!(Tool::from_shortcut(key), Some(expected), "{tool:?}");
            assert_eq!(
                Tool::from_shortcut(key.to_ascii_uppercase()),
                Some(expected),
                "{tool:?}"
            );
        }
        assert_eq!(Tool::from_shortcut('x'), None);
        assert_eq!(Tool::from_shortcut('i'), None, "K is the colour picker");
        assert_eq!(Tool::default(), Tool::Brush);
        // Paint.NET group contents and order.
        assert_eq!(
            Tool::SELECT_SHORTCUT_GROUP,
            [
                Tool::RectSelect,
                Tool::LassoSelect,
                Tool::EllipseSelect,
                Tool::MagicWand
            ]
        );
        assert_eq!(
            Tool::SHAPE_SHORTCUT_GROUP,
            [
                Tool::LineShape,
                Tool::CurveShape,
                Tool::RectangleShape,
                Tool::EllipseShape,
                Tool::FreeformShape,
                Tool::RoundedRect
            ]
        );
        assert_eq!(Tool::MOVE_SHORTCUT_GROUP, [Tool::Move, Tool::MoveSelection]);
        assert_eq!(
            Tool::shortcut_group_for('s'),
            Some(&Tool::SELECT_SHORTCUT_GROUP[..])
        );
        assert_eq!(
            Tool::shortcut_group_for('o'),
            Some(&Tool::SHAPE_SHORTCUT_GROUP[..])
        );
        assert_eq!(
            Tool::shortcut_group_for('m'),
            Some(&Tool::MOVE_SHORTCUT_GROUP[..])
        );
        assert_eq!(Tool::shortcut_group_for('b'), None);
        // Every group member shares the group key.
        for group in [
            &Tool::SELECT_SHORTCUT_GROUP[..],
            &Tool::SHAPE_SHORTCUT_GROUP[..],
            &Tool::MOVE_SHORTCUT_GROUP[..],
        ] {
            let key = group[0].shortcut();
            assert!(key.is_some());
            for tool in group {
                assert_eq!(tool.shortcut(), key, "{tool:?}");
                assert_eq!(tool.shortcut_group(), Some(group), "{tool:?}");
            }
        }
        // Forward/backward cycling wraps around; unique tools do not cycle.
        assert_eq!(
            Tool::RectSelect.shortcut_cycle(false),
            Some(Tool::LassoSelect)
        );
        assert_eq!(Tool::RectSelect.shortcut_cycle(true), Some(Tool::MagicWand));
        assert_eq!(
            Tool::MagicWand.shortcut_cycle(false),
            Some(Tool::RectSelect)
        );
        assert_eq!(
            Tool::MagicWand.shortcut_cycle(true),
            Some(Tool::EllipseSelect)
        );
        assert_eq!(
            Tool::LineShape.shortcut_cycle(false),
            Some(Tool::CurveShape)
        );
        assert_eq!(
            Tool::CurveShape.shortcut_cycle(false),
            Some(Tool::RectangleShape)
        );
        assert_eq!(Tool::CurveShape.shortcut_cycle(true), Some(Tool::LineShape));
        assert_eq!(
            Tool::FreeformShape.shortcut_cycle(false),
            Some(Tool::RoundedRect)
        );
        assert_eq!(
            Tool::RoundedRect.shortcut_cycle(false),
            Some(Tool::LineShape)
        );
        assert_eq!(
            Tool::LineShape.shortcut_cycle(true),
            Some(Tool::RoundedRect)
        );
        assert_eq!(Tool::Move.shortcut_cycle(false), Some(Tool::MoveSelection));
        assert_eq!(Tool::MoveSelection.shortcut_cycle(false), Some(Tool::Move));
        assert_eq!(Tool::MoveSelection.shortcut_cycle(true), Some(Tool::Move));
        assert_eq!(Tool::Brush.shortcut_cycle(false), None);
        assert_eq!(Tool::Brush.shortcut_group(), None);
        // Exact Paint.NET keys for the unique tools.
        let unique = [
            ('b', Tool::Brush),
            ('e', Tool::Eraser),
            ('f', Tool::Fill),
            ('g', Tool::Gradient),
            ('p', Tool::Pencil),
            ('l', Tool::CloneStamp),
            ('r', Tool::Recolor),
            ('k', Tool::Eyedropper),
            ('t', Tool::Text),
            ('z', Tool::Zoom),
            ('h', Tool::Pan),
            ('c', Tool::Crop),
            ('n', Tool::Smudge),
            ('j', Tool::BlurBrush),
            ('a', Tool::SharpenBrush),
            ('d', Tool::Dodge),
            ('q', Tool::Burn),
        ];
        for (key, tool) in unique {
            assert_eq!(tool.shortcut(), Some(key), "{tool:?}");
            assert_eq!(Tool::from_shortcut(key), Some(tool));
            assert_eq!(tool.shortcut_group(), None, "{tool:?}");
        }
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
        assert_eq!(serde_json::to_string(&Tool::Zoom).unwrap(), "\"zoom\"");
        assert_eq!(serde_json::to_string(&Tool::Pan).unwrap(), "\"pan\"");
        assert_eq!(
            serde_json::to_string(&Tool::MoveSelection).unwrap(),
            "\"move_selection\""
        );
        assert_eq!(
            serde_json::to_string(&Tool::CurveShape).unwrap(),
            "\"curve_shape\""
        );
        let back: Tool = serde_json::from_str("\"rect_select\"").unwrap();
        assert_eq!(back, Tool::RectSelect);
    }
}
