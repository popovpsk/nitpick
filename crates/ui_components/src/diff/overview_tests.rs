use std::collections::{HashMap, HashSet};

use gpui::{Hsla, ListAlignment, ListOffset, ListState, SharedString, px};

use super::{
    DiffFile, DiffFileScope, DiffLinePosition, DiffLineRange, DiffMode, DiffOverviewLane,
    DiffOverviewMarker, DiffOverviewMarkers, DiffOverviewTarget, DiffScopeKind, DiffSide,
    document::fixture,
    overview::{
        OverviewCache, OverviewChangeColors, OverviewRect, ProjectionInput, RowHeights,
        TRACK_PADDING_Y, compute_overview_rects, effective_first_row, inject_row_hints,
        resolve_target,
    },
    state::{
        DisplayRow, FileRows, annotation_card_height, annotation_row_counts, file_ixs,
        mean_visual_lines, project_rows_for, project_rows_for_scoped, source_row_for, source_rows,
    },
};

struct ProjectionFixture {
    files: Vec<DiffFile>,
    file_ixs: HashMap<SharedString, usize>,
    rows: Vec<DisplayRow>,
    file_rows: Vec<FileRows>,
    header_rows: Vec<usize>,
    collapsed: HashSet<SharedString>,
    row_heights: RowHeights,
}

impl ProjectionFixture {
    fn new(
        files: Vec<DiffFile>,
        mode: DiffMode,
        context_lines: Option<usize>,
        collapsed_paths: &[&str],
    ) -> Self {
        let file_ixs = file_ixs(&files);
        let collapsed: HashSet<SharedString> = collapsed_paths
            .iter()
            .map(|path| SharedString::from(*path))
            .collect();
        let expanded = vec![Vec::new(); files.len()];
        let rows = project_rows_for(&files, mode, context_lines, 2, &collapsed, &expanded);
        let file_rows = source_rows(&files, &rows);
        let header_rows = rows
            .iter()
            .enumerate()
            .filter_map(|(ix, row)| matches!(row, DisplayRow::File(_)).then_some(ix))
            .collect();
        let mut row_heights = RowHeights::default();
        row_heights.reset(rows.len());
        row_heights.set_hint(1.0);
        Self {
            files,
            file_ixs,
            rows,
            file_rows,
            header_rows,
            collapsed,
            row_heights,
        }
    }

    fn input(&self) -> ProjectionInput<'_> {
        ProjectionInput {
            files: &self.files,
            scopes: &[],
            file_ixs: &self.file_ixs,
            file_rows: &self.file_rows,
            header_rows: &self.header_rows,
            rows: &self.rows,
            collapsed: &self.collapsed,
            row_heights: &self.row_heights,
        }
    }
}

fn change_colors() -> OverviewChangeColors {
    OverviewChangeColors {
        added: gpui::green(),
        removed: gpui::red(),
        modified: gpui::blue(),
    }
}

fn bounds_for_track(track_height: f32) -> f32 {
    track_height + 2.0 * TRACK_PADDING_Y
}

#[test]
fn marker_builders_defaults_clamping_and_container_identity() {
    let red = gpui::red();
    let blue = gpui::blue();
    let green = gpui::green();
    let yellow = gpui::yellow();

    let pos = DiffLinePosition::new("a.rs", DiffSide::Modified, 4);
    let line_marker = DiffOverviewMarker::line(pos.clone(), red);
    assert_eq!(line_marker.target(), &DiffOverviewTarget::Line(pos));
    assert_eq!(line_marker.lane(), DiffOverviewLane::Foreground);
    assert_eq!(line_marker.color(), red);
    assert_eq!(line_marker.priority(), 50);
    assert_eq!(line_marker.min_height(), 2.0);

    let range = DiffLineRange::new("a.rs", DiffSide::Original, 2, 7);
    let range_marker = DiffOverviewMarker::range(range.clone(), blue)
        .with_lane(DiffOverviewLane::Wide)
        .with_priority(90)
        .with_min_height(4.5);
    assert_eq!(range_marker.target(), &DiffOverviewTarget::Range(range));
    assert_eq!(range_marker.lane(), DiffOverviewLane::Wide);
    assert_eq!(range_marker.color(), blue);
    assert_eq!(range_marker.priority(), 90);
    assert_eq!(range_marker.min_height(), 4.5);

    let file_marker = DiffOverviewMarker::file("a.rs", green);
    assert_eq!(
        file_marker.target(),
        &DiffOverviewTarget::File(SharedString::from("a.rs"))
    );
    assert_eq!(file_marker.lane(), DiffOverviewLane::Background);
    assert_eq!(file_marker.priority(), 10);
    assert_eq!(file_marker.min_height(), 1.0);

    let header_marker = DiffOverviewMarker::file_header("a.rs", yellow);
    assert_eq!(
        header_marker.target(),
        &DiffOverviewTarget::FileHeader(SharedString::from("a.rs"))
    );
    assert_eq!(header_marker.lane(), DiffOverviewLane::Divider);
    assert_eq!(header_marker.priority(), 10);
    assert_eq!(header_marker.min_height(), 1.0);

    for invalid in [0.0, 0.5, -3.0, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        let clamped = DiffOverviewMarker::file("a.rs", green).with_min_height(invalid);
        assert_eq!(clamped.min_height(), 1.0);
    }

    let empty_default = DiffOverviewMarkers::default();
    let empty_new = DiffOverviewMarkers::new([]);
    assert!(empty_default.is_empty());
    assert_eq!(empty_default.len(), 0);
    assert!(empty_default.ptr_eq(&empty_new));

    let markers: DiffOverviewMarkers = [line_marker, range_marker].into_iter().collect();
    assert!(!markers.is_empty());
    assert_eq!(markers.len(), 2);
    assert_eq!(markers.items().len(), 2);
    assert!(markers.ptr_eq(&markers.clone()));
    assert!(!markers.ptr_eq(&empty_default));
}

