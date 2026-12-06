use rstest::rstest;

use crate::feed::{CollapseAnchor, FeedFocus, FeedItem, FeedViewport, HeaderRect, StickyHeader};

fn items(collapsed: &[bool]) -> Vec<FeedItem> {
    collapsed
        .iter()
        .enumerate()
        .map(|(ix, &collapsed)| FeedItem {
            file: ix,
            collapsed,
        })
        .collect()
}

fn header(index: usize, top: f32) -> HeaderRect {
    HeaderRect {
        index,
        top,
        bottom: top + 32.0,
    }
}

#[rstest]
#[case::tall_viewport(1000.0, 64.0)]
#[case::medium_viewport(500.0, 50.0)]
#[case::short_viewport(200.0, 40.0)]
#[case::zero_viewport(0.0, 0.0)]
fn reading_line_scales_and_clamps(#[case] height: f32, #[case] expected: f32) {
    assert!((FeedViewport { height }.reading_line() - expected).abs() < 0.01);
}

#[test]
fn top_file_stays_active_until_it_actually_scrolls_past_top() {
    let mut focus = FeedFocus::new();
    let list = items(&[false; 10]);
    let vp = FeedViewport { height: 800.0 };
    assert_eq!(focus.sync_frame(&list, &[header(8, 760.0)], vp), Some(7));
    assert_eq!(focus.sync_frame(&list, &[header(8, 400.0)], vp), Some(7));
    assert_eq!(focus.sync_frame(&list, &[header(8, 120.0)], vp), Some(7));
    assert_eq!(focus.sync_frame(&list, &[header(8, 40.0)], vp), Some(8));
}

#[test]
fn reconstructs_preceding_tall_file_above_viewport() {
    let mut focus = FeedFocus::new();
    let list = items(&[false, false]);
    let vp = FeedViewport { height: 600.0 };
    assert_eq!(focus.sync_frame(&list, &[header(1, 350.0)], vp), Some(0));
    assert_eq!(focus.sync_frame(&list, &[header(1, 30.0)], vp), Some(1));
}

#[test]
fn skips_collapsed_files_while_scrolling() {
    let mut focus = FeedFocus::new();
    let list = items(&[true, true, false, true]);
    let vp = FeedViewport { height: 600.0 };
    let headers = [
        header(0, 0.0),
        header(1, 32.0),
        header(2, 64.0),
        header(3, 300.0),
    ];
    assert_eq!(focus.sync_frame(&list, &headers, vp), Some(2));
}

#[test]
fn falls_back_to_collapsed_when_everything_visible_is_collapsed() {
    let mut focus = FeedFocus::new();
    let list = items(&[true, true, true]);
    let vp = FeedViewport { height: 600.0 };
    let headers = [header(0, 0.0), header(1, 60.0), header(2, 220.0)];
    assert_eq!(focus.sync_frame(&list, &headers, vp), Some(1));
}

#[test]
fn hysteresis_prevents_flicker_near_boundary() {
    let mut focus = FeedFocus::new();
    let list = items(&[false, false]);
    let vp = FeedViewport { height: 600.0 };
    assert_eq!(
        focus.sync_frame(&list, &[header(0, 0.0), header(1, 120.0)], vp),
        Some(0)
    );
    assert_eq!(focus.sync_frame(&list, &[header(1, 55.0)], vp), Some(0));
    assert_eq!(focus.sync_frame(&list, &[header(1, 35.0)], vp), Some(1));
}

#[test]
fn jump_target_holds_clamped_bottom_file_and_releases_on_scroll() {
    let mut focus = FeedFocus::new();
    let list = items(&[false, false, false]);
    let vp = FeedViewport { height: 800.0 };
    focus.pin(2);
    assert_eq!(
        focus.sync_frame(
            &list,
            &[header(0, 0.0), header(1, 180.0), header(2, 360.0)],
            vp
        ),
        Some(2)
    );
    assert!(focus.is_pinned());

    assert_eq!(
        focus.sync_frame(
            &list,
            &[header(0, 10.0), header(1, 190.0), header(2, 370.0)],
            vp
        ),
        Some(2)
    );
    assert!(focus.is_pinned());

    assert_eq!(
        focus.sync_frame(
            &list,
            &[header(0, 35.0), header(1, 215.0), header(2, 395.0)],
            vp
        ),
        Some(0)
    );
    assert!(!focus.is_pinned());
}

