# ui_components

In-workspace GPUI UI components, currently hosting the `diff` module (`Diff`, `DiffState`, parser, highlighter, presentation, and selection layers). Every component styles exclusively via `cx.theme()` and reads user-facing copy from `ui_resources::i18n::strings()`.

Not here: icons, bundled themes, and localized strings (`ui_resources`); repository git state, diff links, and review persistence (`git_repo`, `review_core`, `nitpick`); global `TextSelectionLayer` root wrapping the window.

## Files

- `lib.rs` — crate root exporting `diff`.
- `diff/doc.md` — architecture, invariants, and owner decisions for the diff viewer.