#[test]
fn empty_rows_and_degenerate_heights_emit_no_rects() {
    let empty_proj = ProjectionFixture::new(Vec::new(), DiffMode::Unified, None, &[]);
    let empty_rects = compute_overview_rects(
        &empty_proj.input(),
        true,
        Some(change_colors()),
        &[DiffOverviewMarker::file("a.rs", gpui::yellow())],
        bounds_for_track(100.0),
    );
    assert!(empty_rects.is_empty());

    let doc = fixture::modified("a.rs", "one\ntwo\n", "one\nchanged\n");
    let proj = ProjectionFixture::new(vec![doc], DiffMode::Unified, None, &[]);
    for bad_height in [
        0.0,
        5.0,
        2.0 * TRACK_PADDING_Y,
        -12.0,
        f32::NAN,
        f32::INFINITY,
    ] {
        let rects = compute_overview_rects(
            &proj.input(),
            true,
            Some(change_colors()),
            &[DiffOverviewMarker::file("a.rs", gpui::yellow())],
            bad_height,
        );
        assert!(rects.is_empty(), "expected empty for height {bad_height}");
    }

    let collapsed_single = ProjectionFixture::new(
        vec![fixture::modified("a.rs", "one\n", "two\n")],
        DiffMode::Unified,
        None,
        &["a.rs"],
    );
    assert_eq!(effective_first_row(&collapsed_single.rows, false), 0);
    let rects = compute_overview_rects(
        &collapsed_single.input(),
        false,
        None,
        &[DiffOverviewMarker::file("a.rs", gpui::yellow())],
        bounds_for_track(100.0),
    );
    assert_eq!(
        rects,
        vec![OverviewRect {
            x: 2.0,
            y: 0.0,
            width: 3.0,
            height: 100.0,
            color: gpui::yellow(),
        }]
    );
}

#[test]
fn target_resolution_handles_header_visibility_folds_clipping_and_collapsed_files() {
    let original_a = (1..=30).map(|n| format!("line {n}\n")).collect::<String>();
    let modified_a = original_a.replace("line 15\n", "changed 15\n");
    let doc_a = fixture::modified("a.rs", &original_a, &modified_a);
    let doc_b = fixture::modified("b.rs", "b1\nb2\n", "b1\nb2-new\n");

    let proj = ProjectionFixture::new(vec![doc_a, doc_b], DiffMode::Unified, Some(1), &["b.rs"]);
    let input = proj.input();
    assert_eq!(effective_first_row(&proj.rows, true), 0);

    let line15_row = resolve_target(
        &DiffOverviewTarget::Line(DiffLinePosition::new("a.rs", DiffSide::Modified, 15)),
        &input,
        0,
    );
    let line15_orig_row = resolve_target(
        &DiffOverviewTarget::Line(DiffLinePosition::new("a.rs", DiffSide::Original, 15)),
        &input,
        0,
    );
    assert_eq!(line15_orig_row, Some(3..4));
    assert_eq!(line15_row, Some(4..5));

    let folded_row = resolve_target(
        &DiffOverviewTarget::Line(DiffLinePosition::new("a.rs", DiffSide::Modified, 2)),
        &input,
        0,
    );
    assert_eq!(folded_row, Some(1..2));

    assert_eq!(
        resolve_target(
            &DiffOverviewTarget::Line(DiffLinePosition::new("a.rs", DiffSide::Modified, 999)),
            &input,
            0,
        ),
        None
    );

    let b_header = proj.header_rows[1];
    assert_eq!(
        resolve_target(
            &DiffOverviewTarget::Line(DiffLinePosition::new("b.rs", DiffSide::Modified, 2)),
            &input,
            0,
        ),
        Some(b_header..b_header + 1)
    );
    assert_eq!(
        resolve_target(
            &DiffOverviewTarget::Range(DiffLineRange::new("b.rs", DiffSide::Modified, 1, 2)),
            &input,
            0,
        ),
        Some(b_header..b_header + 1)
    );
    assert_eq!(
        resolve_target(
            &DiffOverviewTarget::File(SharedString::from("b.rs")),
            &input,
            0
        ),
        Some(b_header..b_header + 1)
    );
    assert_eq!(
        resolve_target(
            &DiffOverviewTarget::FileHeader(SharedString::from("b.rs")),
            &input,
            0
        ),
        Some(b_header..b_header + 1)
    );

    let reversed = resolve_target(
        &DiffOverviewTarget::Range(DiffLineRange::new("a.rs", DiffSide::Modified, 16, 14)),
        &input,
        0,
    );
    assert_eq!(reversed, Some(2..6));

    let cross_side = resolve_target(
        &DiffOverviewTarget::Range(
            DiffLineRange::new("a.rs", DiffSide::Modified, 15, 15)
                .with_end_side(DiffSide::Original),
        ),
        &input,
        0,
    );
    assert_eq!(cross_side, Some(3..5));

    let sparse = DiffFile::parse(
        "--- a/sparse.rs\n+++ b/sparse.rs\n@@ -100,2 +100,2 @@\n same\n-old\n+new\n",
    )
    .unwrap();
    let sparse_proj = ProjectionFixture::new(sparse, DiffMode::Unified, None, &[]);
    let sparse_input = sparse_proj.input();
    assert_eq!(
        resolve_target(
            &DiffOverviewTarget::Range(DiffLineRange::new(
                "sparse.rs",
                DiffSide::Modified,
                90,
                105
            )),
            &sparse_input,
            0,
        ),
        Some(2..5)
    );
    assert_eq!(
        resolve_target(
            &DiffOverviewTarget::Range(DiffLineRange::new("sparse.rs", DiffSide::Modified, 10, 20)),
            &sparse_input,
            0,
        ),
        None
    );

    let single = ProjectionFixture::new(
        vec![fixture::modified("a.rs", "one\ntwo\n", "one\nthree\n")],
        DiffMode::Split,
        None,
        &[],
    );
    let single_input = single.input();
    assert_eq!(effective_first_row(&single.rows, false), 1);
    assert_eq!(
        resolve_target(
            &DiffOverviewTarget::FileHeader(SharedString::from("a.rs")),
            &single_input,
            1,
        ),
        None
    );
    assert_eq!(
        resolve_target(
            &DiffOverviewTarget::File(SharedString::from("a.rs")),
            &single_input,
            1,
        ),
        Some(1..3)
    );
    assert_eq!(
        resolve_target(
            &DiffOverviewTarget::Line(DiffLinePosition::new("a.rs", DiffSide::Modified, 1)),
            &single_input,
            1,
        ),
        Some(1..2)
    );

    let collapsed_first = ProjectionFixture::new(
        vec![
            fixture::modified("a.rs", "one\n", "two\n"),
            fixture::modified("b.rs", "three\n", "four\n"),
        ],
        DiffMode::Unified,
        None,
        &["a.rs"],
    );
    let collapsed_first_input = collapsed_first.input();
    assert_eq!(effective_first_row(&collapsed_first.rows, false), 1);
    assert_eq!(
        resolve_target(
            &DiffOverviewTarget::Line(DiffLinePosition::new("a.rs", DiffSide::Modified, 1)),
            &collapsed_first_input,
            1,
        ),
        None
    );
    assert_eq!(
        resolve_target(
            &DiffOverviewTarget::File(SharedString::from("a.rs")),
            &collapsed_first_input,
            1,
        ),
        None
    );
}

