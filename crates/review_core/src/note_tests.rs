use rstest::rstest;

use super::*;

const BEFORE: &str = "fn load() {
    let file = open();
    parse(file)
}

fn save() {
    let file = create();
    parse(file)
}";

fn numbered(text: &str) -> Vec<(u32, &str)> {
    (1u32..).zip(text.lines()).collect()
}

fn anchor(line: u32) -> NoteAnchor {
    NoteAnchor::capture(&numbered(BEFORE), Side::New, line).unwrap()
}

#[rstest]
#[case::unchanged(8, BEFORE.to_string(), Some(8))]
#[case::lines_added_above(8, format!("use a;\nuse b;\n{BEFORE}"), Some(10))]
#[case::an_equal_line_is_closer(3, format!("{}\n{BEFORE}", "// x\n".repeat(5)), Some(9))]
#[case::reindented(3, BEFORE.replace("    ", "\t"), Some(3))]
#[case::a_line_inserted_right_below(3, BEFORE.replacen("parse(file)\n", "parse(file)\n    // done\n", 1), Some(3))]
#[case::the_line_itself_changed(2, BEFORE.replace("open()", "open()?"), None)]
#[case::the_line_is_gone_but_an_equal_one_is_left(3, BEFORE.replacen("    parse(file)\n", "", 1).replace("create()", "make()").replace("fn save", "fn store"), None)]
#[case::a_bare_brace_follows_its_block(4, format!("use a;\n{BEFORE}"), Some(5))]
#[case::a_bare_brace_of_a_rewritten_block(4, "struct A {\n}\n\nenum B {\n}".to_string(), None)]
fn a_note_follows_its_line(
    #[case] line: u32,
    #[case] after: String,
    #[case] expected: Option<u32>,
) {
    assert_eq!(anchor(line).locate(&numbered(&after)), expected);
}

const GO: &str = "func Load() error {
\terr := open()
\tif err != nil {
\t\treturn err
\t}
\treturn nil
}

func Save() error {
\terr := create()
\tif err != nil {
\t\treturn err
\t}
\treturn nil
}";

#[rstest]
#[case::untouched(GO.to_string(), Some(3))]
#[case::rewritten_while_its_twin_stays(GO.replacen("if err != nil {\n\t\treturn err", "if errors.Is(err, missing) {\n\t\treturn nil", 1), None)]
#[case::pushed_down(format!("package a\n\n{GO}"), Some(5))]
fn a_note_never_jumps_to_a_similar_block(#[case] after: String, #[case] expected: Option<u32>) {
    let anchor = NoteAnchor::capture(&numbered(GO), Side::New, 3).unwrap();
    assert_eq!(anchor.locate(&numbered(&after)), expected);
}

#[rstest]
#[case::text("only line", "only line", Some(1))]
#[case::moved_text("only line", "new\nonly line", Some(2))]
#[case::a_brace_in_place("}", "}", Some(1))]
#[case::a_brace_elsewhere("}", "fn a() {\n}", None)]
fn a_line_without_neighbours(
    #[case] before: &str,
    #[case] after: &str,
    #[case] expected: Option<u32>,
) {
    let anchor = NoteAnchor::capture(&numbered(before), Side::New, 1).unwrap();
    assert_eq!(anchor.locate(&numbered(after)), expected);
}

#[test]
fn a_huge_line_is_stored_clipped_and_still_found() {
    let text = format!("a\n{}\nb", "é".repeat(5_000));
    let anchor = NoteAnchor::capture(&numbered(&text), Side::New, 2).unwrap();
    assert_eq!(anchor.code.chars().count(), MAX_CHARS);
    assert_eq!(anchor.locate(&numbered(&text)), Some(2));
}

#[test]
fn a_line_outside_the_patch_has_no_anchor() {
    assert_eq!(NoteAnchor::capture(&numbered(BEFORE), Side::New, 99), None);
}

#[test]
fn copied_notes_carry_file_line_and_code() {
    let note = |line, side, found, code, body| CopiedNote {
        path: "src/a.rs",
        line,
        side,
        found,
        code,
        body,
    };
    let text = format_notes(
        "uncommitted changes",
        [
            note(
                3,
                Side::New,
                true,
                "parse(file)",
                "Handle the error\n\n- log it\n",
            ),
            note(7, Side::Old, true, "old()", "Why drop it?"),
            note(9, Side::New, false, "", "Name this"),
        ],
    );
    assert_eq!(
        text,
        "Review notes on uncommitted changes

## src/a.rs:3
> parse(file)

Handle the error

- log it

## src/a.rs:7 (removed line, old numbering)
> old()

Why drop it?

## src/a.rs:9 (line number from when the note was written, not found in the current diff)

Name this"
    );
}
