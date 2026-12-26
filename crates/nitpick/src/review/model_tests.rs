use std::ops::Range;
use std::path::Path;
use std::process::Command;

use forge::ForgeKind;
use git_repo::Repo;
use gpui::HighlightStyle;
use gpui_base::input::{HighlightStyleResolver, Rope};
use gpui_component::highlighter::{HighlightTheme, SyntaxHighlighter};
use review_core::{Change, FileStatus, LineKind, Side, Span};
use rstest::rstest;

use super::{
    ForgeRemote, MrRefs, build, build_working_tree, detect_moved, forge_remote, resolve_mr_refs,
};

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.name=Test", "-c", "user.email=test@example.com"])
        .args([
            "-c",
            "commit.gpgsign=false",
            "-c",
            "init.defaultBranch=main",
        ])
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .expect("git runs");
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn write(dir: &Path, path: &str, text: &str) {
    let path = dir.join(path);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn numbered(n: usize, changed: Option<usize>) -> String {
    (1..=n)
        .map(|i| {
            if Some(i) == changed {
                format!("line {i} changed\n")
            } else {
                format!("line {i}\n")
            }
        })
        .collect()
}

fn assert_files_parse_on_demand(review: &super::LoadedReview) {
    for (ix, file) in review.files.iter().enumerate() {
        let diff = review.diff_file(ix).expect("the file's section parses");
        assert_eq!(diff.path(), &file.path);
        assert_eq!(
            (diff.additions() as u32, diff.deletions() as u32),
            (file.additions, file.deletions)
        );
    }
    assert!(review.diff_file(review.files.len()).is_none());
}

fn fixture() -> (tempfile::TempDir, Repo) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    git(root, &["init", "-q"]);
    write(root, "src/a.rs", &numbered(40, None));
    write(root, "old.go", "package old\n");
    git(root, &["add", "-A"]);
    git(root, &["commit", "-qm", "base"]);
    git(root, &["checkout", "-qb", "feature"]);
    write(root, "src/a.rs", &numbered(40, Some(20)));
    write(root, "web/new.ts", "export const x = 1;\n");
    std::fs::remove_file(root.join("old.go")).unwrap();
    git(root, &["add", "-A"]);
    git(root, &["commit", "-qm", "feature"]);
    git(root, &["checkout", "-q", "main"]);
    write(root, "main_only.txt", "target moved on\n");
    git(root, &["add", "-A"]);
    git(root, &["commit", "-qm", "main moves"]);
    let repo = Repo::open(root).unwrap();
    (dir, repo)
}

#[test]
fn review_shows_only_what_the_source_brings() {
    let (dir, repo) = fixture();
    let comparison = repo.compare("main", "feature").unwrap();
    let review = build(&repo, comparison, None, false, true).unwrap();
    let mut paths: Vec<&str> = review.files.iter().map(|f| f.path.as_ref()).collect();
    paths.sort();
    assert_eq!(paths, vec!["old.go", "src/a.rs", "web/new.ts"]);
    assert!(review.comments_aligned);
    assert!(!review.context_limited);
    assert_eq!(review.commits.len(), 1);

    let status = |path: &str| review.files[review.file_index(path).unwrap()].status;
    assert_eq!(status("old.go"), FileStatus::Deleted);
    assert_eq!(status("web/new.ts"), FileStatus::Added);
    assert_eq!(status("src/a.rs"), FileStatus::Modified);

    let a = &review.files[review.file_index("src/a.rs").unwrap()];
    let old_blob = git(
        dir.path(),
        &["rev-parse", &format!("{}:src/a.rs", review.base_sha)],
    );
    let new_blob = git(dir.path(), &["rev-parse", "feature:src/a.rs"]);
    assert_eq!(
        a.fingerprint,
        review_core::fingerprint(&old_blob, &new_blob)
    );
    assert_eq!((a.additions, a.deletions), (1, 1));
    assert_eq!(
        a.line_map.locate(Side::New, 20),
        Some(LineKind::Added { new: 20 })
    );
    assert_eq!(
        a.line_map.locate(Side::Old, 20),
        Some(LineKind::Removed { old: 20 })
    );
    assert_eq!(
        a.line_map.locate(Side::New, 1),
        Some(LineKind::Context { old: 1, new: 1 })
    );
    assert_eq!(
        a.line_map.locate(Side::New, 40),
        Some(LineKind::Context { old: 40, new: 40 })
    );

    let order: Vec<&str> = review
        .tree
        .file_order()
        .iter()
        .map(|&ix| review.files[ix].path.as_ref())
        .collect();
    assert_eq!(order, vec!["src/a.rs", "web/new.ts", "old.go"]);
    assert_files_parse_on_demand(&review);
}