#[test]
fn overview_changes_maps_added_removed_modified_and_coalesces_adjacent_bins() {
    let doc = fixture::modified(
        "a.rs",
        "ctx1\nold1\nold2\ndel1\ndel2\nctx2\n",
        "ctx1\nnew1\nnew2\nctx2\n",
    );
    let mut proj = ProjectionFixture::new(vec![doc], DiffMode::Split, None, &[]);
    assert_eq!(proj.rows.len(), 7);
    proj.row_heights.record(0, 0.0);
    let colors = change_colors();
    let rects = compute_overview_rects(
        &proj.input(),
        false,
        Some(colors),
        &[],
        bounds_for_track(60.0),
    );
    assert_eq!(
        rects,
        vec![
            OverviewRect {
                x: 2.0,
                y: 10.0,
                width: 3.0,
                height: 20.0,
                color: colors.modified,
            },
            OverviewRect {
                x: 2.0,
                y: 30.0,
                width: 3.0,
                height: 20.0,
                color: colors.removed,
            },
        ]
    );

    let added_doc = fixture::modified(
        "b.rs",
        "ctx1\nold1\nctx2\nctx3\n",
        "ctx1\nold1\nadd1\nadd2\nctx2\nctx3\n",
    );
    let mut added_proj = ProjectionFixture::new(vec![added_doc], DiffMode::Unified, None, &[]);
    added_proj.row_heights.record(0, 0.0);
    let added_rects = compute_overview_rects(
        &added_proj.input(),
        false,
        Some(colors),
        &[],
        bounds_for_track(60.0),
    );
    assert_eq!(
        added_rects,
        vec![OverviewRect {
            x: 2.0,
            y: 20.0,
            width: 3.0,
            height: 20.0,
            color: colors.added,
        }]
    );
}

#[test]
fn overview_changes_upgrades_bin_with_added_and_removed_to_modified_on_large_file() {
    let mut old_lines: Vec<String> = (1..=5000).map(|n| format!("line {n}\n")).collect();
    let mut new_lines = old_lines.clone();

    for ix in 502..505 {
        old_lines[ix] = format!("old {ix}\n");
        new_lines[ix] = format!("new {ix}\n");
    }
    let removed_only_ix = 2000;
    old_lines[removed_only_ix] = "only removed\n".to_owned();
    new_lines.remove(removed_only_ix);

    let added_only_ix = 4000;
    new_lines.insert(added_only_ix, "only added\n".to_owned());

    let doc = fixture::modified("big.rs", &old_lines.concat(), &new_lines.concat());
    let proj = ProjectionFixture::new(vec![doc], DiffMode::Unified, None, &[]);
    let colors = change_colors();
    let rects = compute_overview_rects(
        &proj.input(),
        false,
        Some(colors),
        &[],
        bounds_for_track(500.0),
    );

    assert_eq!(rects.len(), 3);
    assert_eq!(rects[0].color, colors.modified);
    assert_eq!(rects[1].color, colors.removed);
    assert_eq!(rects[2].color, colors.added);
}

