use std::collections::{HashMap, HashSet};

use chrono::FixedOffset;
use gpui::SharedString;
use review_core::overview::Depth;
use rstest::rstest;
use ui_components::diff::{
    DiffDecoration, DiffLinePosition, DiffLineRange, DiffOverviewLane, DiffOverviewMarker,
    DiffOverviewTarget, DiffSide,
};

use super::comments::{format_thread_for_copy, moved_hint_label, opens_in_browser};
use super::find_bar::{FindHitStyle, push_lines};
use super::image_preview::first_frame_png;
use super::overview::{
    PriorCollapse, SectionCollapseInput, SectionKey, initial_collapsed, normalized_title,
};
use super::pending::{DraftView, Drafts};
use super::scope::ViewedState;
use super::{
    ComposerTarget, DiscussionView, NoteView, OverviewColors, OverviewContext, OverviewFile,
    build_overview_markers, build_overview_markers_scoped, nearest_unviewed, note_time,
};

#[rstest]
#[case::gitlab_utc("2024-05-01T10:20:30.123Z", "2024-05-01 13:20")]
#[case::github_utc("2024-05-01T23:50:00Z", "2024-05-02 02:50")]
#[case::server_offset("2024-05-01T10:20:30+02:00", "2024-05-01 11:20")]
#[case::unparsable("2024-05-01T10:20", "2024-05-01 10:20")]
fn comment_times_show_in_the_local_zone(#[case] created: &str, #[case] shown: &str) {
    let moscow = FixedOffset::east_opt(3 * 3600).unwrap();
    assert_eq!(note_time(created, &moscow), shown);
}

#[rstest]
#[case::below_first(&[false, true, false, false, false], Some(4))]
#[case::nearest_above(&[false, true, false, true, true], Some(2))]
#[case::none_left(&[true, true, true, true, true], None)]
fn advancing_prefers_below_then_the_nearest_above(
    #[case] viewed: &[bool],
    #[case] expected: Option<usize>,
) {
    let order = [0, 1, 2, 3, 4];
    assert_eq!(nearest_unviewed(&order[4..], &order[..3], viewed), expected);
}

#[rstest]
#[case::https("https://gitlab.example.com/a", true)]
#[case::http_upper("HTTP://example.com", true)]
#[case::mail("mailto:a@example.com", true)]
#[case::file("file:///Applications/Calculator.app", false)]
#[case::unc("file://\\\\host\\share\\x.exe", false)]
#[case::custom("vscode://file/etc/passwd", false)]
#[case::relative("/uploads/a.png", false)]
#[case::javascript("javascript:alert(1)", false)]
fn only_web_links_open(#[case] url: &str, #[case] opens: bool) {
    assert_eq!(opens_in_browser(url), opens);
}

#[test]
fn an_animated_gif_previews_as_its_first_frame() {
    use image::codecs::gif::GifEncoder;
    use image::{Delay, Frame, ImageFormat, Rgba, RgbaImage};
    let mut gif = Vec::new();
    {
        let mut encoder = GifEncoder::new(&mut gif);
        for shade in [10u8, 200] {
            let frame = RgbaImage::from_pixel(4, 3, Rgba([shade, shade, shade, 255]));
            encoder
                .encode_frame(Frame::from_parts(
                    frame,
                    0,
                    0,
                    Delay::from_numer_denom_ms(10, 1),
                ))
                .unwrap();
        }
    }
    let png = first_frame_png(&gif).unwrap();
    assert_eq!(image::guess_format(&png).unwrap(), ImageFormat::Png);
    let frame = image::load_from_memory(&png).unwrap().into_rgba8();
    assert_eq!(frame.dimensions(), (4, 3));
    assert_eq!(frame.get_pixel(0, 0)[0], 10);
}