#[test]
fn jump_target_hands_off_immediately_when_target_reaches_top() {
    let mut focus = FeedFocus::new();
    let list = items(&[false, false, false]);
    let vp = FeedViewport { height: 800.0 };
    focus.pin(1);
    assert_eq!(
        focus.sync_frame(&list, &[header(1, 0.0), header(2, 240.0)], vp),
        Some(1)
    );
    assert!(!focus.is_pinned());
}

#[test]
fn zero_headers_keeps_active_and_accepts_line_hover() {
    let mut focus = FeedFocus::new();
    let list = items(&[false, false, false]);
    let vp = FeedViewport { height: 600.0 };
    assert_eq!(focus.sync_frame(&list, &[header(1, 10.0)], vp), Some(1));
    assert_eq!(focus.sync_frame(&list, &[], vp), Some(1));
    assert_eq!(focus.note_line_hover(2, &list), Some(2));
    assert_eq!(focus.active(), Some(2));
}

#[rstest]
#[case::visible_adjacent(Some(header(1, 80.0)), 1, Some(2), CollapseAnchor::KeepPosition)]
#[case::near_bottom_adjacent(
    Some(header(1, 560.0)),
    1,
    Some(2),
    CollapseAnchor::AnchorCollapsedHeader(1)
)]
#[case::scrolled_past_adjacent(None, 1, Some(2), CollapseAnchor::AnchorCollapsedHeader(1))]
#[case::non_adjacent_offscreen(Some(header(1, 80.0)), 1, Some(4), CollapseAnchor::ScrollToFile(4))]
#[case::wrapping_above(Some(header(2, 80.0)), 2, Some(0), CollapseAnchor::ScrollToFile(0))]
#[case::last_file_scrolled_past(None, 2, None, CollapseAnchor::AnchorCollapsedHeader(2))]
#[case::last_file_visible(Some(header(2, 80.0)), 2, None, CollapseAnchor::KeepPosition)]
fn collapse_anchor_decisions(
    #[case] measured: Option<HeaderRect>,
    #[case] collapsed: usize,
    #[case] next: Option<usize>,
    #[case] expected: CollapseAnchor,
) {
    let mut focus = FeedFocus::new();
    let list = items(&[false, false, false, false, false]);
    let vp = FeedViewport { height: 600.0 };
    let headers: Vec<HeaderRect> = measured.into_iter().collect();
    focus.sync_frame(&list, &headers, vp);
    assert_eq!(focus.plan_collapse(collapsed, next, vp), expected);
}

#[test]
fn scrollbar_drag_releases_pin_once_pinned_file_leaves_viewport() {
    let mut focus = FeedFocus::new();
    let list = items(&[false, false, false, false]);
    let vp = FeedViewport { height: 600.0 };
    focus.pin(3);
    assert_eq!(
        focus.sync_frame(&list, &[header(0, 0.0), header(1, 200.0)], vp),
        Some(3)
    );
    assert!(focus.is_pinned());
    assert_eq!(focus.sync_frame(&list, &[header(3, 140.0)], vp), Some(3));
    assert!(focus.is_pinned());
    assert_eq!(
        focus.sync_frame(&list, &[header(0, 0.0), header(1, 240.0)], vp),
        Some(0)
    );
    assert!(!focus.is_pinned());
}