#[test]
fn layers_paint_bottom_to_top_with_lane_geometry_priorities_and_coalescing() {
    let doc1 = fixture::modified("a.rs", "a1\na2\na3\n", "a1\na2_mod\na3\n");
    let doc2 = fixture::modified("b.rs", "b1\nb2\nb3\n", "b1\nb2\nb3_add\nb4\n");
    let proj = ProjectionFixture::new(vec![doc1, doc2], DiffMode::Unified, None, &[]);

    let colors = change_colors();
    let file_tint: Hsla = gpui::yellow();
    let low_bg: Hsla = gpui::white();
    let div_low: Hsla = gpui::red();
    let div_high: Hsla = gpui::blue();
    let fg_a: Hsla = gpui::green();
    let fg_b: Hsla = gpui::yellow();
    let wide_color: Hsla = gpui::green();

    let markers = [
        DiffOverviewMarker::file("a.rs", low_bg).with_priority(1),
        DiffOverviewMarker::file("b.rs", file_tint).with_priority(10),
        DiffOverviewMarker::file_header("b.rs", div_low).with_priority(5),
        DiffOverviewMarker::file_header("b.rs", div_high).with_priority(20),
        DiffOverviewMarker::file_header("b.rs", div_low).with_priority(20),
        DiffOverviewMarker::line(DiffLinePosition::new("a.rs", DiffSide::Modified, 2), fg_a)
            .with_priority(40)
            .with_min_height(1.0),
        DiffOverviewMarker::line(
            DiffLinePosition::new("a.rs", DiffSide::Modified, 2),
            wide_color,
        )
        .with_lane(DiffOverviewLane::Wide)
        .with_priority(40)
        .with_min_height(1.0),
        DiffOverviewMarker::line(DiffLinePosition::new("a.rs", DiffSide::Modified, 3), fg_a)
            .with_priority(40)
            .with_min_height(1.0),
        DiffOverviewMarker::line(DiffLinePosition::new("b.rs", DiffSide::Modified, 1), fg_b)
            .with_priority(30)
            .with_min_height(1.0),
        DiffOverviewMarker::line(DiffLinePosition::new("b.rs", DiffSide::Modified, 1), fg_a)
            .with_priority(60)
            .with_min_height(1.0),
        DiffOverviewMarker::line(DiffLinePosition::new("b.rs", DiffSide::Modified, 2), fg_a)
            .with_priority(60)
            .with_min_height(1.0),
    ];

    let total_rows = proj.rows.len();
    let track_height = total_rows as f32 * 10.0;
    let rects = compute_overview_rects(
        &proj.input(),
        true,
        Some(colors),
        &markers,
        bounds_for_track(track_height),
    );

    let bg_rects: Vec<_> = rects
        .iter()
        .take_while(|rect| rect.x == 2.0)
        .copied()
        .collect();
    let div_rects: Vec<_> = rects
        .iter()
        .skip(bg_rects.len())
        .take_while(|rect| rect.x == 1.0)
        .copied()
        .collect();
    let fg_rects: Vec<_> = rects
        .iter()
        .skip(bg_rects.len() + div_rects.len())
        .copied()
        .collect();
    assert_eq!(
        bg_rects.len() + div_rects.len() + fg_rects.len(),
        rects.len()
    );

    assert!(bg_rects.iter().all(|rect| rect.width == 3.0));
    assert_eq!(
        bg_rects,
        vec![
            OverviewRect {
                x: 2.0,
                y: 0.0,
                width: 3.0,
                height: 20.0,
                color: low_bg,
            },
            OverviewRect {
                x: 2.0,
                y: 20.0,
                width: 3.0,
                height: 10.0,
                color: colors.removed,
            },
            OverviewRect {
                x: 2.0,
                y: 30.0,
                width: 3.0,
                height: 10.0,
                color: colors.added,
            },
            OverviewRect {
                x: 2.0,
                y: 40.0,
                width: 3.0,
                height: 10.0,
                color: low_bg,
            },
            OverviewRect {
                x: 2.0,
                y: 50.0,
                width: 3.0,
                height: 60.0,
                color: file_tint,
            },
        ]
    );

    assert_eq!(
        div_rects,
        vec![OverviewRect {
            x: 1.0,
            y: 50.0,
            width: 14.0,
            height: 1.0,
            color: div_low,
        }]
    );

    assert_eq!(
        fg_rects,
        vec![
            OverviewRect {
                x: 5.0,
                y: 30.0,
                width: 10.0,
                height: 10.0,
                color: wide_color,
            },
            OverviewRect {
                x: 7.0,
                y: 40.0,
                width: 7.0,
                height: 10.0,
                color: fg_a,
            },
            OverviewRect {
                x: 7.0,
                y: 60.0,
                width: 7.0,
                height: 20.0,
                color: fg_a,
            },
        ]
    );
}

#[test]
fn min_height_expands_symmetrically_and_clamps_to_track_bounds() {
    let old = (1..=100).map(|n| format!("line {n}\n")).collect::<String>();
    let doc = fixture::modified("a.rs", &old, &old);
    let proj = ProjectionFixture::new(vec![doc], DiffMode::Unified, None, &[]);
    let color = gpui::blue();

    let markers = [
        DiffOverviewMarker::line(DiffLinePosition::new("a.rs", DiffSide::Modified, 1), color),
        DiffOverviewMarker::line(DiffLinePosition::new("a.rs", DiffSide::Modified, 50), color)
            .with_min_height(3.0),
        DiffOverviewMarker::line(
            DiffLinePosition::new("a.rs", DiffSide::Modified, 100),
            color,
        ),
    ];
    let rects = compute_overview_rects(
        &proj.input(),
        false,
        None,
        &markers,
        bounds_for_track(100.0),
    );
    assert_eq!(
        rects,
        vec![
            OverviewRect {
                x: 7.0,
                y: 0.0,
                width: 7.0,
                height: 2.0,
                color,
            },
            OverviewRect {
                x: 7.0,
                y: 48.0,
                width: 7.0,
                height: 3.0,
                color,
            },
            OverviewRect {
                x: 7.0,
                y: 98.0,
                width: 7.0,
                height: 2.0,
                color,
            },
        ]
    );

    let oversized =
        [
            DiffOverviewMarker::line(DiffLinePosition::new("a.rs", DiffSide::Modified, 50), color)
                .with_min_height(500.0),
        ];
    let clamped = compute_overview_rects(
        &proj.input(),
        false,
        None,
        &oversized,
        bounds_for_track(100.0),
    );
    assert_eq!(
        clamped,
        vec![OverviewRect {
            x: 7.0,
            y: 0.0,
            width: 7.0,
            height: 100.0,
            color,
        }]
    );
}