#[test]
fn one_commit_shows_only_that_commit_and_keeps_the_range() {
    let (dir, repo) = fixture();
    let root = dir.path();
    git(root, &["checkout", "-q", "feature"]);
    let first = git(root, &["rev-parse", "HEAD"]);
    write(root, "src/a.rs", &numbered(41, Some(20)));
    git(root, &["commit", "-qam", "second"]);
    let second = git(root, &["rev-parse", "HEAD"]);
    write(root, "docs/b.md", "b\n");
    git(root, &["add", "-A"]);
    git(root, &["commit", "-qm", "third"]);
    let range = repo.compare("main", "feature").unwrap();
    let merge_base = range.base_sha.clone();

    let review = build(&repo, range.clone(), Some(&second), false, true).unwrap();
    let paths: Vec<&str> = review.files.iter().map(|f| f.path.as_ref()).collect();
    assert_eq!(paths, vec!["src/a.rs"]);
    assert_eq!(review.base_sha, first);
    assert_eq!(review.head_sha, second);
    assert_eq!(review.merge_base_sha, merge_base);
    assert_eq!(review.commit_sha(), Some(second.as_str()));
    assert_eq!(review.commits.len(), 3);
    assert_eq!(review.commits[1].sha, second);
    assert_eq!(review.target, "main");
    assert_eq!(review.source, "feature");
    let a = &review.files[0];
    assert_eq!(a.status, FileStatus::Modified);
    assert_eq!((a.additions, a.deletions), (1, 0));
    assert_eq!(
        a.line_map.locate(Side::New, 41),
        Some(LineKind::Added { new: 41 })
    );

    let all = build(&repo, range.clone(), None, false, true).unwrap();
    assert_eq!(all.files.len(), 4);
    assert_eq!(all.commit, None);
    assert_eq!(all.base_sha, merge_base);
    assert_eq!(all.merge_base_sha, merge_base);
    assert_ne!(
        all.files[all.file_index("src/a.rs").unwrap()].fingerprint,
        a.fingerprint
    );

    let gone = build(&repo, range, Some("0123456789abcdef"), false, true).unwrap();
    assert_eq!(gone.commit, None);
    assert_eq!(gone.files.len(), 4);
}

#[test]
fn fingerprint_changes_when_the_source_changes_the_file_again() {
    let (dir, repo) = fixture();
    let first = build(
        &repo,
        repo.compare("main", "feature").unwrap(),
        None,
        false,
        true,
    )
    .unwrap();
    git(dir.path(), &["checkout", "-q", "feature"]);
    write(dir.path(), "src/a.rs", &numbered(41, Some(20)));
    git(dir.path(), &["commit", "-qam", "more"]);
    let second = build(
        &repo,
        repo.compare("main", "feature").unwrap(),
        None,
        false,
        true,
    )
    .unwrap();
    let fp =
        |r: &super::LoadedReview, p: &str| r.files[r.file_index(p).unwrap()].fingerprint.clone();
    assert_ne!(fp(&first, "src/a.rs"), fp(&second, "src/a.rs"));
    assert_eq!(fp(&first, "web/new.ts"), fp(&second, "web/new.ts"));
}

fn forges(list: &[(ForgeKind, &str)]) -> Vec<(ForgeKind, String)> {
    list.iter()
        .map(|(kind, url)| (*kind, url.to_string()))
        .collect()
}

fn found(kind: ForgeKind, remote: &str, project: &str) -> Option<ForgeRemote> {
    Some(ForgeRemote {
        kind,
        remote: remote.into(),
        project: project.into(),
    })
}

#[test]
fn forge_remote_matches_the_configured_host() {
    let (dir, repo) = fixture();
    git(
        dir.path(),
        &[
            "remote",
            "add",
            "upstream",
            "https://github.com/acme/tool.git",
        ],
    );
    git(
        dir.path(),
        &[
            "remote",
            "add",
            "origin",
            "git@gitlab.example.com:group/sub/tool.git",
        ],
    );
    let gitlab = forges(&[(ForgeKind::GitLab, "https://gitlab.example.com/")]);
    assert_eq!(
        forge_remote(&repo, &gitlab, None),
        found(ForgeKind::GitLab, "origin", "group/sub/tool")
    );
    let other = forges(&[(ForgeKind::GitLab, "https://gitlab.other.org")]);
    assert_eq!(forge_remote(&repo, &other, None), None);
    let github = forges(&[(ForgeKind::GitHub, "https://github.com")]);
    assert_eq!(
        forge_remote(&repo, &github, None),
        found(ForgeKind::GitHub, "upstream", "acme/tool")
    );
    let both = forges(&[
        (ForgeKind::GitLab, "https://gitlab.example.com"),
        (ForgeKind::GitHub, "https://github.com"),
    ]);
    assert_eq!(
        forge_remote(&repo, &both, None),
        found(ForgeKind::GitLab, "origin", "group/sub/tool")
    );
    assert_eq!(
        forge_remote(&repo, &both, Some("acme/tool")),
        found(ForgeKind::GitHub, "upstream", "acme/tool")
    );
    git(
        dir.path(),
        &[
            "remote",
            "add",
            "fork",
            "git@gitlab.example.com:me/tool.git",
        ],
    );
    let gitlab = forges(&[(ForgeKind::GitLab, "https://gitlab.example.com")]);
    assert_eq!(
        forge_remote(&repo, &gitlab, Some("me/tool")),
        found(ForgeKind::GitLab, "fork", "me/tool")
    );
}

