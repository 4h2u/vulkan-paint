# PDF Export (v1.10)

Single-page PDF 1.4, without external tools.

## Structure

5 objects: Catalog, Pages, Page, Contents, Image XObject; xref/trailer;
content stream `q w 0 0 h x y cm /Im0 Do Q`; image as RGB8 with
`FlateDecode` (zlib).

## Pages

| Format | Dimensions |
|---|---|
| A4 | 595.28 × 841.89 pt |
| Letter | 612 × 792 pt |
| Image size | Image dimension in pt (1 px = 1 pt), no margin |

- A4/Letter: image proportionally fit into `page − 2·margin` and centered
- Margin 0–144 pt (NaN→36), image size ignores the margin
- PDF 1.4 coordinate limit 14,400 pt per page

## Pixels

- `doc.composite()` (visible layers/groups)
- Alpha flattened over white
- zlib deflate, deterministic bytes

## UI

**File → Export as PDF…** → path → options dialog (A4/Letter/Image size,
margin) → Export. Status/MRU, no history change.

## Verification

- IO 75 tests + 1 doctest; 12 PDF tests
- QA 10 tests (`tests/qa/tests/pdf_export.rs`) including an independent xref parser
  and FlateDecode payload == composite over white
- External dev validation: `pdfinfo` (A4, 1 page), Ghostscript rendering
- Total: 522 workspace + 437 QA, 33 headless Vulkan tests

## Printing (v1.56)

- **File → Print… / Ctrl+P**
- Paper format A4/Letter/Image size, margin 0–100 pt, copies 1–99
- **Print** creates a temporary PDF and calls `lp -n <copies> <pdf>`
  (separate arguments, no shell); if `lp` is missing, a hint about
  PDF export appears
- **PDF Preview** opens the temporary PDF with `xdg-open`
- Temp PDF is cleaned up after printing; preview keeps the file