#[test]
fn sticky_header_pins_active_and_pushes_up_cleanly() {
    let mut focus = FeedFocus::new();
    let list = items(&[false, false, false]);
    let vp = FeedViewport { height: 600.0 };
    let h = 30.0;

    focus.sync_frame(&list, &[header(0, 0.0), header(1, 200.0)], vp);
    assert_eq!(focus.sticky_header(&list, h), None);

    focus.sync_frame(&list, &[header(0, 12.0)], vp);
    assert_eq!(focus.sticky_header(&list, h), None);

    focus.sync_frame(&list, &[header(0, -10.0), header(1, 180.0)], vp);
    assert_eq!(
        focus.sticky_header(&list, h),
        Some(StickyHeader { index: 0, top: 0.0 })
    );

    focus.sync_frame(&list, &[header(1, 120.0)], vp);
    assert_eq!(
        focus.sticky_header(&list, h),
        Some(StickyHeader { index: 0, top: 0.0 })
    );

    focus.sync_frame(&list, &[header(1, 18.0)], vp);
    assert_eq!(
        focus.sticky_header(&list, h),
        Some(StickyHeader {
            index: 0,
            top: -12.0
        })
    );

    focus.sync_frame(&list, &[header(1, 0.0), header(2, 240.0)], vp);
    assert_eq!(focus.sticky_header(&list, h), None);

    focus.sync_frame(&list, &[header(1, -10.0)], vp);
    focus.sync_frame(&list, &[], vp);
    assert_eq!(
        focus.sticky_header(&list, h),
        Some(StickyHeader { index: 1, top: 0.0 })
    );

    focus.sync_frame(&list, &[header(1, -6.0), header(2, 20.0)], vp);
    assert_eq!(
        focus.sticky_header(&list, h),
        Some(StickyHeader {
            index: 1,
            top: -10.0
        })
    );

    focus.sync_frame(&list, &[], vp);
    assert_eq!(
        focus.sticky_header(&list, h),
        Some(StickyHeader { index: 2, top: 0.0 })
    );

    let mixed = items(&[true, false, true]);
    focus.sync_frame(&mixed, &[header(0, -10.0), header(1, 20.0)], vp);
    assert_eq!(focus.sticky_header(&mixed, h), None);
    focus.sync_frame(&mixed, &[header(1, 16.0)], vp);
    assert_eq!(focus.sticky_header(&mixed, h), None);
    focus.sync_frame(&mixed, &[header(2, 16.0)], vp);
    assert_eq!(
        focus.sticky_header(&mixed, h),
        Some(StickyHeader {
            index: 1,
            top: -14.0
        })
    );
}

#[test]
fn empty_header_jump_releases_so_hover_can_recover_active_file() {
    let mut focus = FeedFocus::new();
    let list = items(&[false, false, false]);
    let vp = FeedViewport { height: 600.0 };

    focus.pin(1);
    assert_eq!(focus.sync_frame(&list, &[], vp), Some(1));
    assert!(focus.is_pinned());
    assert_eq!(focus.sync_frame(&list, &[], vp), Some(1));
    assert!(!focus.is_pinned());
    assert_eq!(focus.note_line_hover(2, &list), Some(2));
}

#[test]
fn fast_scroll_into_empty_viewport_advances_and_retreats_active_file() {
    let mut focus = FeedFocus::new();
    let list = items(&[false, false, false]);
    let vp = FeedViewport { height: 600.0 };

    assert_eq!(focus.sync_frame(&list, &[header(1, 500.0)], vp), Some(0));
    focus.note_user_scroll(48.0);
    assert_eq!(focus.sync_frame(&list, &[], vp), Some(1));
    assert_eq!(
        focus.sticky_header(&list, 30.0),
        Some(StickyHeader { index: 1, top: 0.0 })
    );
    assert_eq!(focus.sync_frame(&list, &[], vp), Some(1));

    assert_eq!(
        focus.sync_frame(&list, &[header(1, 200.0), header(2, 500.0)], vp),
        Some(0)
    );
    focus.note_user_scroll(48.0);
    assert_eq!(focus.sync_frame(&list, &[], vp), Some(2));

    assert_eq!(focus.sync_frame(&list, &[header(2, 50.0)], vp), Some(2));
    focus.note_user_scroll(-48.0);
    assert_eq!(focus.sync_frame(&list, &[], vp), Some(1));
}

#[test]
fn viewport_resize_and_layout_suppression_preserve_pinned_jump_target() {
    let mut focus = FeedFocus::new();
    let list = items(&[false, false, false]);
    focus.pin(2);
    assert_eq!(
        focus.sync_frame(
            &list,
            &[header(0, 0.0), header(1, 200.0), header(2, 420.0)],
            FeedViewport { height: 800.0 },
        ),
        Some(2)
    );
    assert!(focus.is_pinned());

    assert_eq!(
        focus.sync_frame(
            &list,
            &[header(0, 0.0), header(1, 250.0), header(2, 500.0)],
            FeedViewport { height: 700.0 },
        ),
        Some(2)
    );
    assert!(focus.is_pinned());
    assert_eq!(focus.last_frame_delta(), 0.0);

    focus.suppress_next_scroll();
    assert_eq!(
        focus.sync_frame(
            &list,
            &[header(0, 0.0), header(1, 180.0), header(2, 360.0)],
            FeedViewport { height: 700.0 },
        ),
        Some(2)
    );
    assert!(focus.is_pinned());
    assert_eq!(focus.last_frame_delta(), 0.0);
}
