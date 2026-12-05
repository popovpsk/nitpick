use rstest::rstest;

use crate::md_diff::{Document, MdDiff, RowKind, diff, inject_marks};

fn sources(document: &Document) -> Vec<&str> {
    (0..document.blocks.len())
        .map(|ix| document.source(ix))
        .collect()
}

fn kinds(diff: &MdDiff) -> Vec<RowKind> {
    diff.rows.iter().map(|row| row.kind).collect()
}

fn marked_new(diff: &MdDiff, row: usize) -> String {
    let row = &diff.rows[row];
    inject_marks(diff.new.source(row.new.unwrap()), &row.new_marks, "[", "]")
}

fn marked_old(diff: &MdDiff, row: usize) -> String {
    let row = &diff.rows[row];
    inject_marks(diff.old.source(row.old.unwrap()), &row.old_marks, "[", "]")
}

#[test]
fn top_level_blocks_and_list_items_are_separate() {
    let doc = Document::parse("# Title\n\nSome text\nwrapped.\n\n- one\n- two\n\n> quote\n");
    assert_eq!(
        sources(&doc),
        vec![
            "# Title",
            "Some text\nwrapped.",
            "- one",
            "- two",
            "> quote"
        ]
    );
    let lines: Vec<_> = doc.blocks.iter().map(|b| b.lines.clone()).collect();
    assert_eq!(lines, vec![1..2, 3..5, 6..7, 7..8, 9..10]);
}

#[test]
fn consecutive_definitions_form_one_code_block_and_follow_the_blocks_that_use_them() {
    let doc = Document::parse("See [docs][1].\n\n[1]: https://a.io\n[2]: https://b.io\n");
    assert_eq!(
        sources(&doc),
        vec!["See [docs][1].", "[1]: https://a.io\n[2]: https://b.io"]
    );
    assert_eq!(doc.blocks[1].as_code, Some(""));
    assert_eq!(
        doc.render_text(0, &[], "", ""),
        "See [docs][1].\n\n[1]: https://a.io\n"
    );
    assert_eq!(
        doc.render_text(1, &[], "", ""),
        "```\n[1]: https://a.io\n[2]: https://b.io\n```"
    );
}

#[test]
fn front_matter_is_shown_as_code() {
    let doc = Document::parse("---\ntitle: x\n---\n\n# Hi\n");
    assert_eq!(doc.blocks[0].as_code, Some("yaml"));
    assert_eq!(doc.blocks.len(), 2);
}

#[test]
fn a_code_fence_inside_code_gets_a_longer_fence() {
    let doc = Document::parse("<!-- ```` -->\n");
    assert_eq!(
        doc.render_text(0, &[], "", ""),
        "`````html\n<!-- ```` -->\n`````"
    );
}

#[test]
fn unchanged_blocks_pair_up_and_edits_are_found() {
    let old = "# Title\n\nFirst paragraph here.\n\nSecond one stays.\n\nGone entirely.\n";
    let new = "# Title\n\nFirst paragraph changed here.\n\nSecond one stays.\n\n## New section\n";
    let result = diff(old, new);
    assert_eq!(
        kinds(&result),
        vec![
            RowKind::Same,
            RowKind::Changed,
            RowKind::Same,
            RowKind::Removed,
            RowKind::Added
        ]
    );
    assert_eq!(marked_new(&result, 1), "First paragraph [changed] here.");
    assert_eq!(marked_old(&result, 1), "First paragraph here.");
    assert_eq!(result.changed_rows().collect::<Vec<_>>(), vec![1, 3, 4]);
}

#[test]
fn an_inserted_list_item_does_not_disturb_its_neighbours() {
    let result = diff("- a\n- c\n", "- a\n- b\n- c\n");
    assert_eq!(
        kinds(&result),
        vec![RowKind::Same, RowKind::Added, RowKind::Same]
    );
}

#[test]
fn renumbering_an_ordered_list_is_not_a_change() {
    let result = diff("1. a\n2. c\n", "1. a\n2. b\n3. c\n");
    assert_eq!(
        kinds(&result),
        vec![RowKind::Same, RowKind::Added, RowKind::Same]
    );
}

