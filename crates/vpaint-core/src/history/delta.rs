//! Explicit before/after document deltas used by history transitions.
//!
//! Only changed layer content and structure are stored. Surfaces inside a
//! changed layer remain COW/Arc values; untouched layers are referenced by the
//! current document during application and allocate no delta payload.

use std::collections::{BTreeMap, HashMap};

use crate::{DocumentSnapshot, Layer, LayerId, LayerMaskRevision, Selection};

#[derive(Clone, Copy, Debug)]
pub enum DeltaDirection {
    Before,
    After,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct LayerOrder {
    id: LayerId,
    children: Vec<LayerOrder>,
}

#[derive(Clone, Debug)]
pub(super) struct LayerDelta {
    pub(super) id: LayerId,
    before: Option<Layer>,
    after: Option<Layer>,
}

#[derive(Clone, Debug)]
pub(super) struct StructureDelta {
    before: Vec<LayerOrder>,
    after: Vec<LayerOrder>,
}

#[derive(Clone, Debug)]
pub struct DocumentDelta {
    canvas: Option<((u32, u32), (u32, u32))>,
    active_path: Option<(Vec<usize>, Vec<usize>)>,
    active_layer: Option<(usize, usize)>,
    selection: Option<(Option<Selection>, Option<Selection>)>,
    next_layer_id: Option<(LayerId, LayerId)>,
    name: Option<(String, String)>,
    dpi: Option<((f32, f32), (f32, f32))>,
    pub(super) layers: Vec<LayerDelta>,
    pub(super) structure: Option<StructureDelta>,
}

fn order(layers: &[Layer]) -> Vec<LayerOrder> {
    layers
        .iter()
        .map(|layer| LayerOrder {
            id: layer.id,
            children: order(&layer.children),
        })
        .collect()
}

fn flatten_refs<'a>(layers: &'a [Layer], out: &mut BTreeMap<LayerId, &'a Layer>) {
    for layer in layers {
        out.insert(layer.id, layer);
        flatten_refs(&layer.children, out);
    }
}

fn shallow(layer: &Layer) -> Layer {
    let mut layer = layer.clone();
    layer.children.clear();
    layer
}

fn mask_revision(layer: &Layer) -> Option<crate::LayerMaskRevision> {
    layer.mask.as_ref().map(|mask| LayerMaskRevision {
        surface: mask.surface.revision(),
        density: mask.density.to_bits(),
        feather: mask.feather.to_bits(),
        invert: mask.invert,
        enabled: mask.enabled,
    })
}

fn direct_content_equal(before: &Layer, after: &Layer) -> bool {
    before.id == after.id
        && before.name == after.name
        && before.visible == after.visible
        && before.opacity.to_bits() == after.opacity.to_bits()
        && before.blend_mode == after.blend_mode
        && before.surface.revision() == after.surface.revision()
        && mask_revision(before) == mask_revision(after)
        && before.adjustment == after.adjustment
        && before.adjustment_enabled == after.adjustment_enabled
        && before.is_group() == after.is_group()
}

impl DocumentDelta {
    pub fn between(before: &DocumentSnapshot, after: &DocumentSnapshot) -> Self {
        let canvas = ((before.width, before.height) != (after.width, after.height))
            .then_some(((before.width, before.height), (after.width, after.height)));
        let active_path = (before.active_path != after.active_path)
            .then_some((before.active_path.clone(), after.active_path.clone()));
        let active_layer = (before.active_layer != after.active_layer)
            .then_some((before.active_layer, after.active_layer));
        let selection = (before.selection != after.selection)
            .then_some((before.selection.clone(), after.selection.clone()));
        let next_layer_id = (before.next_layer_id != after.next_layer_id)
            .then_some((before.next_layer_id, after.next_layer_id));
        let name = (before.name != after.name).then_some((before.name.clone(), after.name.clone()));
        let dpi = ((before.dpi_x.to_bits(), before.dpi_y.to_bits())
            != (after.dpi_x.to_bits(), after.dpi_y.to_bits()))
            .then_some(((before.dpi_x, before.dpi_y), (after.dpi_x, after.dpi_y)));

        let before_order = order(&before.layers);
        let after_order = order(&after.layers);
        let structure = (before_order != after_order).then_some(StructureDelta {
            before: before_order,
            after: after_order,
        });
        let mut before_layers = BTreeMap::new();
        let mut after_layers = BTreeMap::new();
        flatten_refs(&before.layers, &mut before_layers);
        flatten_refs(&after.layers, &mut after_layers);
        let ids: std::collections::BTreeSet<_> = before_layers
            .keys()
            .chain(after_layers.keys())
            .copied()
            .collect();
        let layers = ids
            .into_iter()
            .filter_map(|id| {
                let before_layer = before_layers.get(&id).copied();
                let after_layer = after_layers.get(&id).copied();
                let changed = match (before_layer, after_layer) {
                    (Some(before), Some(after)) => !direct_content_equal(before, after),
                    _ => true,
                };
                changed.then_some(LayerDelta {
                    id,
                    before: before_layer.map(shallow),
                    after: after_layer.map(shallow),
                })
            })
            .collect();
        Self {
            canvas,
            active_path,
            active_layer,
            selection,
            next_layer_id,
            name,
            dpi,
            layers,
            structure,
        }
    }

