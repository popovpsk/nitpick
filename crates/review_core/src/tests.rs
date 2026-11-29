use std::collections::HashSet;

use rstest::rstest;

use crate::*;

fn file(path: &str) -> TreeFile {
    TreeFile {
        path: path.to_string(),
        status: FileStatus::Modified,
        additions: 1,
        deletions: 0,
    }
}

fn labels(tree: &FileTree, collapsed: &HashSet<String>) -> Vec<String> {
    tree.rows(collapsed)
        .into_iter()
        .map(|row| format!("{}{}", "  ".repeat(row.depth), tree.node(row.node).name))
        .collect()
}

#[test]
fn single_child_folders_are_compressed_and_dirs_come_first() {
    let files = [
        file("src/main.rs"),
        file("crates/app/src/lib.rs"),
        file("crates/app/src/view.rs"),
        file("README.md"),
        file("src/util/a.rs"),
    ];
    let tree = FileTree::build(&files);
    assert_eq!(
        labels(&tree, &HashSet::new()),
        vec![
            "crates/app/src",
            "  lib.rs",
            "  view.rs",
            "src",
            "  util",
            "    a.rs",
            "  main.rs",
            "README.md",
        ]
    );
    assert_eq!(tree.file_order(), &[1, 2, 4, 0, 3]);
}

#[test]
fn collapsed_dirs_hide_their_rows() {
    let files = [file("a/b/x.rs"), file("a/c/y.rs"), file("z.rs")];
    let tree = FileTree::build(&files);
    let collapsed: HashSet<String> = ["a/b".to_string()].into();
    assert_eq!(
        labels(&tree, &collapsed),
        vec!["a", "  b", "  c", "    y.rs", "z.rs"]
    );
    let all: HashSet<String> = tree.dir_paths().map(str::to_string).collect();
    assert_eq!(labels(&tree, &all), vec!["a", "z.rs"]);
}

#[test]
fn progress_rolls_up_to_folders() {
    let files = [file("a/x.rs"), file("a/y.rs"), file("b/z.rs")];
    let tree = FileTree::build(&files);
    let progress = tree.progress(&[true, false, true]);
    let a = tree.roots()[0];
    let b = tree.roots()[1];
    assert_eq!(
        progress[a],
        Progress {
            viewed: 1,
            total: 2
        }
    );
    assert!(progress[a].is_partial());
    assert!(progress[b].is_complete());
    let x = tree.file_node(0).unwrap();
    assert_eq!(
        tree.ancestors(x)
            .map(|n| n.path.as_str())
            .collect::<Vec<_>>(),
        vec!["a"]
    );
    assert_eq!(tree.files_under(a), vec![0, 1]);
}

#[test]
fn viewed_marks_follow_the_fingerprint() {
    let fp = fingerprint("aaa", "bbb");
    let store = ViewedStore::from_marks([("src/a.rs", fp.as_str(), 1_000)]);
    assert!(store.is_viewed("src/a.rs", &fp));
    assert!(!store.is_viewed("src/a.rs", &fingerprint("aaa", "ccc")));
    assert!(!store.is_viewed("src/b.rs", &fp));
}

#[test]
fn run_marks_live_beside_file_marks_and_never_chain() {
    let mut store = ViewedStore::new();
    let run = run_fingerprint("00ff-0");
    store.set_viewed("f", &run, true, 10);
    assert!(store.is_run_viewed("f", "00ff-0"));
    assert!(!store.is_run_viewed("g", "00ff-0"));
    assert!(!store.is_viewed("f", &fingerprint("o", "a")));
    assert!(store.covering_marks("f", &fingerprint("o", "a")).is_empty());
    assert_eq!(fingerprint_blobs(&fingerprint("o", "b")), Some(("o", "b")));
    assert_eq!(fingerprint_blobs(&run), None);
    store.set_viewed("f", &run, false, 20);
    assert!(!store.is_run_viewed("f", "00ff-0"));
}

