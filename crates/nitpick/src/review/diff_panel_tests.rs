use gpui::px;
use rstest::rstest;
use ui_resources::i18n::Lang;

use super::{ProgressFit, ProgressSummary};

#[rstest]
#[case::everything(220., 3, true, 56.)]
#[case::a_longer_count_needs_more_room(220., 7, false, 56.)]
#[case::count_goes_first(200., 3, false, 56.)]
#[case::then_the_bar_shrinks(170., 3, false, 38.)]
#[case::down_to_a_floor(100., 3, false, 12.)]
fn the_tree_header_drops_the_count_then_shrinks_the_bar(
    #[case] width: f32,
    #[case] label_chars: usize,
    #[case] label: bool,
    #[case] bar: f32,
) {
    let fit = ProgressFit::for_width(px(width), px(16.), label_chars);
    assert_eq!((fit.label, fit.bar), (label, px(bar)));
}

#[rstest]
#[case::blocks_mode_shows_blocks_and_smooth_bar(
    ProgressSummary { files: (4, 10), changes: (15, 30), blocks: Some((1, 4)), show_blocks: true },
    (1, 4),
    false,
    50.0,
    vec!["Groups: 1/4", "Files: 4/10", "Hunks: 15/30"],
)]
#[case::files_mode_with_blocks_still_lists_blocks_in_tooltip(
    ProgressSummary { files: (4, 10), changes: (15, 30), blocks: Some((1, 4)), show_blocks: false },
    (4, 10),
    false,
    50.0,
    vec!["Groups: 1/4", "Files: 4/10", "Hunks: 15/30"],
)]
#[case::plain_files_with_multiple_changes_shows_changes_line(
    ProgressSummary { files: (2, 5), changes: (7, 10), blocks: None, show_blocks: false },
    (2, 5),
    false,
    70.0,
    vec!["Files: 2/5", "Hunks: 7/10"],
)]
#[case::plain_files_one_change_each_keeps_single_line(
    ProgressSummary { files: (2, 5), changes: (2, 5), blocks: None, show_blocks: false },
    (2, 5),
    false,
    40.0,
    vec!["2 of 5 files viewed"],
)]
#[case::complete_blocks_is_100_percent(
    ProgressSummary { files: (5, 5), changes: (12, 12), blocks: Some((3, 3)), show_blocks: true },
    (3, 3),
    true,
    100.0,
    vec!["Groups: 3/3", "Files: 5/5", "Hunks: 12/12"],
)]
fn progress_summary_formats_display_percent_and_breakdown(
    #[case] summary: ProgressSummary,
    #[case] display: (usize, usize),
    #[case] complete: bool,
    #[case] percent: f32,
    #[case] expected: Vec<&str>,
) {
    assert_eq!(summary.display(), display);
    assert_eq!(summary.complete(), complete);
    assert!((summary.bar_percent() - percent).abs() < 0.01);
    let lines: Vec<String> = summary
        .lines(Lang::En.strings())
        .into_iter()
        .map(|line| line.to_string())
        .collect();
    assert_eq!(lines, expected);
}