#[rstest]
#[case::inside_emphasis(
    "Text with *old* word.",
    "Text with *new* word.",
    "Text with *new* word."
)]
#[case::inside_code("Run `old` now.", "Run `new` now.", "Run `new` now.")]
#[case::plain_words("A quick fox.", "A slow fox.", "A [slow] fox.")]
#[case::adjacent_words_merge("Keep this.", "Keep all of this.", "Keep [all of] this.")]
#[case::link_text_is_left_alone("See [old](x) now.", "See [new](x) now.", "See [new](x) now.")]
#[case::unicode("Привет мир.", "Привет новый мир.", "Привет [новый] мир.")]
#[case::escapes_stay_whole(r"A \* b c.", r"A \* d c.", r"A \* [d] c.")]
fn word_marks_stay_inside_plain_text(#[case] old: &str, #[case] new: &str, #[case] expected: &str) {
    let result = diff(old, new);
    assert_eq!(kinds(&result), vec![RowKind::Changed]);
    assert_eq!(marked_new(&result, 0), expected);
}

#[test]
fn unrelated_replacements_are_a_removal_and_an_addition() {
    let result = diff(
        "Completely different words over here.\n",
        "Nothing in common at all, honestly.\n",
    );
    assert_eq!(kinds(&result), vec![RowKind::Removed, RowKind::Added]);
}

#[test]
fn unchanged_html_comments_are_not_shown_but_changed_ones_are() {
    assert!(
        diff("<!-- a -->\n\nText\n", "<!-- a -->\n\nText\n")
            .rows
            .iter()
            .all(|row| row.new != Some(0))
    );
    let changed = diff("<!-- a -->\n", "<!-- b -->\n");
    assert!(!changed.rows.is_empty());
    assert_eq!(changed.new.blocks[0].as_code, Some("html"));
}

#[test]
fn added_and_deleted_files_are_all_one_kind() {
    assert_eq!(kinds(&diff("", "# A\n\nB\n")), vec![RowKind::Added; 2]);
    assert_eq!(kinds(&diff("# A\n\nB\n", "")), vec![RowKind::Removed; 2]);
}

#[test]
fn marks_are_injected_in_order() {
    assert_eq!(
        inject_marks("one two three", &[0..3, 8..13], "<m>", "</m>"),
        "<m>one</m> two <m>three</m>"
    );
}

#[rstest]
#[case::version("2.0 is the current release.\n", "3.0 is the current release.\n")]
#[case::percent("10.5% of users.\n", "12.5% of users.\n")]
fn a_paragraph_starting_with_a_number_is_compared_as_written(#[case] old: &str, #[case] new: &str) {
    assert_eq!(kinds(&diff(old, new)), vec![RowKind::Changed]);
}

#[test]
fn an_html_entity_is_never_split_by_a_mark() {
    let result = diff("Tom &amp; Jerry.\n", "Tom &lt; Jerry.\n");
    assert_eq!(kinds(&result), vec![RowKind::Changed]);
    assert_eq!(marked_new(&result, 0), "Tom &lt; Jerry.");
}

#[test]
fn block_lines_come_from_the_parser_without_trailing_blank_lines() {
    let doc = Document::parse("a\n\n- x\n  y\n\n\n[1]: u\n[2]: v\n\n");
    let lines: Vec<_> = doc.blocks.iter().map(|b| b.lines.clone()).collect();
    assert_eq!(lines, vec![1..2, 3..5, 7..9]);
}

#[test]
fn a_large_document_diffs_quickly() {
    let paragraph =
        |n: usize, word: &str| format!("Paragraph {n} says {word} many words here.\n\n");
    let old: String = (0..5_000).map(|n| paragraph(n, "old")).collect();
    let new: String = (0..5_000).map(|n| paragraph(n, "new")).collect();
    let started = std::time::Instant::now();
    let result = diff(&old, &new);
    assert_eq!(result.rows.len(), 5_000);
    assert!(started.elapsed() < std::time::Duration::from_secs(10));
}