#[test]
fn overview_cache_hits_invalidates_and_guards_against_aba_pointer_reuse() {
    let doc = fixture::modified("a.rs", "one\ntwo\n", "one\nthree\n");
    let proj = ProjectionFixture::new(vec![doc], DiffMode::Unified, None, &[]);
    let input = proj.input();
    let colors = change_colors();
    let alt_colors = OverviewChangeColors {
        added: gpui::yellow(),
        removed: gpui::red(),
        modified: gpui::blue(),
    };

    let markers_a = DiffOverviewMarkers::new([DiffOverviewMarker::line(
        DiffLinePosition::new("a.rs", DiffSide::Modified, 1),
        gpui::red(),
    )]);
    let mut cache = OverviewCache::default();

    assert!(cache.sync_parts(
        &input,
        1,
        true,
        true,
        bounds_for_track(100.0),
        Some(colors),
        &markers_a,
    ));
    let snapshot = cache.rects().to_vec();
    assert!(!snapshot.is_empty());

    assert!(!cache.sync_parts(
        &input,
        1,
        true,
        true,
        bounds_for_track(100.0),
        Some(colors),
        &markers_a,
    ));
    assert!(!cache.sync_parts(
        &input,
        1,
        true,
        true,
        bounds_for_track(100.0),
        Some(colors),
        &markers_a.clone(),
    ));

    assert!(cache.sync_parts(
        &input,
        2,
        true,
        true,
        bounds_for_track(100.0),
        Some(colors),
        &markers_a,
    ));
    assert!(cache.sync_parts(
        &input,
        2,
        false,
        true,
        bounds_for_track(100.0),
        Some(colors),
        &markers_a,
    ));
    assert!(cache.sync_parts(
        &input,
        2,
        false,
        false,
        bounds_for_track(100.0),
        Some(colors),
        &markers_a,
    ));
    assert!(cache.sync_parts(
        &input,
        2,
        false,
        true,
        bounds_for_track(100.0),
        Some(colors),
        &markers_a,
    ));
    assert!(cache.sync_parts(
        &input,
        2,
        false,
        true,
        bounds_for_track(100.0),
        Some(alt_colors),
        &markers_a,
    ));
    assert!(!cache.sync_parts(
        &input,
        2,
        false,
        true,
        bounds_for_track(99.4),
        Some(alt_colors),
        &markers_a,
    ));
    assert!(cache.sync_parts(
        &input,
        2,
        false,
        true,
        bounds_for_track(101.0),
        Some(alt_colors),
        &markers_a,
    ));

    let markers_dropped = DiffOverviewMarkers::new([DiffOverviewMarker::line(
        DiffLinePosition::new("a.rs", DiffSide::Modified, 2),
        gpui::blue(),
    )]);
    assert!(cache.sync_parts(
        &input,
        2,
        false,
        true,
        bounds_for_track(101.0),
        Some(alt_colors),
        &markers_dropped,
    ));
    drop(markers_dropped);

    let markers_reallocated = DiffOverviewMarkers::new([DiffOverviewMarker::line(
        DiffLinePosition::new("a.rs", DiffSide::Modified, 2),
        gpui::green(),
    )]);
    assert!(cache.sync_parts(
        &input,
        2,
        false,
        true,
        bounds_for_track(101.0),
        Some(alt_colors),
        &markers_reallocated,
    ));
    assert!(cache.rects().iter().any(|rect| rect.color == gpui::green()));
}

#[test]
fn collapsed_file_only_projects_in_scope_lines_and_ranges() {
    let mut files = vec![fixture::modified("a.rs", "a1\na2\n", "a1\na2_mod\n")];
    files.extend(
        DiffFile::parse(
            "--- a/b.rs\n+++ b/b.rs\n@@ -10,3 +10,3 @@\n ctx1\n-old1\n+new1\n ctx2\n@@ -50,2 +50,2 @@\n-old2\n+new2\n ctx3\n",
        )
        .unwrap(),
    );
    let proj = ProjectionFixture::new(files, DiffMode::Unified, None, &["b.rs"]);
    let input = proj.input();
    let b_header = proj.header_rows[1];

    for bad_pos in [
        DiffLinePosition::new("b.rs", DiffSide::Modified, 1),
        DiffLinePosition::new("b.rs", DiffSide::Modified, 25),
        DiffLinePosition::new("b.rs", DiffSide::Original, 999),
    ] {
        assert_eq!(
            resolve_target(&DiffOverviewTarget::Line(bad_pos), &input, 0),
            None
        );
    }

    for bad_range in [
        DiffLineRange::new("b.rs", DiffSide::Modified, 1, 5),
        DiffLineRange::new("b.rs", DiffSide::Modified, 20, 40),
        DiffLineRange::new("b.rs", DiffSide::Original, 100, 120),
    ] {
        assert_eq!(
            resolve_target(&DiffOverviewTarget::Range(bad_range), &input, 0),
            None
        );
    }

    for valid_pos in [
        DiffLinePosition::new("b.rs", DiffSide::Modified, 11),
        DiffLinePosition::new("b.rs", DiffSide::Original, 50),
    ] {
        assert_eq!(
            resolve_target(&DiffOverviewTarget::Line(valid_pos), &input, 0),
            Some(b_header..b_header + 1)
        );
    }

    for valid_range in [
        DiffLineRange::new("b.rs", DiffSide::Modified, 10, 12),
        DiffLineRange::new("b.rs", DiffSide::Modified, 12, 55),
    ] {
        assert_eq!(
            resolve_target(&DiffOverviewTarget::Range(valid_range), &input, 0),
            Some(b_header..b_header + 1)
        );
    }

    let phantom_markers = [
        DiffOverviewMarker::line(
            DiffLinePosition::new("b.rs", DiffSide::Modified, 25),
            gpui::red(),
        ),
        DiffOverviewMarker::range(
            DiffLineRange::new("b.rs", DiffSide::Modified, 20, 40),
            gpui::blue(),
        ),
    ];
    assert!(
        compute_overview_rects(
            &input,
            true,
            None,
            &phantom_markers,
            bounds_for_track(100.0)
        )
        .is_empty()
    );

    let valid_markers = [DiffOverviewMarker::line(
        DiffLinePosition::new("b.rs", DiffSide::Modified, 11),
        gpui::green(),
    )
    .with_min_height(1.0)];
    let rects = compute_overview_rects(&input, true, None, &valid_markers, bounds_for_track(100.0));
    assert_eq!(rects.len(), 1);
    assert_eq!(rects[0].color, gpui::green());
}