#[test]
fn unmarking_removes_the_mark() {
    let mut store = ViewedStore::new();
    store.set_viewed("a", "f1", true, 0);
    store.set_viewed("b", "f2", true, 0);
    store.set_viewed("b", "f2", false, 0);
    assert!(store.is_viewed("a", "f1"));
    assert!(!store.is_viewed("b", "f2"));
}

#[test]
fn a_chain_of_viewed_steps_covers_the_whole_change() {
    let mut store = ViewedStore::new();
    store.set_viewed("f", &fingerprint("0", "a"), true, 1);
    assert!(!store.is_viewed("f", &fingerprint("0", "b")));
    store.set_viewed("f", &fingerprint("a", "b"), true, 2);
    assert!(store.is_viewed("f", &fingerprint("0", "b")));
    assert!(!store.is_viewed("f", &fingerprint("x", "b")));
}

#[test]
fn a_rename_chains_through_the_source_path() {
    let mut store = ViewedStore::new();
    store.set_viewed("old.rs", &fingerprint("0", "s"), true, 1);
    store.set_viewed("new.rs", &fingerprint("s", "x"), true, 2);
    assert!(store.is_viewed("new.rs", &fingerprint("0", "x")));
}

#[test]
fn an_identical_change_elsewhere_does_not_count() {
    let mut store = ViewedStore::new();
    store.set_viewed("g", &fingerprint("0", "x"), true, 1);
    assert!(!store.is_viewed("f", &fingerprint("0", "x")));
    assert!(store.covering_marks("f", &fingerprint("0", "x")).is_empty());
}

#[test]
fn covering_marks_unview_a_chained_file() {
    let mut store = ViewedStore::new();
    let (first, second, other) = (
        fingerprint("0", "a"),
        fingerprint("a", "b"),
        fingerprint("0", "z"),
    );
    store.set_viewed("f", &first, true, 1);
    store.set_viewed("f", &second, true, 2);
    store.set_viewed("g", &other, true, 3);
    store.set_viewed("h", &fingerprint("0", "y"), true, 3);
    store.set_viewed("h", &fingerprint("y", "0"), true, 3);
    let whole = fingerprint("0", "b");
    let mut marks = store.covering_marks("f", &whole);
    marks.sort();
    assert_eq!(
        marks,
        vec![
            ("f".to_string(), first.clone()),
            ("f".to_string(), second.clone())
        ]
    );
    for (path, fp) in &marks {
        store.set_viewed(path, fp, false, 4);
    }
    assert!(!store.is_viewed("f", &whole));
    assert!(store.is_viewed("g", &other));
    assert!(store.is_viewed("h", &fingerprint("y", "0")));
}

const PATCH: &str = "diff --git a/one.rs b/one.rs
index 1111111..2222222 100644
--- a/one.rs
+++ b/one.rs
@@ -1,5 +1,6 @@
 fn a() {}
-fn b() {}
+fn b2() {}
+fn b3() {}
 fn c() {}
 fn d() {}
 fn e() {}