#[test]
fn a_fork_lists_the_requests_of_its_upstream() {
    let (dir, repo) = fixture();
    git(
        dir.path(),
        &["remote", "add", "origin", "git@github.com:me/tool.git"],
    );
    git(
        dir.path(),
        &[
            "remote",
            "add",
            "upstream",
            "https://github.com/acme/tool.git",
        ],
    );
    let github = forges(&[(ForgeKind::GitHub, "https://github.com")]);
    assert_eq!(
        forge_remote(&repo, &github, None),
        found(ForgeKind::GitHub, "upstream", "acme/tool")
    );
    assert_eq!(
        forge_remote(&repo, &github, Some("me/tool")),
        found(ForgeKind::GitHub, "origin", "me/tool")
    );
}

#[test]
fn a_request_without_a_merge_base_gets_it_from_git() {
    let (_dir, repo) = fixture();
    let head = repo.resolve("feature").unwrap();
    let tip = repo.resolve("main").unwrap();
    let base = repo.compare("main", "feature").unwrap().base_sha;
    assert_ne!(base, tip);
    let github = forge::DiffRefs {
        base_sha: None,
        start_sha: tip.clone(),
        head_sha: head.clone(),
    };
    assert_eq!(
        resolve_mr_refs(&repo, &github).unwrap(),
        MrRefs {
            base_sha: base,
            start_sha: tip.clone(),
            head_sha: head.clone(),
        }
    );
    let gitlab = forge::DiffRefs {
        base_sha: Some("reported".into()),
        start_sha: tip,
        head_sha: head,
    };
    assert_eq!(
        resolve_mr_refs(&repo, &gitlab).unwrap().base_sha,
        "reported"
    );
}

#[test]
fn ignoring_whitespace_keeps_exact_comment_positions() {
    let (dir, repo) = fixture();
    git(dir.path(), &["checkout", "-q", "feature"]);
    let mut text = numbered(40, Some(20));
    text = text.replace("line 5\n", "line   5\n");
    write(dir.path(), "src/a.rs", &text);
    git(dir.path(), &["commit", "-qam", "indent"]);
    let review = build(
        &repo,
        repo.compare("main", "feature").unwrap(),
        None,
        true,
        true,
    )
    .unwrap();
    let a = &review.files[review.file_index("src/a.rs").unwrap()];
    assert_eq!((a.additions, a.deletions), (1, 1));
    assert_eq!(
        a.line_map.locate(Side::New, 5),
        Some(LineKind::Added { new: 5 })
    );
    assert_eq!(
        a.line_map.locate(Side::Old, 5),
        Some(LineKind::Removed { old: 5 })
    );
    assert!(review.comments_aligned);
    assert_eq!(
        a.changes,
        vec![Change {
            first: LineKind::Removed { old: 20 },
            anchor: LineKind::Context { old: 18, new: 18 },
            old: Span { start: 20, len: 1 },
            new: Span { start: 20, len: 1 },
        }]
    );
    assert_files_parse_on_demand(&review);
}

#[test]
fn working_tree_review_shows_uncommitted_and_untracked_files() {
    let (dir, repo) = fixture();
    let root = dir.path();
    write(root, "main_only.txt", "edited but not committed\n");
    write(root, "notes/todo.md", "# todo\n- review\n");
    let review = build_working_tree(&repo, false, true).unwrap();
    let mut seen: Vec<(&str, FileStatus)> = review
        .files
        .iter()
        .map(|f| (f.path.as_ref(), f.status))
        .collect();
    seen.sort_by(|a, b| a.0.cmp(b.0));
    assert_eq!(
        seen,
        vec![
            ("main_only.txt", FileStatus::Modified),
            ("notes/todo.md", FileStatus::Added),
        ]
    );
    assert_eq!(review.target, "main");
    assert!(review.commits.is_empty());
    let todo = &review.files[review.file_index("notes/todo.md").unwrap()];
    assert_eq!(todo.additions, 2);
    assert_files_parse_on_demand(&review);
    let first = todo.fingerprint.clone();
    write(root, "notes/todo.md", "# todo\n- review\n- ship\n");
    let again = build_working_tree(&repo, false, true).unwrap();
    let todo = &again.files[again.file_index("notes/todo.md").unwrap()];
    assert_ne!(todo.fingerprint, first);
}