#[test]
fn adjacent_equal_color_divider_bins_coalesce() {
    let proj = ProjectionFixture::new(
        vec![
            fixture::modified("a.rs", "a1\n", "a2\n"),
            fixture::modified("b.rs", "b1\n", "b2\n"),
            fixture::modified("c.rs", "c1\n", "c2\n"),
        ],
        DiffMode::Unified,
        None,
        &["a.rs", "b.rs", "c.rs"],
    );
    let input = proj.input();
    let red = gpui::red();
    let blue = gpui::blue();

    let all_same = [
        DiffOverviewMarker::file_header("a.rs", red),
        DiffOverviewMarker::file_header("b.rs", red),
        DiffOverviewMarker::file_header("c.rs", red),
    ];
    assert_eq!(
        compute_overview_rects(&input, true, None, &all_same, bounds_for_track(3.0)),
        vec![OverviewRect {
            x: 1.0,
            y: 0.0,
            width: 14.0,
            height: 3.0,
            color: red,
        }]
    );

    let split_color = [
        DiffOverviewMarker::file_header("a.rs", red),
        DiffOverviewMarker::file_header("b.rs", red),
        DiffOverviewMarker::file_header("c.rs", blue),
    ];
    assert_eq!(
        compute_overview_rects(&input, true, None, &split_color, bounds_for_track(3.0)),
        vec![
            OverviewRect {
                x: 1.0,
                y: 0.0,
                width: 14.0,
                height: 2.0,
                color: red,
            },
            OverviewRect {
                x: 1.0,
                y: 2.0,
                width: 14.0,
                height: 1.0,
                color: blue,
            },
        ]
    );
}

#[test]
fn markers_follow_measured_row_heights_not_row_indices() {
    let original: String = (1..=20).map(|ix| format!("l{ix}\n")).collect();
    let modified = original.replace("l15\n", "l15x\n");
    let doc = fixture::modified("a.rs", &original, &modified);
    let mut proj = ProjectionFixture::new(vec![doc], DiffMode::Unified, None, &[]);
    let position = DiffLinePosition::new("a.rs", DiffSide::Modified, 15);
    let row = source_row_for(&proj.file_rows, &proj.files, &proj.file_ixs, &position).unwrap();
    assert!(row > 1);
    let rows = proj.rows.len();
    let markers = DiffOverviewMarkers::new([
        DiffOverviewMarker::line(position, gpui::red()).with_min_height(1.0)
    ]);
    let bounds = bounds_for_track(100.0);
    let mut cache = OverviewCache::default();

    assert!(cache.sync_parts(&proj.input(), 1, true, false, bounds, None, &markers));
    let uniform_y = ((row as f64 * 100.0) / rows as f64).floor() as f32;
    assert_eq!(cache.rects()[0].y, uniform_y);
    assert!(!cache.sync_parts(&proj.input(), 1, true, false, bounds, None, &markers));

    proj.row_heights.record(1, 1.0 + rows as f32);
    assert!(cache.sync_parts(&proj.input(), 1, true, false, bounds, None, &markers));
    let tall_y = (((row + rows) as f64 * 100.0) / (2 * rows) as f64).floor() as f32;
    assert_eq!(cache.rects()[0].y, tall_y);
    assert!(tall_y > uniform_y);

    proj.row_heights.record(1, 1.2 + rows as f32);
    assert!(!cache.sync_parts(&proj.input(), 1, true, false, bounds, None, &markers));
}

