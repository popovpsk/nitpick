use std::collections::{HashMap, HashSet};

use gpui::{Hsla, SharedString, hsla, rgba};
use rstest::rstest;

use super::{
    DiffFile, DiffLinePosition, DiffLineRange, DiffMode, DiffSide, composite_over,
    document::fixture,
    is_legible_number, scoped_id,
    state::{
        DisplayRow, FoldExpansion, RowChange, changed_groups, decode_key, encode_key,
        expand_fold_range, file_ixs, has_line_in_files, max_line_digits, project_rows_for,
        source_row_for, source_rows,
    },
};

fn document(original: &str, modified: &str) -> DiffFile {
    fixture::modified("review.txt", original, modified)
}

fn context_document() -> DiffFile {
    let original = (1..=30)
        .map(|line| format!("line {line}\n"))
        .collect::<String>();
    let modified = original.replace("line 15\n", "changed 15\n");
    document(&original, &modified)
}

#[test]
fn display_row_fits_within_24_bytes() {
    assert!(std::mem::size_of::<DisplayRow>() <= 24);
    let code = DisplayRow::code(3, Some(0), Some(42), RowChange::Changed);
    assert_eq!(code.file(), 3);
    assert_eq!(code.original(), Some(0));
    assert_eq!(code.modified(), Some(42));
    assert_eq!(
        DisplayRow::code(1, None, None, RowChange::Unchanged).original(),
        None
    );
    let fold = DisplayRow::fold(2, 4..19, 17);
    assert_eq!(fold.file(), 2);
    assert_eq!(fold.fold_pairs(), Some(4..19));
    assert_eq!(fold.fold_lines(), 17);
    assert_eq!(code.fold_lines(), 0);
    assert_eq!(DisplayRow::file_row(5).file(), 5);
    assert_eq!(DisplayRow::notice_row(6).file(), 6);
    assert_eq!(DisplayRow::hunk(7, 8).file(), 7);
}