#[test]
fn language_overrides_apply_to_parsed_files() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    git(root, &["init", "-q"]);
    write(root, "README", "base\n");
    git(root, &["add", "-A"]);
    git(root, &["commit", "-qm", "base"]);
    git(root, &["checkout", "-qb", "feature"]);
    write(root, "build/rules.mk", "all:\n\techo hi\n");
    write(root, "src/lib.rs", "fn main() {}\n");
    git(root, &["add", "-A"]);
    git(root, &["commit", "-qm", "feature"]);
    let repo = Repo::open(root).unwrap();
    let review = build(
        &repo,
        repo.compare("main", "feature").unwrap(),
        None,
        false,
        true,
    )
    .unwrap();
    let language = |path: &str| {
        let ix = review.file_index(path).unwrap();
        review.diff_file(ix).unwrap().language().to_string()
    };
    assert_eq!(language("build/rules.mk"), "make");
    assert_eq!(language("src/lib.rs"), "rust");
}

#[rstest]
#[case::proto(
    "api/service.proto",
    "syntax = \"proto3\";\nmessage A { string name = 1; }\n"
)]
#[case::makefile("Makefile", "CFLAGS := -O2\nall: build\n\techo $(CFLAGS)\n")]
#[case::make_include("build/rules.mk", "CFLAGS := -O2\nall: build\n\techo $(CFLAGS)\n")]
#[case::csharp("src/App.cs", "public class App { int x = 1; }\n")]
#[case::java("src/Main.java", "public class Main { int x = 1; }\n")]
#[case::c("src/main.c", "int main(void) { return 0; }\n")]
#[case::cpp("src/main.cpp", "int main() { return 0; }\n")]
#[case::kotlin("app/Main.kt", "fun main() { val x = 1 }\n")]
#[case::swift("Sources/App.swift", "let x = 1\nfunc f() {}\n")]
#[case::scala("src/A.scala", "object A { val x = 1 }\n")]
#[case::ruby("lib/a.rb", "def f\n  1\nend\n")]
#[case::php("web/a.php", "<?php function f() { return 1; }\n")]
#[case::lua("scripts/a.lua", "local x = 1\n")]
#[case::elixir("lib/a.ex", "defmodule A do\n  def f, do: 1\nend\n")]
#[case::zig("src/main.zig", "const x: u8 = 1;\n")]
#[case::graphql("schema.graphql", "type Query { a: Int }\n")]
#[case::cmake("CMakeLists.txt", "project(a)\nadd_executable(a main.c)\n")]
#[case::json("package.json", "{\"a\": 1}\n")]
#[case::sql("db/schema.sql", "SELECT id FROM users WHERE id = 1;\n")]
#[case::diff("fixes/0001.patch", "@@ -1 +1 @@\n-a\n+b\n")]
#[case::zsh("scripts/setup.zsh", "export A=1\necho \"$A\"\n")]
#[case::postcss("src/main.pcss", ".title { color: red; }\n")]
#[case::vue("src/App.vue", "<template>\n  <p>{{ msg }}</p>\n</template>\n")]
fn review_languages_highlight(#[case] path: &str, #[case] source: &str) {
    let body: String = source.lines().map(|line| format!("+{line}\n")).collect();
    let patch = format!(
        "diff --git a/{path} b/{path}\nnew file mode 100644\n--- /dev/null\n+++ b/{path}\n@@ -0,0 +1,{} @@\n{body}",
        source.lines().count()
    );
    let files = super::parse(&patch).unwrap();
    let language = files[0].language();
    let theme = HighlightTheme::default_dark();
    let captures = ui_components::diff::highlight(&language, source);
    assert!(
        captures.iter().any(|(_, name)| theme
            .style(name.as_str())
            .is_some_and(|s| s.color.is_some())),
        "{path} ({language}) has no syntax colors"
    );
}

const GO_SAMPLE: &str = concat!(
    "const (\n\tFirst, Second = iota, 1\n)\n",
    "type Store[Key comparable] struct {\n\titems map[Key]int\n}\n",
    "func (s *Store[Key]) Load(raw any) (err error) {\n",
    "\tswitch raw.(type) {\n\tcase nil:\n\t}\n",
    "\tset := sets.New[string](\"a\\t\")\n",
    "\treturn fmt.Errorf(string(name), Options{Size: len(raw), Strict: true}, s.count)\n}\n",
);

const PYTHON_SAMPLE: &str = concat!(
    "LIMIT = 10\n",
    "@cache.memo(size=LIMIT)\n",
    "class Loader(base.Mixin, flag=True):\n",
    "    async def load(self, path: str) -> Optional[Row]:\n",
    "        if path is not None and path not in self.seen:\n",
    "            raise ValueError(f\"bad {path!r}\\n!\")\n",
    "        return cls(int(value), re.compile(path), isinstance(value, dict))\n",
);