    fn target<T>(direction: DeltaDirection, before: T, after: T) -> T {
        match direction {
            DeltaDirection::Before => before,
            DeltaDirection::After => after,
        }
    }

    fn find_mut<'a>(layers: &'a mut [Layer], id: LayerId) -> Option<&'a mut Layer> {
        for layer in layers {
            if layer.id == id {
                return Some(layer);
            }
            if let Some(found) = Self::find_mut(&mut layer.children, id) {
                return Some(found);
            }
        }
        None
    }

    fn take_layers(layers: &mut Vec<Layer>, out: &mut HashMap<LayerId, Layer>) -> Option<()> {
        for layer in std::mem::take(layers) {
            let id = layer.id;
            let mut layer = layer;
            Self::take_layers(&mut layer.children, out)?;
            if out.insert(id, layer).is_some() {
                return None;
            }
        }
        Some(())
    }

    fn build_order(
        order: &[LayerOrder],
        available: &mut HashMap<LayerId, Layer>,
        seen: &mut std::collections::HashSet<LayerId>,
    ) -> Option<Vec<Layer>> {
        let mut result = Vec::with_capacity(order.len());
        for entry in order {
            if !seen.insert(entry.id) {
                return None;
            }
            let mut layer = available.remove(&entry.id)?;
            let children = Self::build_order(&entry.children, available, seen)?;
            *layer.children_mut() = children;
            result.push(layer);
        }
        Some(result)
    }

    pub fn apply(
        &self,
        mut current: DocumentSnapshot,
        direction: DeltaDirection,
    ) -> Option<DocumentSnapshot> {
        if let Some((before, after)) = self.canvas {
            (current.width, current.height) = Self::target(direction, before, after);
        }
        if let Some((before, after)) = &self.active_path {
            current.active_path = Self::target(direction, before.clone(), after.clone());
        }
        if let Some((before, after)) = self.active_layer {
            current.active_layer = Self::target(direction, before, after);
        }
        if let Some((before, after)) = &self.selection {
            current.selection = Self::target(direction, before.clone(), after.clone());
        }
        if let Some((before, after)) = self.next_layer_id {
            current.next_layer_id = Self::target(direction, before, after);
        }
        if let Some((before, after)) = &self.name {
            current.name = Self::target(direction, before.clone(), after.clone());
        }
        if let Some((before, after)) = self.dpi {
            (current.dpi_x, current.dpi_y) = Self::target(direction, before, after);
        }

        if let Some(structure) = &self.structure {
            let order = Self::target(direction, &structure.before, &structure.after);
            let mut available = HashMap::new();
            Self::take_layers(&mut current.layers, &mut available)?;
            for change in &self.layers {
                let target = Self::target(direction, &change.before, &change.after);
                match target {
                    Some(layer) => {
                        available.insert(change.id, shallow(layer));
                    }
                    None => {
                        available.remove(&change.id);
                    }
                }
            }
            let mut seen = std::collections::HashSet::new();
            current.layers = Self::build_order(order, &mut available, &mut seen)?;
            if !available.is_empty() {
                return None;
            }
        } else {
            for change in &self.layers {
                if change.before.is_none() || change.after.is_none() {
                    return None;
                }
                let target =
                    Self::target(direction, change.before.as_ref(), change.after.as_ref())?;
                let existing = Self::find_mut(&mut current.layers, change.id)?;
                let children = std::mem::take(existing.children_mut());
                let mut replacement = shallow(target);
                *replacement.children_mut() = children;
                *existing = replacement;
            }
        }
        Some(current)
    }

    pub fn visit_layers(&self, mut visitor: impl FnMut(&Layer)) {
        for layer in self
            .layers
            .iter()
            .flat_map(|delta| [&delta.before, &delta.after])
            .flatten()
        {
            visitor(layer);
        }
    }

    pub fn fixed_bytes(&self) -> u64 {
        let mut bytes = 128u64;
        if let Some((before, after)) = &self.active_path {
            bytes += (before.len() + after.len()) as u64 * 8;
        }
        if let Some((before, after)) = &self.selection {
            for selection in [before, after].into_iter().flatten() {
                bytes += crate::SELECTION_OVERHEAD_BYTES + selection.mask().len() as u64;
            }
        }
        if let Some((before, after)) = &self.name {
            bytes += (before.len() + after.len()) as u64;
        }
        bytes
    }
}