#[test]
fn initial_collapsed_folds_completed_blocks_only_when_auto_fold_is_on() {
    let sections = vec![
        SectionCollapseInput {
            key: SectionKey::Block(0),
            depth: Some(Depth::Careful),
            title: Some("Auth".into()),
            complete: true,
        },
        SectionCollapseInput {
            key: SectionKey::Block(1),
            depth: Some(Depth::Skim),
            title: Some("Tests".into()),
            complete: false,
        },
        SectionCollapseInput {
            key: SectionKey::Block(2),
            depth: Some(Depth::Glance),
            title: Some("Renames".into()),
            complete: false,
        },
        SectionCollapseInput {
            key: SectionKey::Deleted,
            depth: None,
            title: None,
            complete: false,
        },
        SectionCollapseInput {
            key: SectionKey::Rest,
            depth: None,
            title: None,
            complete: true,
        },
    ];
    let (with_auto, auto_set) = initial_collapsed(&sections, None, true);
    assert_eq!(
        with_auto,
        HashSet::from([
            SectionKey::Block(0),
            SectionKey::Block(2),
            SectionKey::Deleted,
            SectionKey::Rest,
        ])
    );
    assert_eq!(
        auto_set,
        HashSet::from([SectionKey::Block(0), SectionKey::Rest])
    );
    let (without_auto, auto_off) = initial_collapsed(&sections, None, false);
    assert_eq!(
        without_auto,
        HashSet::from([SectionKey::Block(2), SectionKey::Deleted])
    );
    assert!(auto_off.is_empty());
}

#[test]
fn initial_collapsed_preserves_prior_state_and_wakes_up_modified_completed_blocks() {
    let prior = PriorCollapse {
        known_titles: HashSet::from([
            normalized_title(Some("Auth")).unwrap(),
            normalized_title(Some("Cache")).unwrap(),
            normalized_title(Some("Renames")).unwrap(),
        ]),
        collapsed_titles: HashSet::from([
            normalized_title(Some("Auth")).unwrap(),
            normalized_title(Some("Cache")).unwrap(),
        ]),
        completed_titles: HashSet::from([normalized_title(Some("Auth")).unwrap()]),
        deleted_collapsed: false,
        rest_collapsed: true,
        rest_completed: true,
    };
    let sections = vec![
        SectionCollapseInput {
            key: SectionKey::Block(0),
            depth: Some(Depth::Careful),
            title: Some(" auth ".into()),
            complete: false,
        },
        SectionCollapseInput {
            key: SectionKey::Block(1),
            depth: Some(Depth::Careful),
            title: Some("Cache".into()),
            complete: false,
        },
        SectionCollapseInput {
            key: SectionKey::Block(2),
            depth: Some(Depth::Glance),
            title: Some("Renames".into()),
            complete: false,
        },
        SectionCollapseInput {
            key: SectionKey::Block(3),
            depth: Some(Depth::Careful),
            title: None,
            complete: false,
        },
        SectionCollapseInput {
            key: SectionKey::Deleted,
            depth: None,
            title: None,
            complete: true,
        },
        SectionCollapseInput {
            key: SectionKey::Rest,
            depth: None,
            title: None,
            complete: false,
        },
    ];
    let (collapsed, auto_set) = initial_collapsed(&sections, Some(&prior), true);
    assert_eq!(
        collapsed,
        HashSet::from([SectionKey::Block(1), SectionKey::Deleted])
    );
    assert_eq!(auto_set, HashSet::from([SectionKey::Deleted]));

    let manual_rest = PriorCollapse {
        rest_collapsed: true,
        rest_completed: false,
        ..PriorCollapse::default()
    };
    let (rest_kept, _) = initial_collapsed(
        &[SectionCollapseInput {
            key: SectionKey::Rest,
            depth: None,
            title: None,
            complete: false,
        }],
        Some(&manual_rest),
        true,
    );
    assert_eq!(rest_kept, HashSet::from([SectionKey::Rest]));
}

fn sample_note(author: &str, username: &str, created_at: &str, body: &str) -> NoteView {
    NoteView {
        id: 1,
        author: author.to_owned().into(),
        username: username.to_owned().into(),
        created_at: created_at.to_owned().into(),
        avatar: None,
        initials: "A".into(),
        tint: 0,
        long: false,
        own: false,
        meta: String::new().into(),
        body: body.to_owned().into(),
    }
}

fn sample_discussion(
    position: Option<forge::Position>,
    resolved: bool,
    notes: Vec<NoteView>,
) -> DiscussionView {
    DiscussionView {
        id: "d1".into(),
        notes,
        can_reply: true,
        resolve_id: None,
        resolved,
        position,
        location: None,
        preview: String::new().into(),
        replies: None,
        created: 0,
        active: 0,
    }
}

