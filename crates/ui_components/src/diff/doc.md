# diff

Readonly split and unified diff viewer (`Diff`, `DiffState`), patch parser, decoration indices, native tree-sitter highlighter with injections, prepared per-file presentation, and window text selection. Derived and streamlined from `gpui-component` 0.11.0 under Apache-2.0.

Not here: repository diffs or review persistence (`git_repo`, `review_core`, `nitpick`), icons/themes/strings (`ui_resources`), global `TextSelectionLayer` root wrapping the window.

## Files

- `mod.rs` — `init` keybindings under `UiDiff`, `Diff` view builders, virtualized row rendering, and theme-styled background compositing.
- `state.rs` — `DiffState` lifecycle, row projection, scroll anchoring, fold/collapse state, cached syntax style resolution, and background presentation scheduling.
- `selection.rs` — `CodeText`, `SelectionLayer`, `SelectionGeometry`, `Unified` counterpart offset mapping, word boundaries, and highlight layer sweeping.
- `document.rs` — readonly `DiffFile` document, line alignment pairs, hunks, tab-expanded display offsets, and test fixtures.
- `parser.rs` — unified and Git diff parser into `DiffFile` records.
- `decoration.rs` — `Rc`-backed pre-indexed line annotations, row decorations, span highlights, and gutter markers.
- `highlight.rs` — cached tree-sitter query compilation against `LanguageRegistry` and bounded recursive language injections.
- `presentation.rs` — per-file prepared syntax captures, theme style resolution, and sparse inline change ranges.
- `tests.rs`, `review_tests.rs`, `selection_tests.rs`, `parser_tests.rs`, `copy_tests.rs`, `newline_tests.rs`, `decoration_tests.rs` — pure `#[test]` unit suites covering parsing, projection, folding, highlighting, decorations, and selection mapping.

## Invariants

- Actions register in `ui_diff` and keybindings bind under `"UiDiff"` so calling `diff::init` alongside `gpui_component::init` never triggers a duplicate-action panic or double dispatch.
- Selection keys encode byte offsets into `DiffFile` source buffers because virtualized list items recycle off-screen runs before a drag or copy finishes.
- `CodeRun` tracks counterpart line indices on unchanged `Unified` rows so dragging from a removed line onto context lines resolves into `Original` coordinates on the first move, and `selected_source_range(&self, cx: &App)` computes line ranges directly from live window text selection so it stays consistent with `selected_text`.
- `SelectionLayer` always registers text bounds on prepaint and updates runs on paint because `TextSelection` hit-testing, multi-click selection, and window-level `Copy` depend on current frame runs.
- `DiffState` keys resolved syntax style caches on theme pointer identity and annotation remeasurement on `DiffAnnotations` pointer and key identity so steady-state repaints avoid per-line hash lookups and item remeasurement churn.
- `split_ratio` participates in `LayoutKey` during `Split` mode when soft wrapping or annotations are active because column widths affect wrapped line heights and annotation card widths.
- Split cells wrap both columns whenever either column has a line-ending notice or annotation card so center dividers stretch to full row height and short columns do not bleed background or hover fills beside opposite-side cards.
- Marker lane visibility is viewer-wide whenever markers and a marker renderer exist so code columns stay horizontally aligned across files and sides.
- Row, cell, fold, gutter, and marker element IDs scope by `(file, line)` because `AllFiles` renders multiple files directly inside a flat list without per-file wrapper elements.
- `keep_row_height_hint` checks exact viewport width equality (ignoring non-positive widths) because GPUI's `List` clears cached item heights on any exact width change, whereas layout/paint notifications use hysteresis to prevent sub-pixel re-render loops.
- Tree-sitter query caches validate grammar identity and query strings so `LanguageRegistry` updates take effect immediately, and `markdown_inline` gap normalization skips gaps overlapping non-combined injections while all batches execute in start-byte order so inline Markdown rules never overwrite fenced code blocks.
- Decoration tints composite directly into the row background via `composite_over` (falling back to straight-alpha composition on translucent bases because `Hsla::blend` preserves the receiver alpha) instead of stacking per-row overlay quads.

## Decisions

- **Apache-2.0 attribution**: derived from `gpui-component` 0.11.0 (Longbridge / GPUI Kit) with its `LICENSE-APACHE` retained at crate root.
- **Native tree-sitter injections**: enabled for all `LanguageRegistry` languages supplying `injections.scm` queries under bounded recursion, range, and byte caps.
- **Pure `#[test]` unit suite**: `gpui-pre` `=0.3.14` cannot activate `test-support` because `gpui-pre-bench-metrics` `=0.3.14` was not published on crates.io, so diff behavior is verified with GUI-less `#[test]` suites.
