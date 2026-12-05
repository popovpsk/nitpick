use std::collections::HashSet;

use chrono::FixedOffset;
use review_core::overview::Depth;
use rstest::rstest;

use super::comments::{format_thread_for_copy, moved_hint_label, opens_in_browser};
use super::image_preview::first_frame_png;
use super::overview::{
    PriorCollapse, SectionCollapseInput, SectionKey, initial_collapsed, normalized_title,
};
use super::{DiscussionView, NoteView, nearest_unviewed, note_time};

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