diff --git a/bin.png b/bin.png
index 3333333..4444444 100644
Binary files a/bin.png and b/bin.png differ
diff --git a/two.txt b/two.txt
new file mode 100644
index 0000000..5555555
--- /dev/null
+++ b/two.txt
@@ -0,0 +1,2 @@
+hello
+world
\\ No newline at end of file
diff --git a/three.txt b/three.txt
index 6666666..7777777 100644
--- a/three.txt
+++ b/three.txt
@@ -10,3 +10,2 @@ fn header() {
 ten
--- removed line that looks like a header
 twelve
";

#[test]
fn file_spans_cut_the_patch_at_each_file_header() {
    let spans = file_spans(PATCH);
    let heads: Vec<&str> = spans
        .iter()
        .map(|span| PATCH[span.clone()].lines().next().unwrap())
        .collect();
    assert_eq!(
        heads,
        [
            "diff --git a/one.rs b/one.rs",
            "diff --git a/bin.png b/bin.png",
            "diff --git a/two.txt b/two.txt",
            "diff --git a/three.txt b/three.txt",
        ]
    );
    assert_eq!(spans.first().unwrap().start, 0);
    assert_eq!(spans.last().unwrap().end, PATCH.len());
    assert!(spans.windows(2).all(|w| w[0].end == w[1].start));
    assert!(PATCH[spans[3].clone()].contains("--- removed line that looks like a header"));
    assert!(file_spans("").is_empty());
}

#[test]
fn line_maps_follow_patch_order() {
    let maps = line_maps(PATCH);
    assert_eq!(maps.len(), 4);
    assert!(maps[1].is_empty());
}

#[rstest]
#[case::context_new(0, Side::New, 1, Some(LineKind::Context { old: 1, new: 1 }))]
#[case::removed(0, Side::Old, 2, Some(LineKind::Removed { old: 2 }))]
#[case::added(0, Side::New, 3, Some(LineKind::Added { new: 3 }))]
#[case::shifted_context(0, Side::Old, 4, Some(LineKind::Context { old: 4, new: 5 }))]
#[case::shifted_context_new(0, Side::New, 6, Some(LineKind::Context { old: 5, new: 6 }))]
#[case::past_end(0, Side::New, 7, None)]
#[case::zero(0, Side::New, 0, None)]
#[case::new_file(2, Side::New, 2, Some(LineKind::Added { new: 2 }))]
#[case::new_file_old_side(2, Side::Old, 1, None)]
#[case::header_like_removed(3, Side::Old, 11, Some(LineKind::Removed { old: 11 }))]
#[case::after_header_like(3, Side::Old, 12, Some(LineKind::Context { old: 12, new: 11 }))]
#[case::outside_hunk(3, Side::Old, 3, None)]
fn line_map_locates_lines(
    #[case] file: usize,
    #[case] side: Side,
    #[case] line: u32,
    #[case] expected: Option<LineKind>,
) {
    assert_eq!(line_maps(PATCH)[file].locate(side, line), expected);
}

#[rstest]
#[case::vue("src/components/App.vue", Some("vue"))]
#[case::postcss("src/styles/main.pcss", Some("css"))]
#[case::make_include("build/rules.mk", Some("make"))]
#[case::make_mak("win/nmake.mak", Some("make"))]
#[case::makefile_am("Makefile.am", Some("make"))]
#[case::gnumakefile_suffix("sub/GNUmakefile.inc", Some("make"))]
#[case::backslash_path("tools\\deps.mk", Some("make"))]
#[case::zsh_script("scripts/install.zsh", Some("bash"))]
#[case::zshrc("home/.zshrc", Some("bash"))]
#[case::cargo_lock("Cargo.lock", Some("toml"))]
#[case::gemfile("Gemfile", Some("ruby"))]
#[case::cpp_header("include/view.hh", Some("cpp"))]
#[case::upper_case_extension("docs/GUIDE.MARKDOWN", Some("markdown"))]
#[case::patch("fixes/0001-fix.patch", Some("diff"))]
#[case::bazel("tools/defs.bzl", Some("python"))]
#[case::cargo_make_toml("Makefile.toml", None)]
#[case::makefile_yaml("ci/Makefile.yml", None)]
#[case::detected_upstream_makefile("Makefile", None)]
#[case::detected_upstream_proto("api/v1/service.proto", None)]
#[case::detected_upstream_csharp("src/App.cs", None)]
#[case::detected_upstream_java("src/Main.java", None)]
#[case::no_grammar_dockerfile("Dockerfile", None)]
#[case::no_extension("LICENSE", None)]
fn language_overrides(#[case] path: &str, #[case] expected: Option<&str>) {
    assert_eq!(language_override(path), expected);
}

const CHANGES_PATCH: &str = "\
diff --git a/a.rs b/a.rs
--- a/a.rs
+++ b/a.rs
@@ -1,12 +1,11 @@
-first
+FIRST
 two
 three
 four
 five
-six
-seven
+SIX
 eight
+inserted
 nine
 ten
 eleven
-twelve
diff --git a/new.rs b/new.rs
new file mode 100644
--- /dev/null
+++ b/new.rs
@@ -0,0 +1,2 @@
+a
+b
";

#[test]
fn changes_are_runs_of_changed_lines_with_context_above_as_anchor() {
    let maps = line_maps(CHANGES_PATCH);
    let changes = maps[0].changes();
    assert_eq!(
        changes,
        &[
            change(
                LineKind::Removed { old: 1 },
                LineKind::Removed { old: 1 },
                (1, 1),
                (1, 1),
            ),
            change(
                LineKind::Removed { old: 6 },
                LineKind::Context { old: 4, new: 4 },
                (6, 2),
                (6, 1),
            ),
            change(
                LineKind::Added { new: 8 },
                LineKind::Context { old: 8, new: 7 },
                (9, 0),
                (8, 1),
            ),
            change(
                LineKind::Removed { old: 12 },
                LineKind::Context { old: 10, new: 10 },
                (12, 1),
                (12, 0),
            ),
        ]
    );
    assert_eq!(
        maps[1].changes(),
        &[change(
            LineKind::Added { new: 1 },
            LineKind::Added { new: 1 },
            (1, 0),
            (1, 2),
        )]
    );
}

fn change(first: LineKind, anchor: LineKind, old: (u32, u32), new: (u32, u32)) -> Change {
    Change {
        first,
        anchor,
        old: Span {
            start: old.0,
            len: old.1,
        },
        new: Span {
            start: new.0,
            len: new.1,
        },
    }
}

type Extent = ((u32, u32), (u32, u32), u32);

#[rstest]
#[case::pure_addition(".++.", &[((2, 0), (2, 2), 2)])]
#[case::pure_removal(".--.", &[((2, 2), (2, 0), 2)])]
#[case::replacement(".-+.", &[((2, 1), (2, 1), 2)])]
#[case::two_runs("-.+", &[((1, 1), (1, 0), 1), ((3, 0), (2, 1), 1)])]
#[case::removal_at_the_end("..-", &[((3, 1), (3, 0), 1)])]
fn changes_know_their_extent_on_both_sides(#[case] ops: &str, #[case] expected: &[Extent]) {
    let maps = line_maps(&whole_file_patch(ops));
    let got: Vec<Extent> = maps[0]
        .changes()
        .iter()
        .map(|c| {
            (
                (c.old.start, c.old.len),
                (c.new.start, c.new.len),
                c.lines(),
            )
        })
        .collect();
    assert_eq!(got, expected);
}

#[rstest]
#[case::inside(Span { start: 5, len: 3 }, 6, 6, true)]
#[case::overlaps_the_start(Span { start: 5, len: 3 }, 1, 5, true)]
#[case::overlaps_the_end(Span { start: 5, len: 3 }, 7, 9, true)]
#[case::before(Span { start: 5, len: 3 }, 1, 4, false)]
#[case::after(Span { start: 5, len: 3 }, 8, 9, false)]
#[case::point_at_the_first_line(Span { start: 5, len: 0 }, 5, 7, true)]
#[case::point_right_after_the_range(Span { start: 5, len: 0 }, 2, 4, true)]
#[case::point_before_the_range(Span { start: 5, len: 0 }, 6, 9, false)]
#[case::point_after_the_range(Span { start: 5, len: 0 }, 1, 3, false)]
fn a_range_touches_a_span(
    #[case] span: Span,
    #[case] first: u32,
    #[case] last: u32,
    #[case] touches: bool,
) {
    assert_eq!(span.touches(first, last), touches);
}

fn whole_file_patch(ops: &str) -> String {
    let old = ops.chars().filter(|op| *op != '+').count();
    let new = ops.chars().filter(|op| *op != '-').count();
    let mut patch = format!("diff --git a/f b/f\n--- a/f\n+++ b/f\n@@ -1,{old} +1,{new} @@\n");
    for (ix, op) in ops.chars().enumerate() {
        let prefix = if op == '.' { ' ' } else { op };
        patch.push_str(&format!("{prefix}line {ix}\n"));
    }
    patch
}

#[rstest]
#[case::added_line(".........+..........", Side::New, Some(3), &[7])]
#[case::added_line_old_side(".........+..........", Side::Old, Some(3), &[7])]
#[case::removed_line(".........-..........", Side::New, Some(3), &[7])]
#[case::removed_line_old_side(".........-..........", Side::Old, Some(3), &[7])]
#[case::short_fold_stays_open("......+.......+......", Side::New, Some(3), &[4])]
#[case::two_line_fold_folds("......+........+......", Side::New, Some(3), &[4, 13])]
#[case::change_at_the_top("+..........", Side::New, Some(3), &[1])]
#[case::short_fold_at_the_top("..+..........", Side::New, Some(3), &[1])]
#[case::replaced_block("......--+.........", Side::New, Some(3), &[4])]
#[case::no_folding("......+........+......", Side::New, None, &[1])]
#[case::no_changes("......", Side::New, Some(3), &[])]
fn shown_block_starts_follow_the_folding(
    #[case] ops: &str,
    #[case] side: Side,
    #[case] context: Option<usize>,
    #[case] expected: &[u32],
) {
    let map = &line_maps(&whole_file_patch(ops))[0];
    assert_eq!(map.shown_block_starts(side, context, 2), expected);
}

#[rstest]
#[case::context_above_an_addition("..+..", 2, Some(2))]
#[case::context_below_an_addition("..+..", 3, Some(4))]
#[case::context_below_a_removal("..-..", 4, Some(3))]
#[case::removed_line("..-..", 3, None)]
#[case::past_the_end("..+..", 5, None)]
#[case::line_zero("..+..", 0, None)]
fn an_old_line_maps_to_its_new_number_only_when_unchanged(
    #[case] ops: &str,
    #[case] old: u32,
    #[case] expected: Option<u32>,
) {
    let map = &line_maps(&whole_file_patch(ops))[0];
    assert_eq!(map.new_line_for_old(old), expected);
}

#[rstest]
#[case::changed_line(".........+..........", Side::New, 10, true)]
#[case::three_below_an_added_line(".........+..........", Side::New, 13, true)]
#[case::four_below_an_added_line(".........+..........", Side::New, 14, false)]
#[case::three_above_a_removed_line(".........-..........", Side::Old, 7, true)]
#[case::four_above_a_removed_line(".........-..........", Side::Old, 6, false)]
#[case::three_below_a_removed_block("......----..........", Side::New, 9, true)]
#[case::four_below_a_removed_block("......----..........", Side::New, 10, false)]
#[case::no_changes("..........", Side::New, 5, false)]
fn near_change_follows_unified_context(
    #[case] ops: &str,
    #[case] side: Side,
    #[case] line: u32,
    #[case] expected: bool,
) {
    let map = &line_maps(&whole_file_patch(ops))[0];
    let kind = map.locate(side, line).unwrap();
    assert_eq!(map.near_change(kind, 3), expected);
}

#[test]
fn rows_follow_the_patch_order() {
    let maps = line_maps(PATCH);
    assert_eq!(
        maps[0].rows(),
        vec![
            LineKind::Context { old: 1, new: 1 },
            LineKind::Removed { old: 2 },
            LineKind::Added { new: 2 },
            LineKind::Added { new: 3 },
            LineKind::Context { old: 3, new: 4 },
            LineKind::Context { old: 4, new: 5 },
            LineKind::Context { old: 5, new: 6 },
        ]
    );
    assert!(maps[1].rows().is_empty());
    assert_eq!(
        maps[3].rows(),
        vec![
            LineKind::Context { old: 10, new: 10 },
            LineKind::Removed { old: 11 },
            LineKind::Context { old: 12, new: 11 },
        ]
    );
}

#[test]
fn shown_lines_mark_what_the_folding_keeps() {
    let map = &line_maps(&whole_file_patch(".........+.........."))[0];
    let shown = map.shown_lines(Side::New, Some(3), 2);
    let lines: Vec<usize> = (0..shown.len())
        .filter(|&ix| shown[ix])
        .map(|ix| ix + 1)
        .collect();
    assert_eq!(lines, vec![7, 8, 9, 10, 11, 12, 13]);
    assert!(
        map.shown_lines(Side::New, None, 2)
            .iter()
            .all(|shown| *shown)
    );
}

#[test]
fn shown_block_starts_begin_each_hunk_of_a_short_patch() {
    let patch = "\
diff --git a/f b/f
--- a/f
+++ b/f
@@ -1,7 +1,7 @@
 a
 b
 c
-d
+D
 e
 f
 g
@@ -20,7 +20,7 @@
 t
 u
 v
-w
+W
 x
 y
 z
";
    let map = &line_maps(patch)[0];
    assert_eq!(map.shown_block_starts(Side::New, Some(3), 2), vec![1, 20]);
    assert_eq!(map.shown_block_starts(Side::Old, None, 2), vec![1, 20]);
}

#[test]
fn a_filtered_tree_leaves_hidden_files_out_and_keeps_indices() {
    let files = [
        file("store/user.go"),
        file("store/user_mock.go"),
        file("vendor/lib/a.go"),
        file("main.go"),
    ];
    let (rules, _) = HideRules::new(&["*_mock.go".to_string(), "vendor/".to_string()], &[]);
    let tree = FileTree::build_with(&files, |ix| !rules.is_hidden(&files[ix].path));
    assert_eq!(tree.file_order(), &[0, 3]);
    assert_eq!(tree.file_node(1), None);
    assert_eq!(tree.file_node(2), None);
    assert_eq!(
        labels(&tree, &HashSet::new()),
        vec!["store", "  user.go", "main.go"]
    );
    let progress = tree.progress(&[true, false, false, false]);
    let root = tree.roots()[0];
    assert_eq!(
        progress[root],
        Progress {
            viewed: 1,
            total: 1
        }
    );
}

#[test]
fn a_flat_tree_lists_files_by_path_and_an_uncompacted_tree_keeps_every_folder() {
    let files = [
        file("src/b.rs"),
        file("a/deep/x.rs"),
        file("README.md"),
        file("src/a.rs"),
    ];
    let flat = FileTree::build_shaped(
        &files,
        |ix| ix != 2,
        TreeShape {
            flat: true,
            compact: true,
        },
    );
    assert_eq!(flat.file_order(), &[1, 3, 0]);
    assert_eq!(labels(&flat, &HashSet::new()), vec!["x.rs", "a.rs", "b.rs"]);
    assert_eq!(flat.node(flat.file_node(1).unwrap()).path, "a/deep/x.rs");
    assert_eq!(flat.file_node(2), None);

    let loose = FileTree::build_shaped(
        &files,
        |_| true,
        TreeShape {
            flat: false,
            compact: false,
        },
    );
    assert_eq!(
        labels(&loose, &HashSet::new()),
        vec![
            "a",
            "  deep",
            "    x.rs",
            "src",
            "  a.rs",
            "  b.rs",
            "README.md"
        ]
    );
}

#[test]
fn untracked_files_count_nowhere_in_progress() {
    let files = [file("src/a.rs"), file("src/a_mock.rs")];
    let tree = FileTree::build(&files);
    let progress = tree.progress_tracked(&[true, false], |ix| ix != 1);
    let root = tree.roots()[0];
    assert_eq!(
        progress[root],
        Progress {
            viewed: 1,
            total: 1
        }
    );
    let mock = tree.file_node(1).unwrap();
    assert_eq!(progress[mock], Progress::default());
}

#[test]
fn completed_folders_are_the_finished_ancestors_of_the_marked_files() {
    let files = [
        file("a/b/x.rs"),
        file("a/b/y.rs"),
        file("a/c/z.rs"),
        file("a/b/gen_mock.rs"),
    ];
    let tree = FileTree::build(&files);
    let tracked = |ix: usize| ix != 3;
    let progress = tree.progress_tracked(&[true, false, true, false], tracked);
    assert!(tree.completed_folders(&[0], &progress).is_empty());
    assert_eq!(tree.completed_folders(&[2], &progress), vec!["a/c"]);
    let progress = tree.progress_tracked(&[true, true, true, false], tracked);
    assert_eq!(tree.completed_folders(&[1, 0], &progress), vec!["a/b", "a"]);
}

#[cfg(unix)]
#[test]
fn atomic_writes_are_owner_only() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = std::env::temp_dir().join(format!("review-core-write-{}", std::process::id()));
    let path = dir.join("settings.json");
    crate::write_atomic(&path, b"{}").unwrap();
    let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(mode, 0o600);
}

