# Move Selected Pixels (v1.17)

Move tool (**M**) with an active bitmap layer and a non-empty selection:

1. **Lift:** selected pixels are copied into a floating surface
   (`alpha × coverage`); the source is reduced by `coverage`.
2. **Drag:** base (cleaned-up layer) + floating at offset are recomposited;
   the selection moves with it.
3. **Release:** commit as **one** undo step "Move Selection";
   without movement the original remains exactly (no history entry).

Without a selection or with an empty selection the tool moves the
whole layer as before ("Layer: Move"). Group selection blocks.

## Formulas

- Floating α = `floor(α · cov / 255)`
- Base α = `floor(α · (255 − cov) / 255)`
- Alpha split loses ≤1 LSB
- Offset 0 ⇒ byte-exact original
- Selection shift with canvas clipping

## Verification

- App 127 tests (7 lift/move tests, group guard, no-op history)
- QA `tests/move_selected_contract.rs` 8 tests
- Total: 568 workspace + 492 QA, 33 headless Vulkan tests
