use rstest::rstest;

use crate::rail::{Links, Role, Segment};

fn links(needs: &[&[usize]]) -> Links {
    Links::new(
        needs
            .iter()
            .map(|needs| needs.iter().map(|&need| (need, "x".to_owned())).collect())
            .collect(),
    )
}

fn export() -> Links {
    links(&[&[], &[0], &[0], &[1, 2], &[1, 2], &[3, 4], &[3, 4, 5], &[]])
}

const NEED: Option<Role> = Some(Role::Need);
const USER: Option<Role> = Some(Role::User);
const FOCUS: Option<Role> = Some(Role::Focus);

fn segment(above: Option<Role>, below: Option<Role>, node: Option<Role>) -> Segment {
    Segment { above, below, node }
}

#[test]
fn users_mirror_the_needs() {
    let links = export();
    assert_eq!(links.users(0), [1, 2]);
    assert_eq!(links.users(3), [5, 6]);
    assert_eq!(links.users(6), [0usize; 0]);
    assert_eq!(links.needs(9), []);
    assert_eq!(links.users(9), [0usize; 0]);
}

#[rstest]
#[case::outside_above(0, segment(None, None, None))]
#[case::first_need(1, segment(None, NEED, NEED))]
#[case::second_need(2, segment(NEED, NEED, NEED))]
#[case::focus(3, segment(NEED, USER, FOCUS))]
#[case::passed_by(4, segment(USER, USER, None))]
#[case::first_user(5, segment(USER, USER, USER))]
#[case::last_user(6, segment(USER, None, USER))]
#[case::outside_below(7, segment(None, None, None))]
fn one_line_joins_the_focus_with_its_needs_and_users(#[case] at: usize, #[case] expected: Segment) {
    assert_eq!(export().header(3, at), expected);
}

#[rstest]
#[case::first(0, 0, segment(None, USER, FOCUS))]
#[case::last(6, 6, segment(NEED, None, FOCUS))]
#[case::alone(7, 7, segment(None, None, None))]
#[case::alone_leaves_the_rest(7, 3, segment(None, None, None))]
#[case::past_the_blocks(9, 9, segment(None, None, None))]
fn the_line_ends_at_the_focus_without_needs_or_users(
    #[case] focus: usize,
    #[case] at: usize,
    #[case] expected: Segment,
) {
    assert_eq!(export().header(focus, at), expected);
}

#[test]
fn every_line_continues_into_the_next_block() {
    let links = export();
    for focus in 0..8 {
        for at in 0..7 {
            assert_eq!(
                links.header(focus, at).below,
                links.header(focus, at + 1).above
            );
        }
        assert_eq!(links.header(focus, 0).above, None);
        assert_eq!(links.header(focus, 7).below, None);
    }
}

#[test]
fn needs_are_sorted_unique_and_only_point_back() {
    let links = links(&[&[0, 1], &[2, 0, 0], &[1, 0, 7]]);
    let of = |at: usize| -> Vec<usize> { links.needs(at).iter().map(|(need, _)| *need).collect() };
    assert_eq!(of(0), [0usize; 0]);
    assert_eq!(of(1), [0]);
    assert_eq!(of(2), [0, 1]);
    assert!(!links.is_empty());
    assert!(Links::default().is_empty());
    assert!(Links::new(vec![Vec::new(); 3]).is_empty());
}