#[rstest]
#[case::context(0, 1, Some("fn a() {}"))]
#[case::added(0, 3, Some("fn b3() {}"))]
#[case::after_change(0, 6, Some("fn e() {}"))]
#[case::past_the_end(0, 7, None)]
#[case::new_file(2, 2, Some("world"))]
#[case::hunk_start(3, 10, Some("ten"))]
#[case::after_a_removed_header_lookalike(3, 11, Some("twelve"))]
#[case::before_the_hunk(3, 9, None)]
fn new_side_lines_are_read_from_a_file_section(
    #[case] file: usize,
    #[case] line: u32,
    #[case] expected: Option<&str>,
) {
    let section = &PATCH[file_spans(PATCH)[file].clone()];
    assert_eq!(new_side_line(section, line), expected);
}

fn section_labels(sections: &[&FileTree], rows: &[SectionRow]) -> Vec<String> {
    rows.iter()
        .map(|row| match *row {
            SectionRow::Header { section, expanded } => {
                format!("#{section}{}", if expanded { "" } else { " +" })
            }
            SectionRow::Node { section, row } => format!(
                "{section}:{}{}",
                "  ".repeat(row.depth),
                sections[section].node(row.node).name
            ),
        })
        .collect()
}

#[test]
fn sections_list_a_header_then_their_own_tree() {
    let files = vec![
        file("src/auth/token.rs"),
        file("src/auth/claims.rs"),
        file("tests/token.rs"),
        file("README.md"),
    ];
    let first = FileTree::build_with(&files, |ix| ix == 0 || ix == 1);
    let second = FileTree::build_with(&files, |ix| ix == 1 || ix == 2);
    let rest = FileTree::build_with(&files, |ix| ix == 3);
    let sections = [&first, &second, &rest];
    let rows = section_rows(&sections, |_| false, |_, _| false);
    assert_eq!(
        section_labels(&sections, &rows),
        vec![
            "#0",
            "0:src/auth",
            "0:  claims.rs",
            "0:  token.rs",
            "#1",
            "1:src/auth",
            "1:  claims.rs",
            "1:tests",
            "1:  token.rs",
            "#2",
            "2:README.md",
        ]
    );
    let folded = section_rows(
        &sections,
        |section| section == 1,
        |section, path| section == 0 && path == "src/auth",
    );
    assert_eq!(
        section_labels(&sections, &folded),
        vec!["#0", "0:src/auth", "#1 +", "#2", "2:README.md"]
    );
    assert_eq!(
        section_entries(&sections),
        vec![(0, 1), (0, 0), (1, 1), (1, 2), (2, 3)]
    );
}