#[rstest]
#[case::new_line_current_head(
    Some(forge::Position {
        head_sha: Some("abc12345".into()),
        new_path: Some("src/auth/token.rs".into()),
        new_line: Some(42),
        ..Default::default()
    }),
    false,
    Some("!123"),
    Some("abc12345"),
    "File: `src/auth/token.rs:42`\nCommit: `abc12345`\nReview: !123 (open)\n\nAlice (@alice) · 2026-12-01T10:00:00Z:\nCheck issuer claim."
)]
#[case::context_line_with_different_old_line(
    Some(forge::Position {
        head_sha: Some("abc12345".into()),
        old_path: Some("src/auth/token.rs".into()),
        new_path: Some("src/auth/token.rs".into()),
        old_line: Some(38),
        new_line: Some(42),
        ..Default::default()
    }),
    false,
    Some("#7"),
    Some("abc12345"),
    "File: `src/auth/token.rs:42` (old line 38)\nCommit: `abc12345`\nReview: #7 (open)\n\nAlice (@alice) · 2026-12-01T10:00:00Z:\nCheck issuer claim."
)]
#[case::removed_line_outdated_commit_on_rename(
    Some(forge::Position {
        head_sha: Some("1111aaaa".into()),
        old_path: Some("src/old_session.rs".into()),
        new_path: Some("src/session.rs".into()),
        old_line: Some(18),
        new_line: None,
        ..Default::default()
    }),
    true,
    Some("!9"),
    Some("2222bbbb"),
    "File: `src/old_session.rs:18` (old)\nCommit: `1111aaaa` (outdated; current head `2222bbbb`)\nReview: !9 (resolved)\n\nAlice (@alice) · 2026-12-01T10:00:00Z:\nCheck issuer claim."
)]
#[case::general_thread_falls_back_to_current_head(
    None,
    false,
    Some("!5"),
    Some("deadbeef"),
    "Commit: `deadbeef`\nReview: !5 (open)\n\nAlice (@alice) · 2026-12-01T10:00:00Z:\nCheck issuer claim."
)]
fn format_thread_for_copy_includes_location_commit_and_notes(
    #[case] position: Option<forge::Position>,
    #[case] resolved: bool,
    #[case] request_ref: Option<&str>,
    #[case] current_head: Option<&str>,
    #[case] expected: &str,
) {
    let discussion = sample_discussion(
        position,
        resolved,
        vec![sample_note(
            "Alice",
            "alice",
            "2026-12-01T10:00:00Z",
            "Check issuer claim.\n",
        )],
    );
    assert_eq!(
        format_thread_for_copy(&discussion, request_ref, current_head),
        expected
    );
}

#[test]
fn format_thread_for_copy_includes_all_replies() {
    let discussion = sample_discussion(
        Some(forge::Position {
            head_sha: Some("abc".into()),
            new_path: Some("a.rs".into()),
            new_line: Some(10),
            ..Default::default()
        }),
        false,
        vec![
            sample_note("Alice", "alice", "2026-12-01T10:00:00Z", "First"),
            sample_note("Bob", "bob", "2026-12-01T10:05:00Z", "Second"),
        ],
    );
    assert_eq!(
        format_thread_for_copy(&discussion, None, Some("abc")),
        "File: `a.rs:10`\nCommit: `abc`\nStatus: open\n\nAlice (@alice) · 2026-12-01T10:00:00Z:\nFirst\n\nBob (@bob) · 2026-12-01T10:05:00Z:\nSecond"
    );
}

#[rstest]
#[case::cross_file_to(true, false, "src/new.rs", 10, 20, "Moved to src/new.rs:10\u{2013}20")]
#[case::cross_file_from(false, false, "src/old.rs", 3, 9, "Moved from src/old.rs:3\u{2013}9")]
#[case::same_file_to(true, true, "src/lib.rs", 40, 52, "Moved to lines 40\u{2013}52")]
#[case::same_file_from(false, true, "src/lib.rs", 4, 16, "Moved from lines 4\u{2013}16")]
fn moved_hint_label_formats_cross_and_same_file_jumps(
    #[case] to_destination: bool,
    #[case] same_file: bool,
    #[case] target_path: &str,
    #[case] start: u32,
    #[case] end: u32,
    #[case] expected: &str,
) {
    assert_eq!(
        moved_hint_label(
            to_destination,
            same_file,
            target_path,
            start,
            end,
            ui_resources::i18n::Lang::En.strings(),
        ),
        expected
    );
}