#[test]
fn unified_and_split_projection_order_deletions_before_additions() {
    let files = [document(
        "head\nold one\nold two\ntail\n",
        "head\nnew one\nnew two\nnew three\ntail\n",
    )];
    let collapsed = HashSet::new();
    let expanded = vec![Vec::new()];

    let unified = project_rows_for(&files, DiffMode::Unified, None, 2, &collapsed, &expanded);
    let unified_changes = unified
        .iter()
        .filter_map(|row| match row {
            DisplayRow::Code {
                change: RowChange::Changed,
                ..
            } => Some((row.original(), row.modified())),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(
        unified_changes,
        [
            (Some(1), None),
            (Some(2), None),
            (None, Some(1)),
            (None, Some(2)),
            (None, Some(3))
        ]
    );

    let split = project_rows_for(&files, DiffMode::Split, None, 2, &collapsed, &expanded);
    let split_changes = split
        .iter()
        .filter_map(|row| match row {
            DisplayRow::Code {
                change: RowChange::Changed,
                ..
            } => Some((row.original(), row.modified())),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(
        split_changes,
        [(Some(1), Some(1)), (Some(2), Some(2)), (None, Some(3))]
    );
}

#[test]
fn context_folds_and_source_rows_map_lines_and_expansions() {
    let files = [context_document()];
    let ixs = file_ixs(&files);
    let collapsed = HashSet::new();
    let mut expanded = vec![Vec::new()];

    let rows = project_rows_for(&files, DiffMode::Split, Some(1), 2, &collapsed, &expanded);
    let folds = rows
        .iter()
        .filter_map(DisplayRow::fold_pairs)
        .collect::<Vec<_>>();
    assert_eq!(folds, [0..13, 16..30]);

    let mapped = source_rows(&files, &rows);
    assert_eq!(
        source_row_for(
            &mapped,
            &files,
            &ixs,
            &DiffLinePosition::new("review.txt", DiffSide::Original, 1),
        ),
        Some(1)
    );
    assert_eq!(
        source_row_for(
            &mapped,
            &files,
            &ixs,
            &DiffLinePosition::new("review.txt", DiffSide::Modified, 15),
        ),
        Some(3)
    );
    assert!(has_line_in_files(
        &files,
        &ixs,
        &DiffLinePosition::new("review.txt", DiffSide::Modified, 30),
    ));
    assert!(!has_line_in_files(
        &files,
        &ixs,
        &DiffLinePosition::new("review.txt", DiffSide::Modified, 31),
    ));

    expanded[0].push(expand_fold_range(folds[0].clone(), FoldExpansion::All, 20));
    let after_expand = project_rows_for(&files, DiffMode::Split, Some(1), 2, &collapsed, &expanded);
    assert_eq!(
        after_expand.get(1).map(|row| (
            row.original(),
            row.modified(),
            matches!(
                row,
                DisplayRow::Code {
                    change: RowChange::Unchanged,
                    ..
                }
            )
        )),
        Some((Some(0), Some(0), true))
    );
    let remaining_folds = after_expand
        .iter()
        .filter_map(DisplayRow::fold_pairs)
        .collect::<Vec<_>>();
    assert_eq!(remaining_folds.as_slice(), std::slice::from_ref(&(16..30)));

    expanded[0].clear();
    expanded[0].push(0..files[0].pairs().len());
    let all_rows = project_rows_for(&files, DiffMode::Split, Some(1), 2, &collapsed, &expanded);
    assert_eq!(all_rows.len(), 31);
    assert!(
        !all_rows
            .iter()
            .any(|row| matches!(row, DisplayRow::Fold { .. }))
    );
}

#[rstest]
#[case::the_whole_file_as_context("@@ -1,2 +1,3 @@\n one\n+two\n three\n", &[])]
#[case::a_change_on_the_first_line("@@ -1,2 +1,2 @@\n-one\n+ONE\n two\n", &[])]
#[case::lines_added_above_the_first("@@ -0,0 +1,2 @@\n+one\n+two\n", &[])]
#[case::an_emptied_file("@@ -1,2 +0,0 @@\n-one\n-two\n", &[])]
#[case::lines_missing_above("@@ -40,2 +40,3 @@ fn body\n one\n+two\n three\n", &[0])]
#[case::lines_missing_between(
    "@@ -1,2 +1,3 @@\n one\n+two\n three\n@@ -40,2 +41,1 @@\n-old\n end\n",
    &[1],
)]
#[case::second_hunk_starting_at_old_line_one(
    "@@ -0,0 +1,2 @@\n+one\n+two\n@@ -1,2 +10,2 @@\n-old\n+new\n end\n",
    &[1],
)]
fn a_hunk_row_appears_only_where_lines_are_missing_above(
    #[case] hunks: &str,
    #[case] expected: &[u32],
    #[values(DiffMode::Split, DiffMode::Unified)] mode: DiffMode,
) {
    let files = DiffFile::parse(&format!("--- a/a.txt\n+++ b/a.txt\n{hunks}")).unwrap();
    let rows = project_rows_for(&files, mode, None, 2, &HashSet::new(), &[Vec::new()]);
    let shown: Vec<u32> = rows
        .iter()
        .filter_map(|row| match row {
            DisplayRow::Hunk { hunk, .. } => Some(*hunk),
            _ => None,
        })
        .collect();
    assert_eq!(shown, expected);
}

#[rstest]
#[case::one_dark(0x4e5a5fff, 0x282c33ff, 0, true)]
#[case::one_dark_on_a_muted_row(0x4e5a5fff, 0x282c33ff, 0x2f343e73, true)]
#[case::one_dark_on_a_selected_row(0x4e5a5fff, 0x282c33ff, 0x74ade83d, false)]
#[case::one_light(0xb4b4bbff, 0xfafafaff, 0, true)]
#[case::one_light_on_a_muted_row(0xb4b4bbff, 0xfafafaff, 0xebebec73, true)]
#[case::one_light_on_a_selected_row(0xb4b4bbff, 0xfafafaff, 0x5c78e23d, false)]
#[case::tokyo_storm(0x363c58ff, 0x24283bff, 0, false)]
#[case::a_translucent_number(0xdadde259, 0x17191dff, 0, true)]
#[case::a_nearly_transparent_number(0xffffff0d, 0x000000ff, 0, false)]
fn a_line_number_is_legible_only_where_it_stands_out_from_its_row(
    #[case] number: u32,
    #[case] background: u32,
    #[case] tint: u32,
    #[case] legible: bool,
) {
    let color = |hex| Hsla::from(rgba(hex));
    let row = composite_over(color(background), color(tint));
    assert_eq!(is_legible_number(color(number), row), legible);
}