#[test]
fn row_heights_mirror_list_measurements_splices_and_hints() {
    let mut heights = RowHeights::default();
    heights.reset(4);
    heights.set_hint(20.0);
    assert_eq!(heights.height(0), 20.0);

    let generation = heights.generation();
    heights.record(1, 20.3);
    assert_eq!(heights.generation(), generation);
    assert_eq!(heights.height(1), 20.3);
    heights.record(2, 40.0);
    assert_ne!(heights.generation(), generation);
    let generation = heights.generation();
    heights.record(2, 40.2);
    heights.record(9, 50.0);
    heights.record(0, f32::NAN);
    heights.record(0, -1.0);
    assert_eq!(heights.generation(), generation);
    assert_eq!(heights.height(2), 40.0);
    assert_eq!(heights.height(0), 20.0);

    heights.set_hint(10.0);
    assert_eq!(
        (0..4).map(|ix| heights.height(ix)).collect::<Vec<_>>(),
        [20.0, 20.3, 40.0, 20.0]
    );

    heights.splice(1..2, 3);
    assert_eq!(
        (0..heights.len())
            .map(|ix| heights.height(ix))
            .collect::<Vec<_>>(),
        [20.0, 10.0, 10.0, 10.0, 40.0, 20.0]
    );
    heights.splice(5..9, 0);
    assert_eq!(heights.len(), 5);

    heights.forget();
    assert!((0..heights.len()).all(|ix| heights.height(ix) == 10.0));
    let generation = heights.generation();
    heights.forget();
    assert_eq!(heights.generation(), generation);

    heights.record(0, 30.0);
    heights.reset(2);
    assert_eq!(heights.len(), 2);
    assert_eq!(heights.height(0), 10.0);
}

#[test]
fn mean_visual_lines_estimates_soft_wrap_per_side_with_a_cap() {
    let line = "x".repeat(45);
    let original = format!("{line}\n{line}\n{line}\n{}\n", "b".repeat(1000));
    let modified = format!("{line}\n{line}\n{line}\n{}\n", "c".repeat(1000));
    let doc = fixture::modified("a.rs", &original, &modified);
    let code_rows = |rows: &[DisplayRow]| {
        rows.iter()
            .filter(|row| matches!(row, DisplayRow::Code { .. }))
            .count()
    };

    let unified = ProjectionFixture::new(vec![doc.clone()], DiffMode::Unified, None, &[]);
    assert_eq!(code_rows(&unified.rows), 5);
    let other = (unified.rows.len() - 5) as f32;
    assert_eq!(
        mean_visual_lines(&unified.files, &unified.rows, [20.0, 20.0]),
        (3.0 * 3.0 + 2.0 * 8.0 + other) / unified.rows.len() as f32
    );

    let split = ProjectionFixture::new(vec![doc], DiffMode::Split, None, &[]);
    assert_eq!(code_rows(&split.rows), 4);
    let other = (split.rows.len() - 4) as f32;
    assert_eq!(
        mean_visual_lines(&split.files, &split.rows, [50.0, 10.0]),
        (3.0 * 5.0 + 8.0 + other) / split.rows.len() as f32
    );

    assert_eq!(mean_visual_lines(&split.files, &[], [20.0, 20.0]), 1.0);
    assert_eq!(
        mean_visual_lines(&split.files, &split.rows, [0.0, -5.0]),
        (3.0 * 8.0 + 8.0 + other) / split.rows.len() as f32
    );
}

#[test]
fn source_lines_count_display_cells_after_tab_expansion() {
    let doc = fixture::modified("a.rs", "\tab\n日本\nplain\n", "\tab\n日本\nplain!\n");
    let cells: Vec<u32> = doc
        .lines(DiffSide::Modified)
        .iter()
        .map(|line| line.cells())
        .collect();
    assert_eq!(cells, [6, 4, 6]);
}

#[test]
fn row_hints_never_override_measured_rows_until_unmeasured() {
    let mut heights = RowHeights::default();
    heights.reset(3);
    heights.set_hint(20.0);

    let generation = heights.generation();
    heights.set_row_hint(1, 80.0);
    assert_eq!(heights.height(1), 80.0);
    assert!(!heights.is_measured(1));
    assert_ne!(heights.generation(), generation);
    let generation = heights.generation();
    heights.set_row_hint(1, 80.2);
    heights.set_row_hint(7, 80.0);
    heights.set_row_hint(0, f32::NAN);
    assert_eq!(heights.generation(), generation);

    assert!(heights.record(1, 120.0));
    assert!(heights.is_measured(1));
    heights.set_row_hint(1, 60.0);
    assert_eq!(heights.height(1), 120.0);

    heights.unmeasure(1);
    assert!(!heights.is_measured(1));
    assert_eq!(heights.height(1), 120.0);
    heights.set_row_hint(1, 60.0);
    assert_eq!(heights.height(1), 60.0);

    assert!(!heights.record(2, 20.2));
    assert!(heights.is_measured(2));
    assert_eq!(heights.height(2), 20.2);
}

#[test]
fn annotation_rows_stack_cards_in_unified_and_take_the_taller_side_in_split() {
    let original = Some(DiffSide::Original);
    let modified = Some(DiffSide::Modified);
    let cards = [
        (7, original),
        (3, modified),
        (7, modified),
        (12, None),
        (7, modified),
        (3, original),
        (0, None),
        (0, None),
    ];
    assert_eq!(
        annotation_row_counts(cards, false),
        [(0, 2), (3, 2), (7, 3), (12, 1)]
    );
    assert_eq!(
        annotation_row_counts(cards, true),
        [(0, 2), (3, 1), (7, 2), (12, 1)]
    );
    assert!(annotation_row_counts([], true).is_empty());
}

#[test]
fn card_height_learns_the_smallest_rendered_card() {
    assert_eq!(annotation_card_height(84.0, 20.0, None, 20.0), Some(64.0));
    assert_eq!(annotation_card_height(90.0, 20.0, Some(64.0), 20.0), None);
    assert_eq!(annotation_card_height(64.3, 0.0, Some(64.0), 20.0), None);
    assert_eq!(
        annotation_card_height(60.0, 0.0, Some(64.0), 20.0),
        Some(60.0)
    );
    assert_eq!(annotation_card_height(28.0, 20.0, None, 20.0), None);
    assert_eq!(annotation_card_height(160.0, 20.0, None, 20.0), None);
    assert_eq!(annotation_card_height(140.0, 20.0, None, 20.0), Some(120.0));
}

