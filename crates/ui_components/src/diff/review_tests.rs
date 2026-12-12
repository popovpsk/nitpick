use std::collections::HashSet;

use gpui::SharedString;

use super::{
    DiffFile, DiffFileScope, DiffLinePosition, DiffLineRange, DiffMode, DiffScopeKind, DiffSide,
    document::fixture,
    state::{
        DisplayRow, FoldExpansion, RowChange, SelectedLines, changed_groups, clip_diff_range,
        enclosing_reveal_range, expand_fold_range, expand_line_range, file_ixs,
        is_line_in_scope_in_files, is_range_in_scope_in_files, project_rows_for,
        project_rows_for_scoped, range_between, selected_span_for, splice_bounds,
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

#[test]
fn scoped_projection_folds_other_runs_and_mutes_them_when_expanded() {
    let original = (1..=60)
        .map(|line| format!("line {line}\n"))
        .collect::<String>();
    let modified = original
        .replace("line 5\n", "changed 5\n")
        .replace("line 30\n", "changed 30\n")
        .replace("line 55\n", "changed 55\n");
    let files = [fixture::modified("scoped.txt", &original, &modified)];
    let ixs = file_ixs(&files);
    assert_eq!(files[0].change_runs().len(), 3);

    let scope = DiffFileScope::new(vec![1], DiffScopeKind::OtherGroup);
    let scopes = [Some(scope.clone())];
    let collapsed = HashSet::new();
    let mut expanded = vec![Vec::new()];

    let rows = project_rows_for_scoped(
        &files,
        &scopes,
        DiffMode::Split,
        None,
        2,
        &collapsed,
        &expanded,
    );
    let folds: Vec<_> = rows.iter().filter_map(DisplayRow::fold_pairs).collect();
    assert_eq!(folds, [0..26, 33..60]);
    assert_eq!(scope.count_hidden_runs_in(&files[0], folds[0].clone()), 1);
    assert_eq!(scope.count_hidden_runs_in(&files[0], folds[1].clone()), 1);
    assert_eq!(changed_groups(&rows).len(), 1);

    assert!(!is_line_in_scope_in_files(
        &files,
        &ixs,
        &scopes,
        &DiffLinePosition::new("scoped.txt", DiffSide::Modified, 5),
    ));
    assert!(is_line_in_scope_in_files(
        &files,
        &ixs,
        &scopes,
        &DiffLinePosition::new("scoped.txt", DiffSide::Modified, 20),
    ));
    assert!(is_line_in_scope_in_files(
        &files,
        &ixs,
        &scopes,
        &DiffLinePosition::new("scoped.txt", DiffSide::Modified, 30),
    ));

    expanded[0].push(0..26);
    for mode in [DiffMode::Split, DiffMode::Unified] {
        let rows =
            project_rows_for_scoped(&files, &scopes, mode, Some(3), 2, &collapsed, &expanded);
        assert!(rows.iter().any(|row| matches!(
            row,
            DisplayRow::Code {
                change: RowChange::Muted,
                ..
            }
        )));
        assert_eq!(changed_groups(&rows).len(), 1);
    }
}

#[test]
fn scoped_context_stops_before_adjacent_out_of_scope_run() {
    let original = (1..=20)
        .map(|line| format!("line {line}\n"))
        .collect::<String>();
    let modified = original
        .replace("line 8\n", "other 8\n")
        .replace("line 11\n", "active 11\n");
    let files = [fixture::modified("close.txt", &original, &modified)];
    let scopes = [Some(DiffFileScope::new(vec![1], DiffScopeKind::OtherGroup))];
    let collapsed = HashSet::new();
    let expanded = vec![Vec::new()];

    let rows = project_rows_for_scoped(
        &files,
        &scopes,
        DiffMode::Split,
        Some(3),
        2,
        &collapsed,
        &expanded,
    );
    assert!(!rows.iter().any(|row| matches!(
        row,
        DisplayRow::Code {
            change: RowChange::Muted,
            ..
        }
    )));
    let folds: Vec<_> = rows.iter().filter_map(DisplayRow::fold_pairs).collect();
    assert_eq!(folds[0], 0..8);
}

#[test]
fn multi_hunk_scoped_projection_skips_hunks_with_no_in_scope_runs() {
    let files = DiffFile::parse(
        "--- a/big.txt\n+++ b/big.txt\n@@ -10,3 +10,3 @@\n a\n-b\n+B\n c\n@@ -90,3 +90,3 @@\n x\n-y\n+Y\n z\n",
    )
    .unwrap();
    let scopes = [Some(DiffFileScope::new(vec![1], DiffScopeKind::OtherGroup))];
    let collapsed = HashSet::new();
    let expanded = vec![Vec::new()];

    let rows = project_rows_for_scoped(
        &files,
        &scopes,
        DiffMode::Split,
        Some(3),
        2,
        &collapsed,
        &expanded,
    );
    let hunks: Vec<_> = rows
        .iter()
        .filter_map(|row| match row {
            DisplayRow::Hunk { hunk, .. } => Some(*hunk),
            _ => None,
        })
        .collect();
    assert_eq!(hunks, [1]);
    assert_eq!(changed_groups(&rows).len(), 1);

    let ixs = file_ixs(&files);
    assert!(!is_line_in_scope_in_files(
        &files,
        &ixs,
        &scopes,
        &DiffLinePosition::new("big.txt", DiffSide::Modified, 10),
    ));
    assert!(!is_range_in_scope_in_files(
        &files,
        &ixs,
        &scopes,
        &DiffLineRange::new("big.txt", DiffSide::Modified, 10, 12),
    ));
    assert!(is_line_in_scope_in_files(
        &files,
        &ixs,
        &scopes,
        &DiffLinePosition::new("big.txt", DiffSide::Modified, 90),
    ));
    assert!(is_range_in_scope_in_files(
        &files,
        &ixs,
        &scopes,
        &DiffLineRange::new("big.txt", DiffSide::Modified, 90, 92),
    ));
}

#[test]
fn expand_line_and_enclosing_reveal_bound_large_folds() {
    assert_eq!(expand_line_range(0..35, 10, 20), 0..35);
    assert_eq!(expand_line_range(0..200, 100, 20), 80..121);
    assert_eq!(expand_line_range(10..200, 15, 20), 10..36);
    assert_eq!(expand_line_range(10..200, 195, 20), 175..200);

    assert_eq!(enclosing_reveal_range(20..100, 10), None);
    assert_eq!(enclosing_reveal_range(20..100, 75), Some((75..100, false)));
    assert_eq!(enclosing_reveal_range(20..200, 30), Some((30..40, true)));
}

#[test]
fn a_scoped_fold_counts_the_rows_it_hides() {
    let original = (1..=60)
        .map(|line| format!("line {line}\n"))
        .collect::<String>();
    let modified = original
        .replace("line 5\n", "other 5\n")
        .replace("line 30\n", "active 30\n");
    let files = [fixture::modified("scoped.txt", &original, &modified)];
    let scopes = [Some(DiffFileScope::new(vec![1], DiffScopeKind::OtherGroup))];
    let collapsed = HashSet::new();
    let expanded = vec![Vec::new()];
    let fold_lines = |mode: DiffMode| {
        project_rows_for_scoped(&files, &scopes, mode, Some(3), 2, &collapsed, &expanded)
            .iter()
            .filter(|row| row.fold_pairs().is_some())
            .map(DisplayRow::fold_lines)
            .collect::<Vec<_>>()
    };
    assert_eq!(fold_lines(DiffMode::Split), [26, 27]);
    assert_eq!(fold_lines(DiffMode::Unified), [27, 27]);

    let scope = scopes[0].as_ref().unwrap();
    assert_eq!(scope.count_hidden_runs_in(&files[0], 0..26), 1);
    assert_eq!(scope.count_hidden_runs_in(&files[0], 26..33), 0);
    assert_eq!(scope.count_hidden_runs_in(&files[0], 0..60), 1);
    assert_eq!(scope.count_hidden_runs_in(&files[0], 5..26), 0);
}