fn overview_colors() -> OverviewColors {
    OverviewColors {
        divider: gpui::white().opacity(0.75),
        viewed_file: gpui::green().opacity(0.32),
        partial_file: gpui::blue().opacity(0.50),
        unviewed_file: gpui::black().opacity(0.18),
        failed_outbox: gpui::red(),
        open_composer: gpui::blue(),
        pending_draft: gpui::yellow().opacity(0.90),
        unresolved_discussion: gpui::blue().opacity(0.85),
        resolved_discussion: gpui::white().opacity(0.35),
    }
}

fn discussion_with_id(
    id: &str,
    position: Option<forge::Position>,
    resolved: bool,
) -> DiscussionView {
    let mut discussion = sample_discussion(position, resolved, Vec::new());
    discussion.id = id.to_owned();
    discussion
}

#[test]
fn overview_markers_prioritize_find_outbox_composer_drafts_and_threads() {
    let path: SharedString = "src/lib.rs".into();
    let colors = overview_colors();
    let warning = gpui::yellow();

    let mut decorations: Vec<DiffDecoration> = Vec::new();
    let mut find_markers: Vec<DiffOverviewMarker> = Vec::new();
    push_lines(
        &mut decorations,
        &mut find_markers,
        &path,
        DiffSide::Modified,
        vec![8, 3, 4, 3, 5],
        FindHitStyle::regular(warning, true),
    );
    push_lines(
        &mut decorations,
        &mut find_markers,
        &path,
        DiffSide::Modified,
        vec![12],
        FindHitStyle::current(warning, true),
    );
    assert_eq!(decorations.len(), 3);
    assert_eq!(find_markers.len(), 5);
    assert_eq!(
        find_markers[0].target(),
        &DiffOverviewTarget::Line(DiffLinePosition::new(path.clone(), DiffSide::Modified, 3))
    );
    assert_eq!(
        find_markers[1].target(),
        &DiffOverviewTarget::Line(DiffLinePosition::new(path.clone(), DiffSide::Modified, 4))
    );
    assert_eq!(
        find_markers[2].target(),
        &DiffOverviewTarget::Line(DiffLinePosition::new(path.clone(), DiffSide::Modified, 5))
    );
    assert_eq!(
        find_markers[3].target(),
        &DiffOverviewTarget::Line(DiffLinePosition::new(path.clone(), DiffSide::Modified, 8))
    );
    assert_eq!(
        find_markers[4].target(),
        &DiffOverviewTarget::Line(DiffLinePosition::new(path.clone(), DiffSide::Modified, 12))
    );

    let discussions = vec![
        discussion_with_id(
            "open",
            Some(forge::Position {
                new_path: Some("src/lib.rs".into()),
                new_line: Some(15),
                ..Default::default()
            }),
            false,
        ),
        discussion_with_id(
            "done",
            Some(forge::Position {
                old_path: Some("src/lib.rs".into()),
                old_line: Some(20),
                ..Default::default()
            }),
            true,
        ),
    ];
    let mut by_file = HashMap::new();
    by_file.insert(path.clone(), vec![0, 1]);

    let draft_pos = DiffLinePosition::new(path.clone(), DiffSide::Modified, 25);
    let mut drafts_by_file = HashMap::new();
    drafts_by_file.insert(path.clone(), vec![0]);
    let drafts = Drafts {
        list: std::rc::Rc::new(vec![DraftView {
            id: "dr1".into(),
            body: "draft".into(),
            reply_to: None,
            placed: Some(draft_pos.clone()),
            path: Some(path.clone()),
            status: None,
            line_label: None,
            context: None,
            outdated: false,
        }]),
        by_file: drafts_by_file,
        ..Drafts::default()
    };

    let failed_pos = DiffLinePosition::new(path.clone(), DiffSide::Modified, 30);
    let sending_pos = DiffLinePosition::new(path.clone(), DiffSide::Modified, 31);
    let composer_pos = DiffLinePosition::new(path.clone(), DiffSide::Modified, 35);
    let failed_target = ComposerTarget::Line(failed_pos.clone());
    let sending_target = ComposerTarget::Line(sending_pos.clone());
    let composer_target = ComposerTarget::Line(composer_pos.clone());

    let ctx = OverviewContext {
        discussions: &discussions,
        by_file: &by_file,
        drafts: &drafts,
        composer: Some(&composer_target),
        find_markers: &find_markers,
        single_commit: false,
        colors: &colors,
    };
    let markers = build_overview_markers(
        &ctx,
        [OverviewFile {
            path: &path,
            viewed: None,
        }],
        [(&failed_target, true), (&sending_target, false)],
    );

    let active = markers
        .items()
        .iter()
        .find(|m| {
            m.target()
                == &DiffOverviewTarget::Line(DiffLinePosition::new(
                    path.clone(),
                    DiffSide::Modified,
                    12,
                ))
        })
        .unwrap();
    let failed = markers
        .items()
        .iter()
        .find(|m| m.target() == &DiffOverviewTarget::Line(failed_pos.clone()))
        .unwrap();
    let composer = markers
        .items()
        .iter()
        .find(|m| m.target() == &DiffOverviewTarget::Line(composer_pos.clone()))
        .unwrap();
    let draft = markers
        .items()
        .iter()
        .find(|m| m.target() == &DiffOverviewTarget::Line(draft_pos.clone()))
        .unwrap();
    let sending = markers
        .items()
        .iter()
        .find(|m| m.target() == &DiffOverviewTarget::Line(sending_pos.clone()))
        .unwrap();
    let regular = markers
        .items()
        .iter()
        .find(|m| {
            m.target()
                == &DiffOverviewTarget::Line(DiffLinePosition::new(
                    path.clone(),
                    DiffSide::Modified,
                    3,
                ))
        })
        .unwrap();
    let unresolved = markers
        .items()
        .iter()
        .find(|m| {
            m.target()
                == &DiffOverviewTarget::Line(DiffLinePosition::new(
                    path.clone(),
                    DiffSide::Modified,
                    15,
                ))
        })
        .unwrap();
    let resolved = markers
        .items()
        .iter()
        .find(|m| {
            m.target()
                == &DiffOverviewTarget::Line(DiffLinePosition::new(
                    path.clone(),
                    DiffSide::Original,
                    20,
                ))
        })
        .unwrap();

    assert_eq!(active.lane(), DiffOverviewLane::Wide);
    assert_eq!(active.color(), warning);
    assert_eq!(active.priority(), 100);
    assert_eq!(active.min_height(), 3.0);

    assert_eq!(failed.lane(), DiffOverviewLane::Foreground);
    assert_eq!(failed.color(), colors.failed_outbox);
    assert_eq!(failed.priority(), 90);
    assert_eq!(failed.min_height(), 3.0);

    assert_eq!(composer.lane(), DiffOverviewLane::Foreground);
    assert_eq!(composer.color(), colors.open_composer);
    assert_eq!(composer.priority(), 80);
    assert_eq!(composer.min_height(), 3.0);

    assert_eq!(draft.lane(), DiffOverviewLane::Foreground);
    assert_eq!(draft.color(), colors.pending_draft);
    assert_eq!(draft.priority(), 70);
    assert_eq!(draft.min_height(), 3.0);

    assert_eq!(sending.lane(), DiffOverviewLane::Foreground);
    assert_eq!(sending.color(), colors.pending_draft);
    assert_eq!(sending.priority(), 70);
    assert_eq!(sending.min_height(), 3.0);

    assert_eq!(regular.lane(), DiffOverviewLane::Foreground);
    assert_eq!(regular.color(), warning.opacity(0.75));
    assert_eq!(regular.priority(), 60);
    assert_eq!(regular.min_height(), 2.0);

    assert_eq!(unresolved.lane(), DiffOverviewLane::Foreground);
    assert_eq!(unresolved.color(), colors.unresolved_discussion);
    assert_eq!(unresolved.priority(), 50);
    assert_eq!(unresolved.min_height(), 3.0);

    assert_eq!(resolved.lane(), DiffOverviewLane::Foreground);
    assert_eq!(resolved.color(), colors.resolved_discussion);
    assert_eq!(resolved.priority(), 20);
    assert_eq!(resolved.min_height(), 2.0);

    assert!(active.priority() > failed.priority());
    assert!(failed.priority() > composer.priority());
    assert!(composer.priority() > draft.priority());
    assert_eq!(draft.priority(), sending.priority());
    assert!(sending.priority() > regular.priority());
    assert!(regular.priority() > unresolved.priority());
    assert!(unresolved.priority() > resolved.priority());
}