#[test]
fn changed_groups_sparse_hunks_digits_and_selection_keys() {
    let files = DiffFile::parse(
        "--- a/review.txt\n+++ b/review.txt\n@@ -100,2 +100,2 @@ first\n context 100\n-old 101\n+new 101\n@@ -200,2 +200,2 @@ second\n context 200\n-old 201\n+new 201\n",
    )
    .unwrap();
    let ixs: HashMap<SharedString, usize> = file_ixs(&files);
    assert_eq!(max_line_digits(&files), 3);

    let collapsed = HashSet::new();
    let expanded = vec![Vec::new()];
    let unified = project_rows_for(&files, DiffMode::Unified, Some(3), 2, &collapsed, &expanded);
    assert_eq!(
        unified
            .iter()
            .filter(|row| matches!(row, DisplayRow::Hunk { .. }))
            .count(),
        2
    );
    assert!(
        !unified
            .iter()
            .any(|row| matches!(row, DisplayRow::Fold { .. }))
    );
    assert_eq!(changed_groups(&unified), [3, 7]);

    let split = project_rows_for(&files, DiffMode::Split, None, 2, &collapsed, &expanded);
    assert_eq!(changed_groups(&split), [3, 6]);

    assert!(!has_line_in_files(
        &files,
        &ixs,
        &DiffLinePosition::new("review.txt", DiffSide::Modified, 150),
    ));
    assert!(has_line_in_files(
        &files,
        &ixs,
        &DiffLinePosition::new("review.txt", DiffSide::Modified, 100),
    ));

    let same = [document("one\ntwo\n", "one\ntwo\n")];
    let same_rows = project_rows_for(&same, DiffMode::Split, None, 2, &collapsed, &expanded);
    assert!(changed_groups(&same_rows).is_empty());

    let encoded_orig = encode_key(2, DiffSide::Original, 1234);
    assert_eq!(decode_key(encoded_orig), (2, DiffSide::Original, 1234));
    let encoded_mod = encode_key(5, DiffSide::Modified, 98765);
    assert_eq!(decode_key(encoded_mod), (5, DiffSide::Modified, 98765));

    let _unused_type_check = DiffLineRange::new("review.txt", DiffSide::Modified, 100, 200);
}

#[test]
fn composite_over_blends_opaque_translucent_and_transparent_layers() {
    let opaque_base = hsla(0.0, 0.0, 0.2, 1.0);
    let translucent_base = hsla(0.55, 0.7, 0.5, 0.25);
    let overlay = hsla(0.12, 0.9, 0.6, 0.4);
    let opaque_overlay = hsla(0.3, 0.8, 0.4, 1.0);
    let zero_overlay = hsla(0.1, 0.5, 0.5, 0.0);

    assert_eq!(composite_over(opaque_base, opaque_overlay), opaque_overlay);
    assert_eq!(
        composite_over(translucent_base, zero_overlay),
        translucent_base
    );

    let on_opaque: Hsla = composite_over(opaque_base, overlay);
    assert_eq!(on_opaque, opaque_base.blend(overlay));
    assert!((on_opaque.a - 1.0).abs() < 1e-5);

    let on_translucent = composite_over(translucent_base, overlay);
    let expected_alpha = 0.25 + 0.4 * (1.0 - 0.25);
    assert!((on_translucent.a - expected_alpha).abs() < 1e-5);
}

#[test]
fn scoped_id_distinguishes_files_and_line_indices() {
    assert_ne!(scoped_id("row", 0, 5), scoped_id("row", 1, 5));
    assert_ne!(scoped_id("row", 0, 5), scoped_id("row", 0, 6));
    assert_ne!(scoped_id("old", 0, 5), scoped_id("new", 0, 5));
    assert_eq!(scoped_id("row", 2, 17), scoped_id("row", 2, 17));
}
