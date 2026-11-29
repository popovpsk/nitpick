use std::ops::Range;

use rstest::rstest;

use crate::markdown_edit::{
    Inline, LinePrefix, TextEdit, code_block, link, suggestion, toggle_inline, toggle_line_prefix,
};

fn apply(text: &str, edit: &TextEdit) -> (String, String) {
    let mut out = text.to_string();
    out.replace_range(edit.range.clone(), &edit.text);
    let selected = out[edit.selection.clone()].to_string();
    (out, selected)
}

fn sel(text: &str, part: &str) -> Range<usize> {
    let start = text.find(part).unwrap();
    start..start + part.len()
}

#[rstest]
#[case::wraps("a word here", "word", Inline::Bold, "a **word** here", "word")]
#[case::italic("a word here", "word", Inline::Italic, "a _word_ here", "word")]
#[case::code("call foo now", "foo", Inline::Code, "call `foo` now", "foo")]
#[case::strike("old text", "old", Inline::Strikethrough, "~~old~~ text", "old")]
#[case::keeps_spaces_outside("a word here", "word ", Inline::Bold, "a **word** here", "word")]
#[case::unwraps_around("a **word** here", "word", Inline::Bold, "a word here", "word")]
#[case::unwraps_inside("a **word** here", "**word**", Inline::Bold, "a word here", "word")]
#[case::unicode("слово тут", "слово", Inline::Bold, "**слово** тут", "слово")]
fn inline_styles_toggle_around_the_selection(
    #[case] text: &str,
    #[case] part: &str,
    #[case] style: Inline,
    #[case] expected: &str,
    #[case] selected: &str,
) {
    let edit = toggle_inline(text, sel(text, part), style);
    assert_eq!(apply(text, &edit), (expected.into(), selected.into()));
}

#[test]
fn an_empty_selection_gets_a_pair_of_markers_with_the_cursor_between() {
    let edit = toggle_inline("ab", 1..1, Inline::Bold);
    assert_eq!(apply("ab", &edit), ("a****b".into(), String::new()));
    assert_eq!(edit.selection, 3..3);
}

#[test]
fn code_over_several_lines_becomes_a_fenced_block() {
    let text = "x\nfoo\nbar\ny";
    let edit = toggle_inline(text, sel(text, "oo\nba"), Inline::Code);
    assert_eq!(
        apply(text, &edit),
        ("x\n```\nfoo\nbar\n```\ny".into(), "foo\nbar".into())
    );
}

#[rstest]
#[case::line_start("", 0, "```\n\n```", 4)]
#[case::mid_line("ab", 1, "a\n```\n\n```\nb", 6)]
fn an_empty_code_block_puts_the_cursor_inside(
    #[case] text: &str,
    #[case] at: usize,
    #[case] expected: &str,
    #[case] cursor: usize,
) {
    let edit = code_block(text, at..at);
    assert_eq!(apply(text, &edit).0, expected);
    assert_eq!(edit.selection, cursor..cursor);
}

#[rstest]
#[case::text("see docs", "docs", "see [docs](url)", "url")]
#[case::url("see https://x.io", "https://x.io", "see [](https://x.io)", "")]
#[case::empty("ab", "", "[](url)ab", "")]
fn links_wrap_text_or_urls(
    #[case] text: &str,
    #[case] part: &str,
    #[case] expected: &str,
    #[case] selected: &str,
) {
    let range = if part.is_empty() {
        0..0
    } else {
        sel(text, part)
    };
    let edit = link(text, range);
    assert_eq!(apply(text, &edit), (expected.into(), selected.into()));
}

#[rstest]
#[case::quote("a\nb", 0..3, LinePrefix::Quote, "> a\n> b")]
#[case::quote_blank_line("a\n\nb", 0..4, LinePrefix::Quote, "> a\n>\n> b")]
#[case::unquote("> a\n> b", 0..7, LinePrefix::Quote, "a\nb")]
#[case::bullets_skip_blank("a\n\nb", 0..4, LinePrefix::Bullet, "- a\n\n- b")]
#[case::unbullet("- a\n- b", 0..7, LinePrefix::Bullet, "a\nb")]
#[case::numbered("a\nb\nc", 0..5, LinePrefix::Numbered, "1. a\n2. b\n3. c")]
#[case::unnumbered("1. a\n10. b", 0..10, LinePrefix::Numbered, "a\nb")]
#[case::task("a", 0..1, LinePrefix::Task, "- [ ] a")]
#[case::partial_lines("one\ntwo\nthree", 5..9, LinePrefix::Bullet, "one\n- two\n- three")]
#[case::ends_at_next_line_start("a\nb\n", 0..2, LinePrefix::Bullet, "- a\nb\n")]
fn line_prefixes_toggle_on_every_touched_line(
    #[case] text: &str,
    #[case] range: Range<usize>,
    #[case] kind: LinePrefix,
    #[case] expected: &str,
) {
    let edit = toggle_line_prefix(text, range, kind);
    assert_eq!(apply(text, &edit).0, expected);
}

#[rstest]
#[case::adds("abc", 1, LinePrefix::Quote, 3)]
#[case::removes("> abc", 3, LinePrefix::Quote, 1)]
#[case::removes_at_start("- abc", 1, LinePrefix::Bullet, 0)]
fn the_cursor_follows_its_line(
    #[case] text: &str,
    #[case] at: usize,
    #[case] kind: LinePrefix,
    #[case] cursor: usize,
) {
    assert_eq!(
        toggle_line_prefix(text, at..at, kind).selection,
        cursor..cursor
    );
}

#[rstest]
#[case::empty_composer("", 0, "```suggestion\nlet x = 1;\n```")]
#[case::after_text("LGTM", 4, "LGTM\n```suggestion\nlet x = 1;\n```")]
#[case::before_text("tail", 0, "```suggestion\nlet x = 1;\n```\ntail")]
fn a_suggestion_sits_on_its_own_lines_with_the_code_selected(
    #[case] text: &str,
    #[case] at: usize,
    #[case] expected: &str,
) {
    let edit = suggestion(text, at..at, "let x = 1;");
    assert_eq!(apply(text, &edit), (expected.into(), "let x = 1;".into()));
}

#[test]
fn a_suggestion_of_a_fence_line_gets_a_longer_fence() {
    let edit = suggestion("", 0..0, "```rust");
    assert_eq!(
        apply("", &edit),
        ("````suggestion\n```rust\n````".into(), "```rust".into())
    );
}