#[test]
fn overview_markers_resolve_replies_and_ignore_general_or_offscreen_targets() {
    let visible: SharedString = "a.rs".into();
    let hidden: SharedString = "other.rs".into();
    let colors = overview_colors();

    let discussions = vec![
        discussion_with_id(
            "d_vis",
            Some(forge::Position {
                new_path: Some("a.rs".into()),
                new_line: Some(10),
                ..Default::default()
            }),
            false,
        ),
        discussion_with_id(
            "d_hidden",
            Some(forge::Position {
                new_path: Some("other.rs".into()),
                new_line: Some(4),
                ..Default::default()
            }),
            false,
        ),
        discussion_with_id("d_general", None, false),
    ];
    let mut by_file = HashMap::new();
    by_file.insert(visible.clone(), vec![0]);
    by_file.insert(hidden.clone(), vec![1]);

    let mut replies = HashMap::new();
    replies.insert("d_vis".into(), vec![0]);
    replies.insert("d_hidden".into(), vec![1]);
    replies.insert("d_general".into(), vec![2]);
    let drafts = Drafts {
        replies,
        ..Drafts::default()
    };

    let failed_reply = ComposerTarget::Reply("d_vis".into());
    let sending_reply = ComposerTarget::Reply("d_vis".into());
    let hidden_reply = ComposerTarget::Reply("d_hidden".into());
    let hidden_line = ComposerTarget::Line(DiffLinePosition::new(hidden, DiffSide::Modified, 9));
    let general = ComposerTarget::General;
    let composer_reply = ComposerTarget::Reply("d_vis".into());

    let ctx = OverviewContext {
        discussions: &discussions,
        by_file: &by_file,
        drafts: &drafts,
        composer: Some(&composer_reply),
        find_markers: &[],
        single_commit: false,
        colors: &colors,
    };
    let markers = build_overview_markers(
        &ctx,
        [OverviewFile {
            path: &visible,
            viewed: None,
        }],
        [
            (&failed_reply, true),
            (&sending_reply, false),
            (&hidden_reply, true),
            (&hidden_line, true),
            (&general, true),
            (&general, false),
        ],
    );

    let expected_pos = DiffLinePosition::new(visible, DiffSide::Modified, 10);
    assert_eq!(markers.len(), 5);
    for marker in markers.items() {
        assert_eq!(
            marker.target(),
            &DiffOverviewTarget::Line(expected_pos.clone())
        );
    }
    let priorities: Vec<u8> = markers
        .items()
        .iter()
        .map(DiffOverviewMarker::priority)
        .collect();
    assert_eq!(priorities, vec![50, 70, 90, 70, 80]);

    let general_ctx = OverviewContext {
        discussions: &[],
        by_file: &HashMap::new(),
        drafts: &Drafts::default(),
        composer: Some(&ComposerTarget::General),
        find_markers: &[],
        single_commit: false,
        colors: &colors,
    };
    let empty_general =
        build_overview_markers(&general_ctx, [], [(&ComposerTarget::General, true)]);
    assert!(empty_general.is_empty());
}

