use std::collections::HashMap;

use gpui::SharedString;
use review_core::{ViewedStore, fingerprint, run_fingerprint};
use rstest::rstest;
use ui_components::diff::DiffScopeKind;

use super::scope::{
    MarkPlan, MarkedFile, ViewedState, build_file_scope, files_viewed, kept_keys, plan_marks,
    state_of, wanted_runs,
};

fn keys() -> Vec<String> {
    vec!["aa-0".to_owned(), "bb-0".to_owned(), "cc-0".to_owned()]
}

fn apply(store: &mut ViewedStore, plan: &MarkPlan) {
    for (path, mark) in &plan.remove {
        store.set_viewed(path, mark, false, 1);
    }
    for (path, mark) in &plan.add {
        store.set_viewed(path, mark, true, 1);
    }
}

fn state(store: &ViewedStore, fp: &str, keys: &[String]) -> (bool, Vec<bool>) {
    let (viewed, runs) = files_viewed([("f.rs", fp, keys)], store);
    (viewed[0], runs[0].clone())
}

fn plan(
    store: &ViewedStore,
    fp: &str,
    keys: &[String],
    runs_viewed: &[bool],
    runs: Option<&[usize]>,
    viewed: bool,
) -> MarkPlan {
    plan_marks(
        store,
        MarkedFile {
            path: "f.rs",
            fingerprint: fp,
            run_keys: keys,
            runs_viewed,
        },
        runs,
        viewed,
    )
}

#[test]
fn marking_a_block_marks_its_runs_and_the_last_one_completes_the_file() {
    let fp = fingerprint("o", "n");
    let keys = keys();
    let mut store = ViewedStore::new();
    let first = plan(&store, &fp, &keys, &[false; 3], Some(&[0, 1]), true);
    assert!(!first.complete);
    assert_eq!(
        first.add,
        vec![
            ("f.rs".to_owned(), run_fingerprint("aa-0")),
            ("f.rs".to_owned(), run_fingerprint("bb-0")),
        ]
    );
    apply(&mut store, &first);
    assert_eq!(state(&store, &fp, &keys), (false, vec![true, true, false]));
    let second = plan(&store, &fp, &keys, &[true, true, false], Some(&[2]), true);
    assert!(second.complete);
    assert!(second.add.contains(&("f.rs".to_owned(), fp.clone())));
    apply(&mut store, &second);
    assert_eq!(state(&store, &fp, &keys), (true, vec![true; 3]));
}

#[test]
fn unmarking_a_block_of_a_file_viewed_whole_keeps_the_other_runs() {
    let fp = fingerprint("o", "n");
    let keys = keys();
    let mut store = ViewedStore::from_marks([("f.rs", fp.as_str(), 1)]);
    let plan = plan(&store, &fp, &keys, &[true; 3], Some(&[1]), false);
    apply(&mut store, &plan);
    assert_eq!(state(&store, &fp, &keys), (false, vec![true, false, true]));
}

#[test]
fn unmarking_a_whole_file_drops_the_file_mark_and_every_run() {
    let fp = fingerprint("o", "n");
    let keys = keys();
    let mut store = ViewedStore::new();
    let marked = plan(&store, &fp, &keys, &[false; 3], None, true);
    apply(&mut store, &marked);
    assert_eq!(state(&store, &fp, &keys), (true, vec![true; 3]));
    let unmarked = plan(&store, &fp, &keys, &[true; 3], None, false);
    apply(&mut store, &unmarked);
    assert_eq!(state(&store, &fp, &keys), (false, vec![false; 3]));
}

#[test]
fn a_new_version_keeps_the_runs_it_did_not_change() {
    let old = fingerprint("o", "n1");
    let new = fingerprint("o", "n2");
    let mut store = ViewedStore::new();
    let before = keys();
    let marked = plan(&store, &old, &before, &[false; 3], None, true);
    apply(&mut store, &marked);
    let after = vec!["aa-0".to_owned(), "dd-0".to_owned(), "cc-0".to_owned()];
    assert_eq!(
        state(&store, &new, &after),
        (false, vec![true, false, true])
    );
}