#[test]
fn lines_find_their_block_and_blocks_their_row() {
    let result = diff("# A\n\nold text\n", "# A\n\nnew text\n\nmore\n");
    assert_eq!(
        (0..7)
            .map(|line| result.new.block_at_line(line))
            .collect::<Vec<_>>(),
        vec![None, Some(0), None, Some(1), None, Some(2), None]
    );
    let (old, new) = result.rows_by_block();
    assert_eq!(old, vec![Some(0), Some(1)]);
    assert_eq!(new, vec![Some(0), Some(1), Some(2)]);
}

#[test]
fn a_block_gets_only_the_definitions_it_references() {
    let doc = Document::parse(
        "Plain text.\n\nSee [the docs] and [Two  Words][].\n\n[the docs]: https://a.io\n[two words]: https://b.io\n[unused]: https://c.io\n",
    );
    assert_eq!(doc.render_text(0, &[], "", ""), "Plain text.");
    assert_eq!(
        doc.render_text(1, &[], "", ""),
        "See [the docs] and [Two  Words][].\n\n[the docs]: https://a.io\n[two words]: https://b.io\n"
    );
}

#[rstest]
#[case::parser_panic("a\n===\n---\nb\n===")]
#[case::deep_quotes(&format!("{}x\n", "> ".repeat(10_000)))]
#[case::deep_lists(&(0..5_000).map(|level| format!("{}- x\n", "  ".repeat(level))).collect::<String>())]
#[case::deep_ordered_lists(&(0..5_000).map(|level| format!("{}1. x\n", "   ".repeat(level))).collect::<String>())]
#[case::bare_carriage_returns(&format!("x\r{}x\n", "> ".repeat(10_000)))]
#[case::empty_items(&(0..5_000).map(|level| format!("{}-\n", "  ".repeat(level))).collect::<String>())]
#[case::nested_brackets(&format!("{}x{}", "[".repeat(100_000), "]".repeat(100_000)))]
fn a_hostile_document_falls_back_to_one_code_block(#[case] text: &str) {
    let doc = Document::parse(text);
    assert_eq!(doc.blocks.len(), 1);
    assert_eq!(doc.blocks[0].as_code, Some(""));
    assert_eq!(doc.source(0), text.trim_end());
    assert!(doc.render_text(0, &[], "", "").starts_with("```\n"));
}

#[test]
fn many_references_render_in_linear_time() {
    let references = "[x] ".repeat(5_000);
    let doc = Document::parse(&format!("{references}\n\n[x]: https://a.io\n"));
    let started = std::time::Instant::now();
    let text = doc.render_text(0, &[], "", "");
    assert!(text.ends_with("[x]: https://a.io\n"));
    assert_eq!(text.matches("https://a.io").count(), 1);
    assert!(started.elapsed() < std::time::Duration::from_secs(1));
}

#[rstest]
#[case::shallow("# A\n\n> quote\n\n- a\n  - b\n", true)]
#[case::deep_quotes(&"> ".repeat(200), false)]
#[case::deep_after_a_carriage_return(&format!("x\r{}", "> ".repeat(200)), false)]
#[case::deep_brackets(&format!("{}x{}", "[".repeat(200), "]".repeat(200)), false)]
#[case::deep_emphasis(&format!("{}a{}", "*".repeat(210), "*".repeat(210)), false)]
#[case::deep_underscores(&format!("# {}a{}", "_".repeat(210), "_".repeat(210)), false)]
#[case::alternating_emphasis(&format!("{}b{}", "*a **a ".repeat(120), " a** a*".repeat(120)), false)]
#[case::mixed_delimiters(&format!("{}a{}", "*_".repeat(2_000), "_*".repeat(2_000)), false)]
#[case::emphasis_over_lines(&"> *a\n".repeat(200), false)]
#[case::footnote_lists(&"[^a]: - ".repeat(400), false)]
#[case::footnote_quotes(&"[^a]: > ".repeat(600), false)]
#[case::many_quotes(&format!("{}x", ">".repeat(1_000)), false)]
#[case::an_unmatched_backtick_hides_nothing(&format!("` {}a{}", "*".repeat(210), "*".repeat(210)), false)]
#[case::a_fence_inside_a_list_item_ends_with_it(&format!("- item\n  ```\n{}a{}\n", "*".repeat(210), "*".repeat(210)), false)]
#[case::code_in_a_fence(&format!("Text\n\n```\n{}```\n", "a * b * c\n".repeat(300)), true)]
#[case::a_long_list_of_bold_items(&"- **name**: value\n".repeat(200), true)]
#[case::snake_case_identifiers(&"Use foo_bar_baz and qux_quux here. ".repeat(60), true)]
#[case::matched_code_spans(&"`a*b` ".repeat(200), true)]
#[case::many_backticks(&"` ".repeat(100_000), true)]
fn shallow_markdown_is_told_apart(#[case] text: &str, #[case] shallow: bool) {
    assert_eq!(review_core_is_shallow(text), shallow);
}