#[test]
fn overview_markers_outside_the_scope_are_left_out_except_find_hits() {
    let path: SharedString = "src/lib.rs".into();
    let colors = overview_colors();
    let line = |line: usize| DiffLinePosition::new(path.clone(), DiffSide::Modified, line);
    let thread = |id: &str, line: u32| {
        discussion_with_id(
            id,
            Some(forge::Position {
                new_path: Some("src/lib.rs".into()),
                new_line: Some(line),
                ..Default::default()
            }),
            false,
        )
    };

    let mut decorations: Vec<DiffDecoration> = Vec::new();
    let mut find_markers: Vec<DiffOverviewMarker> = Vec::new();
    push_lines(
        &mut decorations,
        &mut find_markers,
        &path,
        DiffSide::Modified,
        vec![50],
        FindHitStyle::regular(gpui::yellow(), true),
    );

    let discussions = vec![thread("shown", 15), thread("hidden", 40)];
    let mut by_file = HashMap::new();
    by_file.insert(path.clone(), vec![0, 1]);
    let mut drafts_by_file = HashMap::new();
    drafts_by_file.insert(path.clone(), vec![0]);
    let drafts = Drafts {
        list: std::rc::Rc::new(vec![DraftView {
            id: "dr1".into(),
            body: "draft".into(),
            reply_to: None,
            placed: Some(line(41)),
            path: Some(path.clone()),
            status: None,
            line_label: None,
            context: None,
            outdated: false,
        }]),
        by_file: drafts_by_file,
        ..Drafts::default()
    };
    let failed = ComposerTarget::Line(line(42));
    let sending = ComposerTarget::Line(line(16));
    let hidden_reply = ComposerTarget::Reply("hidden".into());
    let composer = ComposerTarget::Line(line(43));

    let ctx = OverviewContext {
        discussions: &discussions,
        by_file: &by_file,
        drafts: &drafts,
        composer: Some(&composer),
        find_markers: &find_markers,
        single_commit: false,
        colors: &colors,
    };
    let markers = build_overview_markers_scoped(
        &ctx,
        [OverviewFile {
            path: &path,
            viewed: None,
        }],
        [(&failed, true), (&sending, false), (&hidden_reply, true)],
        |position| position.line() < 40,
    );

    let mut lines: Vec<usize> = markers
        .items()
        .iter()
        .filter_map(|marker| match marker.target() {
            DiffOverviewTarget::Line(position) => Some(position.line()),
            _ => None,
        })
        .collect();
    lines.sort_unstable();
    assert_eq!(lines, [15, 16, 50]);
}

