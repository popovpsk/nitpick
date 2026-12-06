use super::{
    DiffAnnotation, DiffAnnotations, DiffDecoration, DiffDecorations, DiffGutterMarker,
    DiffGutterMarkers, DiffLinePosition, DiffLineRange, DiffSide, DiffSpanHighlight,
    DiffSpanHighlights,
};

fn position(side: DiffSide, line: usize) -> DiffLinePosition {
    DiffLinePosition::new("file.txt", side, line)
}

#[test]
fn decorations_cover_their_range_and_the_last_supplied_wins() {
    let red = gpui::red();
    let blue = gpui::blue();
    let decorations = DiffDecorations::new([
        DiffDecoration::new(DiffLineRange::new("file.txt", DiffSide::Modified, 2, 4))
            .with_background(red),
        DiffDecoration::new(DiffLineRange::new("file.txt", DiffSide::Modified, 4, 4))
            .with_background(blue),
        DiffDecoration::new(
            DiffLineRange::new("cross.txt", DiffSide::Original, 8, 3)
                .with_end_side(DiffSide::Modified),
        ),
    ]);
    let background_in = |path: &str, side, line| {
        decorations
            .at(path, side, line)
            .map(DiffDecoration::background)
    };
    let background = |side, line| background_in("file.txt", side, line);
    assert_eq!(background(DiffSide::Modified, 1), None);
    assert_eq!(background(DiffSide::Modified, 2), Some(Some(red)));
    assert_eq!(background(DiffSide::Modified, 4), Some(Some(blue)));
    assert_eq!(background(DiffSide::Modified, 5), None);
    assert_eq!(
        decorations
            .at_position(&DiffLinePosition::new("file.txt", DiffSide::Modified, 3))
            .map(DiffDecoration::background),
        Some(Some(red))
    );
    assert_eq!(background_in("cross.txt", DiffSide::Original, 7), None);
    assert_eq!(
        background_in("cross.txt", DiffSide::Original, 9),
        Some(None)
    );
    assert_eq!(
        background_in("cross.txt", DiffSide::Modified, 3),
        Some(None)
    );
    assert_eq!(background_in("cross.txt", DiffSide::Modified, 4), None);
    assert!(decorations.at("other.txt", DiffSide::Modified, 2).is_none());
}

#[test]
fn decorations_handle_nested_unsorted_and_reversed_ranges() {
    let red = gpui::red();
    let green = gpui::green();
    let blue = gpui::blue();
    let decorations: DiffDecorations = [
        DiffDecoration::new(DiffLineRange::new("a.rs", DiffSide::Modified, 10, 12))
            .with_background(red),
        DiffDecoration::new(DiffLineRange::new("a.rs", DiffSide::Modified, 2, 8))
            .with_background(red),
        DiffDecoration::new(DiffLineRange::new("a.rs", DiffSide::Modified, 6, 4))
            .with_background(green),
        DiffDecoration::new(DiffLineRange::new("a.rs", DiffSide::Modified, 5, 5))
            .with_background(blue),
    ]
    .into_iter()
    .collect();

    assert_eq!(decorations.len(), 4);
    assert!(!decorations.is_empty());
    let bg = |line| {
        decorations
            .at("a.rs", DiffSide::Modified, line)
            .and_then(DiffDecoration::background)
    };
    assert_eq!(bg(1), None);
    assert_eq!(bg(2), Some(red));
    assert_eq!(bg(3), Some(red));
    assert_eq!(bg(4), Some(green));
    assert_eq!(bg(5), Some(blue));
    assert_eq!(bg(6), Some(green));
    assert_eq!(bg(7), Some(red));
    assert_eq!(bg(8), Some(red));
    assert_eq!(bg(9), None);
    assert_eq!(bg(10), Some(red));
    assert_eq!(bg(12), Some(red));
    assert_eq!(bg(13), None);
}

#[test]
fn span_highlights_group_by_line_in_supplied_order() {
    let highlights = DiffSpanHighlights::new([
        DiffSpanHighlight::new(position(DiffSide::Modified, 2), 4..8).with_background(gpui::red()),
        DiffSpanHighlight::new(position(DiffSide::Modified, 2), 12..15),
        DiffSpanHighlight::new(position(DiffSide::Original, 2), 0..3),
    ]);
    assert_eq!(highlights.len(), 3);
    let line = highlights
        .at(&position(DiffSide::Modified, 2))
        .expect("two spans on the line");
    assert_eq!(line.len(), 2);
    assert_eq!(line[0].span(), 4..8);
    assert_eq!(line[0].background(), Some(gpui::red()));
    assert_eq!(line[1].span(), 12..15);
    assert_eq!(line[1].background(), None);
    assert_eq!(
        highlights
            .at(&position(DiffSide::Original, 2))
            .map(<[_]>::len),
        Some(1)
    );
    assert!(highlights.at(&position(DiffSide::Original, 3)).is_none());
}

#[test]
fn annotations_markers_and_container_identity_are_indexed_in_rc() {
    let a = DiffAnnotations::from_iter([
        DiffAnnotation::file("file-note", "file.txt"),
        DiffAnnotation::line("line-note", position(DiffSide::Modified, 5)),
    ]);
    let b = a.clone();
    assert!(a.ptr_eq(&b));
    assert_eq!(a.len(), 2);
    assert!(!a.is_empty());
    assert_eq!(a.at_file("file.txt").count(), 1);
    assert_eq!(a.at_line(&position(DiffSide::Modified, 5)).count(), 1);
    assert!(DiffAnnotations::default().is_empty());

    let markers = DiffGutterMarkers::from_iter([
        DiffGutterMarker::new("first", position(DiffSide::Modified, 2)).with_label("Open"),
        DiffGutterMarker::new("second", position(DiffSide::Modified, 2)),
    ]);
    assert_eq!(markers.len(), 1);
    assert_eq!(
        markers
            .at(&position(DiffSide::Modified, 2))
            .unwrap()
            .label()
            .as_ref(),
        "Open"
    );
    assert!(markers.ptr_eq(&markers.clone()));
    assert!(DiffDecorations::default().ptr_eq(&DiffDecorations::default()));
    assert!(DiffSpanHighlights::default().is_empty());
    assert!(DiffGutterMarkers::default().is_empty());
}