const TYPESCRIPT_SAMPLE: &str = concat!(
    "import type { FC } from \"react\";\n",
    "/** Doc */\n",
    "enum Mode { Fast, Slow = 1 }\n",
    "@Injectable()\n",
    "export class Service extends ns.Base<Item> {\n",
    "  static readonly LIMIT = 10;\n",
    "  #count: number = 0;\n",
    "  onSave = async (): Promise<void> => {\n",
    "    const res = await this.http.get<User>(`/a/${id.value}\\n`);\n",
    "    return res?.ok ? new Map() : undefined;\n",
    "  };\n",
    "}\n",
    "const pattern = /a+/g, get = null;\n",
);

const JAVASCRIPT_SAMPLE: &str = concat!(
    "import type {Fiber} from './types';\n",
    "type Props = {| +size?: number |};\n",
    "const MAX = 1;\n",
    "function render(props: Props): React$Node {\n",
    "  const {label} = (props: any);\n",
    "  return <ul className=\"list\"><Row.Cell onClick={() => run(MAX)} /></ul>;\n",
    "}\n",
    "module.exports = {render, handler: function () {}};\n",
);

#[rstest]
#[case::go(
    "src/a.go",
    GO_SAMPLE,
    &[
        ("First", "constant"),
        ("Second", "constant"),
        ("iota", "constant.builtin"),
        ("Key", "type"),
        ("items", "property"),
        ("Load", "function.definition"),
        ("nil", "constant.builtin"),
        ("sets", "variable"),
        ("New", "function.method"),
        ("\\t", "string.escape"),
        ("Errorf", "function.method"),
        ("string(", "type"),
        ("Options", "type"),
        ("Size", "property"),
        ("len", "function"),
        ("true", "boolean"),
        ("count", "property"),
    ]
)]
#[case::python(
    "src/a.py",
    PYTHON_SAMPLE,
    &[
        ("LIMIT", "constant"),
        ("memo", "attribute"),
        ("size", "property"),
        ("Loader", "type"),
        ("Mixin", "type"),
        ("True", "boolean"),
        ("load", "function.definition"),
        ("self", "variable.special"),
        ("str", "type"),
        ("Optional", "type"),
        ("Row", "type"),
        ("is not", "keyword"),
        ("None", "constant.builtin"),
        ("and", "keyword"),
        ("not in", "keyword"),
        ("seen", "property"),
        ("ValueError", "type"),
        ("bad ", "string"),
        ("{path", "punctuation.special"),
        ("path!", "variable"),
        ("\\n", "string.escape"),
        ("cls", "variable.special"),
        ("int", "type"),
        ("compile", "function.method"),
        ("isinstance", "function"),
        ("dict", "type"),
    ]
)]
#[case::typescript(
    "src/a.ts",
    TYPESCRIPT_SAMPLE,
    &[
        ("FC", "type"),
        ("/** Doc", "comment.doc"),
        ("Mode", "type"),
        ("Fast", "constant"),
        ("Slow", "constant"),
        ("Injectable", "attribute"),
        ("Service", "type"),
        ("Base", "type"),
        ("Item", "type"),
        ("LIMIT", "constant"),
        ("#count", "property"),
        ("number", "type"),
        ("onSave", "function.method"),
        ("void", "type"),
        ("this", "variable.special"),
        ("http", "property"),
        ("get<", "function.method"),
        ("/a/", "string"),
        ("${", "punctuation.special"),
        ("id.", "variable"),
        ("value", "property"),
        ("\\n", "string.escape"),
        ("Map", "type"),
        ("undefined", "constant.builtin"),
        ("/a+/", "string.regex"),
        ("get =", "variable"),
        ("null", "constant.builtin"),
    ]
)]
#[case::javascript(
    "src/a.js",
    JAVASCRIPT_SAMPLE,
    &[
        ("Fiber", "type"),
        ("Props", "type"),
        ("size", "property"),
        ("number", "type"),
        ("MAX", "constant"),
        ("render", "function"),
        ("React$Node", "type"),
        ("any", "type"),
        ("ul", "tag"),
        ("className", "attribute"),
        ("Cell", "type"),
        ("onClick", "attribute"),
        ("run", "function"),
        ("handler", "function.method"),
    ]
)]
#[case::jsx("src/a.tsx", "const a = <Item<User> key=\"&amp;\" />;\n", &[
    ("Item", "type"),
    ("User", "type"),
    ("key", "attribute"),
    ("&amp;", "string.escape"),
])]
#[case::jsx_fence("README.md", "```jsx\nconst a = <Item key=\"b\" />;\n```\n", &[
    ("const", "keyword"),
    ("Item", "type"),
    ("key", "attribute"),
])]
#[case::python_escape("src/a.py", "a = \"\\n\"\n", &[("\\n", "string.escape")])]
#[case::cmake("CMakeLists.txt", "install(TARGETS app)\noption(X \"x\" ON)\n# note\n", &[
    ("TARGETS", "constant"),
    ("app", ""),
    ("ON", "boolean"),
    ("# note", "comment"),
])]
#[case::zig("src/a.zig", "const Order = enum { a };\nconst MAX_SIZE = 1;\nfn f() void {\n    _ = 2;\n}\n//! Doc\n", &[
    ("Order", "type"),
    ("MAX_SIZE", "constant"),
    ("_ =", "variable.special"),
    ("//! Doc", "comment.doc"),
])]
#[case::elixir("lib/a.ex", "def f(_skip), do: %__MODULE__{}\n", &[
    ("def", "keyword"),
    ("_skip", "comment.unused"),
    ("__MODULE__", "constant.builtin"),
])]
#[case::css("src/a.css", ".a > * { --gap: 1px; margin: var(--gap); }\n", &[
    (">", "operator"),
    ("*", "tag"),
    ("--gap", "property"),
])]
#[case::swift("src/a.swift", "queue.async { items.append(1) }\n", &[
    ("async", "function.call"),
    ("append", "function.call"),
])]
#[case::sql("src/a.sql", "SELECT 'a', 2.5 FROM t LIMIT 10;\n", &[("'a'", "string"), ("2.5", "number"), ("10", "number")])]
#[case::ruby("lib/a.rb", "def f(size)\n  size\nend\n", &[("size\n", "variable")])]
fn tokens_get_their_own_highlight(
    #[case] path: &str,
    #[case] source: &str,
    #[case] expected: &[(&str, &str)],
) {
    super::grammars::register_highlight_queries();
    let language = ui_components::diff::detected_language(path);
    let captures = ui_components::diff::highlight(&language, source);
    let found: Vec<(&str, &str)> = expected
        .iter()
        .map(|(token, _)| {
            let start = source.find(token).unwrap();
            let name = captures
                .iter()
                .rfind(|(range, _)| range.contains(&start))
                .map_or("", |(_, name)| name.as_ref());
            (*token, name)
        })
        .collect();
    assert_eq!(found, expected);
}