fn text_patch(lines: &[&str]) -> String {
    let old = lines.iter().filter(|l| !l.starts_with('+')).count();
    let new = lines.iter().filter(|l| !l.starts_with('-')).count();
    let mut patch = format!("diff --git a/f b/f\n--- a/f\n+++ b/f\n@@ -1,{old} +1,{new} @@\n");
    for line in lines {
        patch.push_str(line);
        patch.push('\n');
    }
    patch
}

#[test]
fn run_keys_follow_the_content_and_number_repeats() {
    let first = line_maps(&text_patch(&[" a", "+b", " c", "-d", " e", "+f", " g"]));
    let moved = line_maps(&text_patch(&[
        " x", " y", " a", "+b", " c", "-d", " e", "+f", " g",
    ]));
    assert_eq!(first[0].run_keys().len(), 3);
    assert_eq!(first[0].run_keys(), moved[0].run_keys());
    let keys = first[0].run_keys();
    assert!(keys[0].ends_with("-0"));
    assert_ne!(keys[0], keys[1]);
    let repeated = line_maps(&text_patch(&["+}", " a", " b", "+}"]));
    let keys = repeated[0].run_keys();
    assert_ne!(keys[0], keys[1]);
    assert_eq!(keys[0].split('-').next(), keys[1].split('-').next());
    assert!(keys[1].ends_with("-1"));
}