#[test]
fn a_file_without_runs_is_viewed_by_its_file_mark() {
    let fp = fingerprint("o", "n");
    let mut store = ViewedStore::new();
    let plan = plan(&store, &fp, &[], &[], Some(&[0]), true);
    assert!(plan.complete);
    apply(&mut store, &plan);
    assert_eq!(state(&store, &fp, &[]), (true, vec![]));
}

#[rstest]
#[case::none(&[], ViewedState::Unviewed)]
#[case::unviewed(&[false, false], ViewedState::Unviewed)]
#[case::partial(&[true, false], ViewedState::Partial)]
#[case::viewed(&[true, true], ViewedState::Viewed)]
fn the_state_of_some_runs(#[case] marks: &[bool], #[case] expected: ViewedState) {
    assert_eq!(state_of(marks.iter().copied()), expected);
}

#[rstest]
#[case::nothing(4, None, None, None)]
#[case::block(4, Some(&[1, 2][..]), None, Some(vec![1, 2]))]
#[case::unviewed(4, None, Some(&[0, 3][..]), Some(vec![0, 3]))]
#[case::both(4, Some(&[1, 2][..]), Some(&[2, 3][..]), Some(vec![2]))]
#[case::both_empty(4, Some(&[1][..]), Some(&[3][..]), Some(vec![]))]
#[case::a_viewed_file_has_nothing_left(4, None, Some(&[][..]), Some(vec![]))]
#[case::every_run_is_the_whole_file(2, Some(&[0, 1][..]), None, None)]
#[case::no_runs(0, Some(&[0][..]), None, None)]
fn the_runs_shown_combine_the_block_and_the_unviewed_filter(
    #[case] count: usize,
    #[case] block: Option<&[usize]>,
    #[case] unviewed: Option<&[usize]>,
    #[case] expected: Option<Vec<usize>>,
) {
    assert_eq!(wanted_runs(count, block, unviewed), expected);
}

#[test]
fn a_part_unmarked_by_hand_keeps_only_its_own_runs() {
    let path = SharedString::from("f.rs");
    let keys = keys();
    let kept = |runs: Option<&[usize]>| kept_keys(&path, "fp", &keys, runs);
    assert_eq!(
        kept(Some(&[0, 2])),
        vec![
            (path.clone(), run_fingerprint("aa-0")),
            (path.clone(), run_fingerprint("cc-0")),
        ]
    );
    assert_eq!(kept(None).len(), 3);
    assert!(
        !kept(Some(&[1]))
            .iter()
            .any(|key| kept(Some(&[0, 2])).contains(key))
    );
    assert_eq!(
        kept_keys(&path, "fp", &[], Some(&[0])),
        vec![(path.clone(), "fp".to_owned())]
    );
}

#[test]
fn build_file_scope_classifies_hidden_kind_and_labels() {
    let other_fallback = SharedString::from("From another group");
    let viewed = SharedString::from("Already viewed");
    let group_labels = HashMap::from([(0usize, SharedString::from("From group “Block 1”"))]);

    let other_only = build_file_scope(
        3,
        vec![1, 2],
        Some(&[1, 2]),
        false,
        &group_labels,
        &other_fallback,
        &viewed,
    );
    assert_eq!(other_only.hidden_kind(), DiffScopeKind::OtherGroup);
    assert_eq!(
        other_only.run_label(0).map(SharedString::as_ref),
        Some("From group “Block 1”")
    );
    assert_eq!(other_only.run_label(1), None);

    let all_in_group_unviewed = build_file_scope(
        3,
        vec![2],
        Some(&[0, 1, 2]),
        true,
        &group_labels,
        &other_fallback,
        &viewed,
    );
    assert_eq!(all_in_group_unviewed.hidden_kind(), DiffScopeKind::Viewed);
    assert_eq!(
        all_in_group_unviewed.run_label(0).map(SharedString::as_ref),
        Some("Already viewed")
    );

    let mixed = build_file_scope(
        3,
        vec![2],
        Some(&[1, 2]),
        true,
        &group_labels,
        &other_fallback,
        &viewed,
    );
    assert_eq!(mixed.hidden_kind(), DiffScopeKind::Mixed);
    assert_eq!(
        mixed.run_label(0).map(SharedString::as_ref),
        Some("From group “Block 1”")
    );
    assert_eq!(
        mixed.run_label(1).map(SharedString::as_ref),
        Some("Already viewed")
    );
}