struct ColorPerName;

impl HighlightStyleResolver for ColorPerName {
    fn style(&self, name: &str) -> Option<HighlightStyle> {
        let mixed = name.bytes().fold(7u32, |mixed, byte| {
            mixed.wrapping_mul(31).wrapping_add(byte.into())
        });
        Some(HighlightStyle {
            color: Some(gpui::rgb(mixed & 0xff_ffff).into()),
            ..Default::default()
        })
    }
}

#[rstest]
#[case::go("go", GO_SAMPLE)]
#[case::python("python", PYTHON_SAMPLE)]
#[case::typescript("typescript", TYPESCRIPT_SAMPLE)]
#[case::tsx("tsx", TYPESCRIPT_SAMPLE)]
#[case::javascript("javascript", JAVASCRIPT_SAMPLE)]
fn code_blocks_get_the_colors_of_the_diff(#[case] language: &str, #[case] source: &str) {
    super::grammars::register_highlight_queries();
    let colors = |spans: Vec<(Range<usize>, HighlightStyle)>| {
        let mut colors = vec![None; source.len()];
        for (range, style) in spans {
            colors[range].fill(style.color);
        }
        colors
    };
    let diff = ui_components::diff::highlight(language, source)
        .into_iter()
        .filter_map(|(range, name)| Some((range, ColorPerName.style(&name)?)))
        .collect();
    let mut highlighter = SyntaxHighlighter::new(language);
    highlighter.update(None, &Rope::from_str(source), None);
    let block = highlighter.styles(&(0..source.len()), &ColorPerName);
    let (diff, block) = (colors(diff), colors(block));
    let differing: String = source
        .char_indices()
        .filter(|(ix, _)| diff[*ix] != block[*ix])
        .map(|(_, ch)| ch)
        .collect();
    assert_eq!(differing, "");
}

#[rstest]
#[case::script("<script setup lang=\"ts\">\nconst count = 1\n</script>\n", "const")]
#[case::style("<style scoped>\n.title { color: red; }\n</style>\n", "color")]
#[case::interpolation("<template>\n  <p>{{ count + 1 }}</p>\n</template>\n", "1")]
#[case::directive("<template>\n  <p v-if=\"count > 1\">a</p>\n</template>\n", "1")]
#[case::unquoted_directive("<template>\n  <p v-if=true>a</p>\n</template>\n", "true")]
fn vue_blocks_highlight_their_language(#[case] source: &str, #[case] word: &str) {
    super::grammars::register_highlight_queries();
    let theme = HighlightTheme::default_dark();
    let start = source.find(word).unwrap();
    let word = start..start + word.len();
    let captures = ui_components::diff::highlight("vue", source);
    assert!(
        captures
            .iter()
            .any(|(range, name)| range.start <= word.start
                && word.end <= range.end
                && theme
                    .style(name.as_str())
                    .is_some_and(|s| s.color.is_some())),
        "{:?} in {source:?} has no syntax colors",
        &source[word.clone()]
    );
}