const SUB_PATCH: &str = "\
diff --git a/f b/f
index 1..2 100644
--- a/f
+++ b/f
@@ -1,12 +1,12 @@
 a
-b
+B
 c
 d
 e
 f
 g
-h
+H
 i
+new
 j
-k
";

#[rstest]
#[case::first_run(&[0], 1, "@@ -1,3 +1,3 @@\n a\n-b\n+B\n c\n")]
#[case::first_run_with_more_context(&[0], 2, "@@ -1,4 +1,4 @@\n a\n-b\n+B\n c\n d\n")]
#[case::middle_run_stops_at_the_next_run(&[1], 1, "@@ -7,3 +7,3 @@\n g\n-h\n+H\n i\n")]
#[case::adjacent_runs_merge(&[1, 2], 1, "@@ -7,4 +7,5 @@\n g\n-h\n+H\n i\n+new\n j\n")]
#[case::pure_addition_between_kept_neighbours_is_cut(&[2], 0, "@@ -9,0 +10,1 @@\n+new\n")]
#[case::removal_at_the_end_stops_at_another_run(&[3], 2, "@@ -10,2 +11,1 @@\n j\n-k\n")]
#[case::nothing(&[], 3, "")]
fn a_sub_patch_keeps_only_the_chosen_runs(
    #[case] keep: &[usize],
    #[case] context: u32,
    #[case] hunks: &str,
) {
    let header = "diff --git a/f b/f\nindex 1..2 100644\n--- a/f\n+++ b/f\n";
    let out = sub_patch(SUB_PATCH, keep, context);
    assert_eq!(out, format!("{header}{hunks}"));
}