fn list_total(list: &ListState) -> f32 {
    f32::from(list.max_offset_for_scrollbar().y)
}

fn mirror_total(heights: &RowHeights) -> f32 {
    (0..heights.len()).map(|ix| heights.height(ix)).sum()
}

#[test]
fn row_heights_stay_in_step_with_list_state_hints() {
    let list = ListState::new(0, ListAlignment::Top, px(0.));
    let mut heights = RowHeights::default();

    heights.set_hint(20.0);
    heights.reset(10);
    list.reset_with_uniform_height(10, px(20.));
    assert_eq!(list_total(&list), mirror_total(&heights));

    inject_row_hints(&list, &mut heights, &[(80.0, vec![2, 5]), (140.0, vec![7])]);
    assert_eq!(list_total(&list), 20.0 * 7.0 + 80.0 * 2.0 + 140.0);
    assert_eq!(list_total(&list), mirror_total(&heights));

    heights.set_hint(25.0);
    heights.splice(3..4, 3);
    list.splice(3..4, 3);
    let _ = list.clone().with_uniform_item_height(px(25.));
    assert_eq!(list.item_count(), heights.len());
    assert_eq!(list_total(&list), mirror_total(&heights));

    heights.set_hint(30.0);
    let _ = list.clone().with_uniform_item_height(px(30.));
    assert_eq!(list_total(&list), mirror_total(&heights));

    heights.set_hint(22.0);
    heights.reset(4);
    list.reset_with_uniform_height(4, px(22.));
    assert_eq!(list_total(&list), mirror_total(&heights));
}

#[test]
fn injecting_row_hints_leaves_the_scroll_anchor_alone() {
    let list = ListState::new(0, ListAlignment::Top, px(0.));
    let mut heights = RowHeights::default();
    heights.set_hint(20.0);
    heights.reset(12);
    list.reset_with_uniform_height(12, px(20.));
    let anchor = ListOffset {
        item_ix: 6,
        offset_in_item: px(7.),
    };
    list.scroll_to(anchor);

    inject_row_hints(&list, &mut heights, &[(64.0, vec![2, 9]), (90.0, vec![4])]);

    assert_eq!(list.logical_scroll_top(), anchor);
    assert_eq!(list_total(&list), mirror_total(&heights));
}

#[test]
fn scoped_overview_ignores_muted_changes_and_filters_collapsed_markers() {
    let original = (1..=60)
        .map(|line| format!("line {line}\n"))
        .collect::<String>();
    let modified = original
        .replace("line 5\n", "other 5\n")
        .replace("line 30\n", "active 30\n");
    let files = vec![fixture::modified("scoped.txt", &original, &modified)];
    let ixs = file_ixs(&files);
    let scopes = vec![Some(DiffFileScope::new(vec![1], DiffScopeKind::OtherGroup))];
    let collapsed = HashSet::new();
    let expanded = vec![vec![0..26]];
    let rows = project_rows_for_scoped(
        &files,
        &scopes,
        DiffMode::Split,
        Some(3),
        2,
        &collapsed,
        &expanded,
    );
    let file_rows = source_rows(&files, &rows);
    let header_rows = vec![0];
    let mut row_heights = RowHeights::default();
    row_heights.reset(rows.len());
    row_heights.set_hint(1.0);
    let input = ProjectionInput {
        files: &files,
        scopes: &scopes,
        file_ixs: &ixs,
        file_rows: &file_rows,
        header_rows: &header_rows,
        rows: &rows,
        collapsed: &collapsed,
        row_heights: &row_heights,
    };
    let rects = compute_overview_rects(&input, false, Some(change_colors()), &[], 200.0);
    assert_eq!(rects.len(), 1);

    let collapsed_set: HashSet<SharedString> = [SharedString::from("scoped.txt")].into();
    let collapsed_rows = project_rows_for_scoped(
        &files,
        &scopes,
        DiffMode::Split,
        Some(3),
        2,
        &collapsed_set,
        &[Vec::new()],
    );
    let collapsed_file_rows = source_rows(&files, &collapsed_rows);
    let mut collapsed_heights = RowHeights::default();
    collapsed_heights.reset(collapsed_rows.len());
    collapsed_heights.set_hint(1.0);
    let collapsed_input = ProjectionInput {
        files: &files,
        scopes: &scopes,
        file_ixs: &ixs,
        file_rows: &collapsed_file_rows,
        header_rows: &header_rows,
        rows: &collapsed_rows,
        collapsed: &collapsed_set,
        row_heights: &collapsed_heights,
    };
    assert_eq!(
        resolve_target(
            &DiffOverviewTarget::Line(DiffLinePosition::new("scoped.txt", DiffSide::Modified, 5)),
            &collapsed_input,
            0,
        ),
        None
    );
    assert_eq!(
        resolve_target(
            &DiffOverviewTarget::Range(DiffLineRange::new("scoped.txt", DiffSide::Modified, 5, 5)),
            &collapsed_input,
            0,
        ),
        None
    );
    assert_eq!(
        resolve_target(
            &DiffOverviewTarget::Line(DiffLinePosition::new("scoped.txt", DiffSide::Modified, 30)),
            &collapsed_input,
            0,
        ),
        Some(0..1)
    );
    assert_eq!(
        resolve_target(
            &DiffOverviewTarget::Range(DiffLineRange::new(
                "scoped.txt",
                DiffSide::Modified,
                29,
                31
            )),
            &collapsed_input,
            0,
        ),
        Some(0..1)
    );
}