#[test]
fn overview_markers_emit_all_files_dividers_and_viewed_states() {
    let a: SharedString = "a.rs".into();
    let b: SharedString = "b.rs".into();
    let c: SharedString = "c.rs".into();
    let colors = overview_colors();

    let ctx = OverviewContext {
        discussions: &[],
        by_file: &HashMap::new(),
        drafts: &Drafts::default(),
        composer: None,
        find_markers: &[],
        single_commit: false,
        colors: &colors,
    };
    let markers = build_overview_markers(
        &ctx,
        [
            OverviewFile {
                path: &a,
                viewed: Some(ViewedState::Viewed),
            },
            OverviewFile {
                path: &b,
                viewed: Some(ViewedState::Partial),
            },
            OverviewFile {
                path: &c,
                viewed: Some(ViewedState::Unviewed),
            },
        ],
        [],
    );

    assert_eq!(markers.len(), 5);

    assert_eq!(markers.items()[0].target(), &DiffOverviewTarget::File(a));
    assert_eq!(markers.items()[0].lane(), DiffOverviewLane::Background);
    assert_eq!(markers.items()[0].color(), colors.viewed_file);
    assert_eq!(markers.items()[0].priority(), 10);
    assert_eq!(markers.items()[0].min_height(), 1.0);

    assert_eq!(
        markers.items()[1].target(),
        &DiffOverviewTarget::FileHeader(b.clone())
    );
    assert_eq!(markers.items()[1].lane(), DiffOverviewLane::Divider);
    assert_eq!(markers.items()[1].color(), colors.divider);
    assert_eq!(markers.items()[1].priority(), 10);
    assert_eq!(markers.items()[1].min_height(), 1.0);

    assert_eq!(markers.items()[2].target(), &DiffOverviewTarget::File(b));
    assert_eq!(markers.items()[2].lane(), DiffOverviewLane::Background);
    assert_eq!(markers.items()[2].color(), colors.partial_file);

    assert_eq!(
        markers.items()[3].target(),
        &DiffOverviewTarget::FileHeader(c.clone())
    );
    assert_eq!(markers.items()[3].lane(), DiffOverviewLane::Divider);
    assert_eq!(markers.items()[3].color(), colors.divider);

    assert_eq!(markers.items()[4].target(), &DiffOverviewTarget::File(c));
    assert_eq!(markers.items()[4].lane(), DiffOverviewLane::Background);
    assert_eq!(markers.items()[4].color(), colors.unviewed_file);
}