#[test]
fn a_sub_patch_keeps_line_numbers_and_parses_back() {
    let out = sub_patch(SUB_PATCH, &[0, 3], 3);
    let full = &line_maps(SUB_PATCH)[0];
    let cut = &line_maps(&out)[0];
    assert_eq!(cut.changes().len(), 2);
    assert_eq!(cut.changes()[0], full.changes()[0]);
    assert_eq!(cut.changes()[1].old, full.changes()[3].old);
    assert_eq!(cut.changes()[1].new, full.changes()[3].new);
    assert_eq!(cut.locate(Side::New, 2), Some(LineKind::Added { new: 2 }));
    assert_eq!(cut.locate(Side::New, 7), None);
}

#[test]
fn a_sub_patch_keeps_the_no_newline_marker_of_a_kept_line() {
    let patch = "diff --git a/f b/f\n--- a/f\n+++ b/f\n@@ -1,2 +1,2 @@\n a\n-b\n\\ No newline at end of file\n+c\n\\ No newline at end of file\n";
    assert_eq!(sub_patch(patch, &[0], 3), patch);
}

#[test]
fn a_sub_patch_numbers_runs_across_short_context_hunks() {
    let patch = "diff --git a/f b/f\n--- a/f\n+++ b/f\n@@ -1,3 +1,3 @@\n a\n-b\n+B\n@@ -20,2 +20,3 @@\n t\n+u\n v\n";
    let out = sub_patch(patch, &[1], 3);
    assert_eq!(
        out,
        "diff --git a/f b/f\n--- a/f\n+++ b/f\n@@ -20,2 +20,3 @@\n t\n+u\n v\n"
    );
}