#[test]
fn vue_sfc_diff_file_highlights_script_template_and_style() {
    super::grammars::register_highlight_queries();
    let source = concat!(
        "<template>\n",
        "  <p>{{ count + 1 }}</p>\n",
        "</template>\n",
        "<script setup lang=\"ts\">\n",
        "const count: number = 1\n",
        "</script>\n",
        "<style scoped>\n",
        ".title { color: red; }\n",
        "</style>\n",
    );
    let body: String = source.lines().map(|line| format!("+{line}\n")).collect();
    let patch = format!(
        "diff --git a/src/App.vue b/src/App.vue\nnew file mode 100644\n--- /dev/null\n+++ b/src/App.vue\n@@ -0,0 +1,{} @@\n{body}",
        source.lines().count()
    );
    let files = super::parse(&patch).unwrap();
    assert_eq!(files[0].language().as_ref(), "vue");
    let theme = HighlightTheme::default_dark();
    let captures = ui_components::diff::highlight(&files[0].language(), source);
    for token in ["1", "const", "number", "color"] {
        let start = source.find(token).unwrap();
        let span = start..start + token.len();
        assert!(
            captures
                .iter()
                .any(|(range, name)| range.start <= span.start
                    && span.end <= range.end
                    && theme
                        .style(name.as_str())
                        .is_some_and(|s| s.color.is_some())),
            "{token:?} in Vue SFC has no syntax color"
        );
    }
}

#[test]
fn markdown_fenced_code_block_between_inline_paragraphs_keeps_code_highlights() {
    super::grammars::register_highlight_queries();
    let source = "**bold**\n\n```rust\nfn main() { let x = 1; }\n```\n\n`code`\n";
    let captures = ui_components::diff::highlight("markdown", source);
    for token in ["fn", "let"] {
        let start = source.find(token).unwrap();
        let span = start..start + token.len();
        let last = captures
            .iter()
            .rfind(|(range, _)| range.start <= span.start && span.end <= range.end)
            .map(|(_, name)| name.as_ref());
        assert!(
            last.is_some_and(|name| name == "keyword" || name == "keyword.function"),
            "expected Rust keyword capture for {token:?}, got {last:?} in {captures:?}"
        );
    }
    for (token, expected) in [("bold", "emphasis.strong"), ("code", "text.code.span")] {
        let start = source.find(token).unwrap();
        let span = start..start + token.len();
        assert!(
            captures
                .iter()
                .any(|(range, name)| range.start <= span.start
                    && span.end <= range.end
                    && name.as_ref() == expected),
            "expected Markdown inline capture {expected:?} for {token:?} in {captures:?}"
        );
    }
}

#[test]
fn a_push_keeps_the_keys_of_runs_it_did_not_touch() {
    let (dir, repo) = fixture();
    let first = build(
        &repo,
        repo.compare("main", "feature").unwrap(),
        None,
        false,
        true,
    )
    .unwrap();
    let before = first.files[first.file_index("src/a.rs").unwrap()]
        .run_keys
        .clone();
    git(dir.path(), &["checkout", "-q", "feature"]);
    let mut text = numbered(40, Some(20));
    text = text.replace("line 35\n", "line 35 again\n");
    write(dir.path(), "src/a.rs", &text);
    git(dir.path(), &["commit", "-qam", "more"]);
    let second = build(
        &repo,
        repo.compare("main", "feature").unwrap(),
        None,
        false,
        true,
    )
    .unwrap();
    let ix = second.file_index("src/a.rs").unwrap();
    let after = &second.files[ix];
    assert_eq!(after.run_keys.len(), after.changes.len());
    assert_eq!(after.run_keys.len(), before.len() + 1);
    assert!(before.iter().all(|key| after.run_keys.contains(key)));
    let new_run = after
        .run_keys
        .iter()
        .position(|key| !before.contains(key))
        .unwrap();
    let diff = second.diff_file(ix).unwrap();
    assert_eq!(diff.path().as_ref(), "src/a.rs");
    assert_eq!(diff.change_run_count(), after.changes.len());
    assert!(new_run < diff.change_run_count());
}

