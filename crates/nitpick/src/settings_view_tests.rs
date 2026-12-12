use std::path::{Path, PathBuf};

use rstest::rstest;

use super::{fold_step_value, hidden_roots};

fn paths(list: &[&str]) -> Vec<PathBuf> {
    list.iter().map(PathBuf::from).collect()
}

#[test]
fn the_opener_comes_first_then_every_other_repository_once_by_name() {
    let roots = hidden_roots(
        Some(Path::new("/w/zeta")),
        &paths(&["/w/beta", "/w/zeta"]),
        paths(&["/w/Alpha", "/w/beta"]).into_iter(),
    );
    assert_eq!(roots, paths(&["/w/zeta", "/w/Alpha", "/w/beta"]));
    assert!(hidden_roots(None, &[], std::iter::empty()).is_empty());
}

#[rstest]
#[case::plain("35", Some(35))]
#[case::padded(" 7 ", Some(7))]
#[case::smallest("1", Some(1))]
#[case::largest("1000", Some(1000))]
#[case::zero("0", None)]
#[case::too_many("1001", None)]
#[case::empty("", None)]
#[case::not_a_number("ab", None)]
fn only_a_step_in_range_is_saved(#[case] typed: &str, #[case] saved: Option<u32>) {
    assert_eq!(fold_step_value(typed), saved);
}
