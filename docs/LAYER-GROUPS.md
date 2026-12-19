# Layer Groups (v0.4, one level)

## Model

`Layer` has `children: Vec<Layer>`; a group is created via
`Layer::group(id, name, width, height, children)` (transparent
placeholder surface). Children are bitmap layers; **one** group level
(nested groups are flattened/rejected on creation).

`Document`:

- `active_path: Vec<usize>` (`[top]` or `[top, child]`)
- `add_group(name)`, `group_layer(index,name)`, `ungroup(index)`,
  `move_layer_into_group(layer_index,group_index)`, `add_layer_to_group`
- `render_layers() -> Vec<Layer>`: flat GPU render list; a group is
  composited on the CPU into a synthetic bitmap, group metadata remains.

Composition: compose children from bottom to top, then apply group
`visible`/`opacity`/`blend_mode` to the result. `Document::composite()` is
the CPU reference, `GpuEngine` uses `render_layers()`.

## UI

Layers panel as a tree:

- Groups as `[Group · n children]` with a collapse arrow, children indented
- Selection via path (`set_active_path`)
- Visibility/opacity/blend for group and child
- Actions: New Group, + Child, Group, Ungroup, Move into Group,
  Delete/Duplicate/▲▼, Flatten — disallowed actions disabled/status
- Painting/effects/shapes/text only on bitmap children; group selection blocks these
- Structure edits are undoable, GPU dirty

## Project Format v2

Top-level entries `kind:"layer"` or `kind:"group"` with `children`;
groups have no PNG (computed placeholder). Loader still accepts flat v1;
v2 is written as soon as groups exist.
Nested groups are rejected with `IoError::NestedGroup`.

## Verification

- Core 234 tests, GPU 27 (6 group headless tests), IO 45 tests, App 55 tests
- QA 269 tests including an independent recursive group reference and v2 roundtrip
- Total: 362 workspace + 269 QA, 27 headless Vulkan tests