#[cfg(unix)]
#[test]
fn ignoring_whitespace_keeps_both_sections_of_a_type_change() {
    let (dir, repo) = fixture();
    let root = dir.path();
    write(
        root,
        "web/new.ts",
        "export const x = 1;\nexport const y = 2;\n",
    );
    git(root, &["add", "-A"]);
    git(root, &["commit", "-qm", "the file on main"]);
    git(root, &["checkout", "-qb", "link"]);
    std::fs::remove_file(root.join("web/new.ts")).unwrap();
    std::os::unix::fs::symlink("../src/a.rs", root.join("web/new.ts")).unwrap();
    git(root, &["add", "-A"]);
    git(root, &["commit", "-qm", "link"]);
    let review = build(
        &repo,
        repo.compare("main", "link").unwrap(),
        None,
        true,
        true,
    )
    .unwrap();
    let sections: Vec<&super::ReviewFile> = review
        .files
        .iter()
        .filter(|f| f.path.as_ref() == "web/new.ts")
        .collect();
    assert_eq!(sections.len(), 2);
    assert_eq!(
        sections[0].line_map.locate(Side::Old, 2),
        Some(LineKind::Removed { old: 2 })
    );
    assert_eq!(
        sections[1].line_map.locate(Side::New, 1),
        Some(LineKind::Added { new: 1 })
    );
    assert_files_parse_on_demand(&review);
}

#[test]
fn detect_moved_setting_skips_during_build_and_computes_on_demand() {
    let (dir, repo) = fixture();
    let root = dir.path();
    let moved_fn = "\
fn render_document_summary(columns: &[&str], keep_empty: bool) -> String {
    let mut out = String::new();
    for column in columns {
        if keep_empty || !column.is_empty() {
            out.push_str(column);
        }
    }
    out
}
";
    write(root, "src/from.rs", moved_fn);
    write(root, "src/to.rs", "fn existing() {}\n");
    git(root, &["add", "-A"]);
    git(root, &["commit", "-qm", "seed files for move"]);
    git(root, &["checkout", "-qb", "move-block"]);
    write(root, "src/from.rs", "fn left_behind() {}\n");
    write(
        root,
        "src/to.rs",
        &format!("fn existing() {{}}\n\n{moved_fn}"),
    );
    git(root, &["add", "-A"]);
    git(root, &["commit", "-qm", "move function"]);

    let comparison = repo.compare("main", "move-block").unwrap();
    let skipped = build(&repo, comparison.clone(), None, false, false).unwrap();
    assert!(skipped.moved.is_none());

    let detected = build(&repo, comparison, None, false, true).unwrap();
    let expected = detected.moved.as_deref().unwrap();
    assert_eq!(expected.len(), 1);

    let ranges: Vec<_> = skipped
        .files
        .iter()
        .map(|file| (file.patch.clone(), file.binary))
        .collect();
    assert_eq!(detect_moved(&skipped.patch, &ranges), expected);
}

#[rstest]
#[case::several_runs_in_one_hunk(
    concat!(
        "diff --git a/f.rs b/f.rs\n",
        "--- a/f.rs\n",
        "+++ b/f.rs\n",
        "@@ -1,5 +1,5 @@\n",
        " a\n",
        "-b\n",
        "+B\n",
        " c\n",
        "+d\n",
        " e\n",
        "-f\n",
    ),
    3
)]
#[case::no_newline_markers_inside_a_run(
    concat!(
        "diff --git a/e.rs b/e.rs\n",
        "--- a/e.rs\n",
        "+++ b/e.rs\n",
        "@@ -1,2 +1,2 @@\n",
        " a\n",
        "-b\n",
        "\\ No newline at end of file\n",
        "+c\n",
        "\\ No newline at end of file\n",
    ),
    1
)]
#[case::runs_in_separate_hunks(
    concat!(
        "diff --git a/m.rs b/m.rs\n",
        "--- a/m.rs\n",
        "+++ b/m.rs\n",
        "@@ -1,3 +1,3 @@\n",
        " a\n",
        "-b\n",
        "+B\n",
        " c\n",
        "@@ -20,2 +20,3 @@\n",
        " t\n",
        "+u\n",
        " v\n",
    ),
    2
)]
#[case::hunks_that_meet_without_context(
    concat!(
        "diff --git a/z.rs b/z.rs\n",
        "--- a/z.rs\n",
        "+++ b/z.rs\n",
        "@@ -1 +1 @@\n",
        "-a\n",
        "+A\n",
        "@@ -2 +2 @@\n",
        "-b\n",
        "+B\n",
    ),
    2
)]
fn the_diff_file_and_the_line_map_split_a_patch_into_the_same_runs(
    #[case] patch: &str,
    #[case] runs: usize,
) {
    let diff = super::parse_file(patch).unwrap();
    let map = &review_core::line_maps(patch)[0];
    assert_eq!(diff.change_run_count(), runs);
    assert_eq!(map.changes().len(), runs);
    let added: u32 = map.changes().iter().map(|change| change.new.len).sum();
    let removed: u32 = map.changes().iter().map(|change| change.old.len).sum();
    assert_eq!(diff.additions(), added as usize);
    assert_eq!(diff.deletions(), removed as usize);
}