fn review_core_is_shallow(text: &str) -> bool {
    crate::md_diff::is_shallow(text)
}

#[rstest]
#[case::long_rule(&format!("# Title\n\n{}\n\nText.\n", "-".repeat(200)))]
#[case::indented_code(&format!("# Title\n\n```\n{}deep\n```\n", " ".repeat(400)))]
#[case::nested_list("# Title\n\n- a\n  - b\n    - c\n      - d\n")]
fn ordinary_documents_are_still_parsed(#[case] text: &str) {
    assert!(Document::parse(text).blocks.len() > 1);
}

#[test]
fn a_refused_document_shown_as_code_is_shallow() {
    let hostile = format!("{}x\n", "> ".repeat(10_000));
    let doc = Document::parse(&hostile);
    assert!(crate::md_diff::is_shallow(&doc.render_text(0, &[], "", "")));
}

#[rstest]
#[case::plus("+", "+ \u{00a0}")]
#[case::dash("-", "- \u{00a0}")]
#[case::star("*", "* \u{00a0}")]
#[case::ordered_dot("1.", "1. \u{00a0}")]
#[case::ordered_paren("1)", "1) \u{00a0}")]
#[case::trailing_spaces("+     ", "+ \u{00a0}")]
#[case::trailing_tabs_and_crlf("+\t\t\r\n", "+ \u{00a0}\r\n")]
#[case::blockquote("> +", "> + \u{00a0}")]
#[case::middle_item("- a\n-\n- b", "- a\n- \u{00a0}\n- b")]
#[case::nested_empty("- -", "- - \u{00a0}")]
fn empty_list_items_get_a_non_breaking_space(#[case] input: &str, #[case] expected: &str) {
    let filled = crate::md_diff::fill_empty_list_items(input);
    assert_eq!(filled.as_ref(), expected);
    let root = markdown::to_mdast(filled.as_ref(), &markdown::ParseOptions::gfm()).unwrap();
    let mut stack = vec![&root];
    let mut saw_list_item = false;
    while let Some(node) = stack.pop() {
        if let markdown::mdast::Node::ListItem(item) = node {
            saw_list_item = true;
            assert!(!item.children.is_empty());
            assert!(
                !matches!(item.children.first(), Some(markdown::mdast::Node::Code(_))),
                "empty item turned into code block: {item:?}"
            );
        }
        if let Some(children) = node.children() {
            stack.extend(children);
        }
    }
    assert!(saw_list_item);
}

#[rstest]
#[case::plain_text("hello")]
#[case::non_empty_list("- one\n- two\n")]
#[case::fenced_diff("```diff\n-\n+line\n```\n")]
#[case::indented_code("    +\n")]
#[case::thematic_break("- - -\n")]
#[case::plus_inside_paragraph("first\n+\nsecond")]
#[case::hostile_nesting(&format!("{}+", "> ".repeat(200)))]
fn non_empty_or_non_list_markdown_stays_borrowed(#[case] input: &str) {
    let filled = crate::md_diff::fill_empty_list_items(input);
    assert!(matches!(filled, std::borrow::Cow::Borrowed(_)));
    assert_eq!(filled.as_ref(), input);
}
