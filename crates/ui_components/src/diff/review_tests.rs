use std::collections::HashSet;

use gpui::SharedString;

use super::{
    DiffFile, DiffLinePosition, DiffLineRange, DiffMode, DiffSide,
    document::fixture,
    state::{
        DisplayRow, FoldExpansion, SelectedLines, clip_diff_range, expand_fold_range, file_ixs,
        project_rows_for, range_between, selected_span_for, splice_bounds,
    },
};

const PATCH: &str = "diff --git a/first.txt b/first.txt\n--- a/first.txt\n+++ b/first.txt\n@@ -1,3 +1,3 @@\n one\n-two\n+TWO\n three\ndiff --git a/second.txt b/second.txt\n--- a/second.txt\n+++ b/second.txt\n@@ -10 +10 @@\n-ten\n+TEN\n";

fn code_rows(rows: &[DisplayRow], file: usize) -> usize {
    rows.iter()
        .filter(|row| matches!(row, DisplayRow::Code { .. }) && row.file() == file)
        .count()
}

#[test]
fn collapsed_files_keep_header_empty_files_emit_notice_and_splice_diffs_slices() {
    let mut files = DiffFile::parse(PATCH).unwrap();
    files.push(fixture::modified("empty.txt", "", ""));
    let expanded = vec![Vec::new(); files.len()];
    let mut collapsed = HashSet::new();

    let all_open = project_rows_for(&files, DiffMode::Unified, Some(3), 2, &collapsed, &expanded);
    assert!(code_rows(&all_open, 0) > 0);
    assert!(code_rows(&all_open, 1) > 0);
    assert!(
        all_open
            .iter()
            .any(|row| matches!(row, DisplayRow::Notice(2)))
    );

    collapsed.insert(SharedString::from("first.txt"));
    let first_collapsed =
        project_rows_for(&files, DiffMode::Unified, Some(3), 2, &collapsed, &expanded);
    assert_eq!(code_rows(&first_collapsed, 0), 0);
    assert!(matches!(first_collapsed[0], DisplayRow::File(0)));
    assert!(matches!(first_collapsed[1], DisplayRow::File(1)));
    assert!(code_rows(&first_collapsed, 1) > 0);

    let (remove, new_count) = splice_bounds(&all_open, &first_collapsed);
    assert_eq!(remove.start, 1);
    assert!(remove.len() > new_count);

    collapsed.insert(SharedString::from("second.txt"));
    collapsed.insert(SharedString::from("empty.txt"));
    let all_collapsed =
        project_rows_for(&files, DiffMode::Unified, Some(3), 2, &collapsed, &expanded);
    assert_eq!(
        all_collapsed,
        [
            DisplayRow::file_row(0),
            DisplayRow::file_row(1),
            DisplayRow::file_row(2)
        ]
    );
}

#[test]
fn fold_expansion_reveals_by_direction_and_respects_min_collapsed_lines() {
    let original = (1..=60)
        .map(|line| format!("line {line}\n"))
        .collect::<String>();
    let modified = original
        .replace("line 30\n", "changed 30\n")
        .replace("line 60\n", "changed 60\n");
    let files = [fixture::modified("long.txt", &original, &modified)];
    let collapsed = HashSet::new();
    let mut expanded = vec![Vec::new()];

    let folds = |expanded: &[Vec<std::ops::Range<usize>>], min_collapsed: usize| {
        project_rows_for(
            &files,
            DiffMode::Split,
            Some(2),
            min_collapsed,
            &collapsed,
            expanded,
        )
        .into_iter()
        .filter_map(|row| row.fold_pairs())
        .collect::<Vec<_>>()
    };

    assert_eq!(folds(&expanded, 2), [0..27, 32..57]);

    expanded[0].push(expand_fold_range(32..57, FoldExpansion::Down, 5));
    assert_eq!(folds(&expanded, 2), [0..27, 37..57]);

    expanded[0].push(expand_fold_range(37..57, FoldExpansion::Up, 5));
    assert_eq!(folds(&expanded, 2), [0..27, 37..52]);

    expanded[0].push(expand_fold_range(0..27, FoldExpansion::All, 5));
    assert_eq!(
        folds(&expanded, 2).as_slice(),
        std::slice::from_ref(&(37..52))
    );

    expanded[0].clear();
    assert_eq!(folds(&expanded, 2), [0..27, 32..57]);
    assert_eq!(
        folds(&expanded, 26).as_slice(),
        std::slice::from_ref(&(0..27))
    );
}

#[test]
fn clip_diff_range_range_between_and_selected_span_cover_single_and_cross_side_ranges() {
    let files = DiffFile::parse(PATCH).unwrap();
    let ixs = file_ixs(&files);

    assert_eq!(
        range_between(
            &DiffLinePosition::new("first.txt", DiffSide::Original, 3),
            &DiffLinePosition::new("first.txt", DiffSide::Original, 1),
        ),
        DiffLineRange::new("first.txt", DiffSide::Original, 1, 3)
    );
    assert_eq!(
        range_between(
            &DiffLinePosition::new("first.txt", DiffSide::Original, 1),
            &DiffLinePosition::new("first.txt", DiffSide::Modified, 2),
        ),
        DiffLineRange::new("first.txt", DiffSide::Original, 1, 2).with_end_side(DiffSide::Modified)
    );

    let clipped_cross = clip_diff_range(
        &files,
        &ixs,
        &DiffLineRange::new("first.txt", DiffSide::Original, 2, 99)
            .with_end_side(DiffSide::Modified),
    )
    .unwrap();
    assert_eq!(
        clipped_cross,
        DiffLineRange::new("first.txt", DiffSide::Original, 2, 3).with_end_side(DiffSide::Modified)
    );
    assert_eq!(
        selected_span_for(&files, &ixs, &clipped_cross),
        Some(SelectedLines::Patch {
            file: 0,
            patch: 1..4
        })
    );

    let clipped_reversed = clip_diff_range(
        &files,
        &ixs,
        &DiffLineRange::new("first.txt", DiffSide::Modified, usize::MAX, 0),
    )
    .unwrap();
    assert_eq!(
        clipped_reversed,
        DiffLineRange::new("first.txt", DiffSide::Modified, 1, 3)
    );
    assert_eq!(
        selected_span_for(&files, &ixs, &clipped_reversed),
        Some(SelectedLines::Side {
            file: 0,
            side: DiffSide::Modified,
            lines: 1..4
        })
    );

    assert_eq!(
        clip_diff_range(
            &files,
            &ixs,
            &DiffLineRange::new("first.txt", DiffSide::Original, 20, 30),
        ),
        None
    );
    assert_eq!(
        clip_diff_range(
            &files,
            &ixs,
            &DiffLineRange::new("missing.txt", DiffSide::Original, 1, 2),
        ),
        None
    );
}