#[test]
fn overview_markers_gate_outbox_and_composer_on_single_commit() {
    let path: SharedString = "src/lib.rs".into();
    let colors = overview_colors();
    let find_marker = DiffOverviewMarker::line(
        DiffLinePosition::new(path.clone(), DiffSide::Modified, 2),
        gpui::yellow(),
    )
    .with_lane(DiffOverviewLane::Wide)
    .with_priority(100)
    .with_min_height(3.0);

    let line_target =
        ComposerTarget::Line(DiffLinePosition::new(path.clone(), DiffSide::Modified, 7));
    let composer_target =
        ComposerTarget::Line(DiffLinePosition::new(path.clone(), DiffSide::Modified, 9));
    let ctx = OverviewContext {
        discussions: &[],
        by_file: &HashMap::new(),
        drafts: &Drafts::default(),
        composer: Some(&composer_target),
        find_markers: &[find_marker],
        single_commit: true,
        colors: &colors,
    };
    let markers = build_overview_markers(
        &ctx,
        [OverviewFile {
            path: &path,
            viewed: Some(ViewedState::Unviewed),
        }],
        [(&line_target, true), (&line_target, false)],
    );

    assert_eq!(markers.len(), 2);
    assert_eq!(
        markers.items()[0].target(),
        &DiffOverviewTarget::File(path.clone())
    );
    assert_eq!(
        markers.items()[1].target(),
        &DiffOverviewTarget::Line(DiffLinePosition::new(path, DiffSide::Modified, 2))
    );
}

#[test]
fn search_hits_are_tinted_more_weakly_in_dark_themes() {
    for style in [FindHitStyle::regular, FindHitStyle::current] {
        let [dark, light] = [true, false].map(|dark| style(gpui::yellow(), dark).decoration.a);
        assert!(dark < light);
    }
}

#[test]
fn find_push_lines_coalesces_decorations_but_emits_per_line_overview_markers() {
    let path: SharedString = "src/lib.rs".into();
    let warning = gpui::yellow();
    let mut decorations = Vec::new();
    let mut overview_markers = Vec::new();

    push_lines(
        &mut decorations,
        &mut overview_markers,
        &path,
        DiffSide::Modified,
        vec![10, 4, 5, 4, 6],
        FindHitStyle::regular(warning, true),
    );
    push_lines(
        &mut decorations,
        &mut overview_markers,
        &path,
        DiffSide::Original,
        vec![2, 1],
        FindHitStyle::current(warning, true),
    );

    let decoration_ranges: Vec<&DiffLineRange> =
        decorations.iter().map(DiffDecoration::range).collect();
    assert_eq!(
        decoration_ranges,
        vec![
            &DiffLineRange::new(path.clone(), DiffSide::Modified, 4, 6),
            &DiffLineRange::new(path.clone(), DiffSide::Modified, 10, 10),
            &DiffLineRange::new(path.clone(), DiffSide::Original, 1, 2),
        ]
    );

    let marker_targets: Vec<&DiffOverviewTarget> = overview_markers
        .iter()
        .map(DiffOverviewMarker::target)
        .collect();
    assert_eq!(
        marker_targets,
        vec![
            &DiffOverviewTarget::Line(DiffLinePosition::new(path.clone(), DiffSide::Modified, 4)),
            &DiffOverviewTarget::Line(DiffLinePosition::new(path.clone(), DiffSide::Modified, 5)),
            &DiffOverviewTarget::Line(DiffLinePosition::new(path.clone(), DiffSide::Modified, 6)),
            &DiffOverviewTarget::Line(DiffLinePosition::new(path.clone(), DiffSide::Modified, 10)),
            &DiffOverviewTarget::Line(DiffLinePosition::new(path.clone(), DiffSide::Original, 1)),
            &DiffOverviewTarget::Line(DiffLinePosition::new(path, DiffSide::Original, 2)),
        ]
    );
    assert_eq!(overview_markers[0].lane(), DiffOverviewLane::Foreground);
    assert_eq!(overview_markers[0].priority(), 60);
    assert_eq!(overview_markers[4].lane(), DiffOverviewLane::Wide);
    assert_eq!(overview_markers[4].priority(), 100);
}
