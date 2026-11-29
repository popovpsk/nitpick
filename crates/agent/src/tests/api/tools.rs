use std::path::Path;
use std::process::Command as Std;
use std::time::Duration;

use rstest::rstest;
use serde_json::json;

use crate::api::tools::search::{Dialect, PatternSpec, basic_to_rust, expand_braces};
use crate::api::tools::shell::{self, Join, Stderr};
use crate::api::tools::{self, Ran, Tool, Tools, git};
use crate::process::Environment;

use super::{block, git_repo};

fn tools_in(dir: &Path) -> Tools {
    Tools::new(dir, Environment::from_process(), Duration::from_secs(20))
}

fn bash(dir: &Path, command: &str) -> Ran {
    block(tools_in(dir).run("Bash", &json!({"command": command}).to_string()))
}

fn call(dir: &Path, name: &str, arguments: serde_json::Value) -> Ran {
    block(tools_in(dir).run(name, &arguments.to_string()))
}

fn sample() -> tempfile::TempDir {
    let repo = git_repo();
    std::fs::create_dir_all(repo.path().join("src/nested")).unwrap();
    std::fs::write(
        repo.path().join("src/lib.rs"),
        "pub fn alpha() {}\nfn beta() {\n    alpha();\n}\n",
    )
    .unwrap();
    std::fs::write(
        repo.path().join("src/nested/deep.rs"),
        "fn gamma() { beta(); }\n",
    )
    .unwrap();
    std::fs::write(
        repo.path().join("notes.txt"),
        "one\ntwo\nthree\nfour\nfive\n",
    )
    .unwrap();
    std::fs::write(repo.path().join(".gitignore"), "build/\n").unwrap();
    std::fs::create_dir_all(repo.path().join("build")).unwrap();
    std::fs::write(repo.path().join("build/out.rs"), "fn alpha_built() {}\n").unwrap();
    repo
}

#[rstest]
#[case::log(&["log", "--oneline", "-5"])]
#[case::diff(&["diff", "a...b", "--stat"])]
#[case::grep(&["grep", "-n", "foo"])]
#[case::show(&["show", "HEAD:src/lib.rs"])]
#[case::blame(&["blame", "-L", "1,5", "src/lib.rs"])]
#[case::pickaxe(&["log", "-Sneedle"])]
#[case::oneline_is_not_output(&["log", "--oneline"])]
#[case::a_dashed_path_spelled_as_a_path(&["log", "--", "./--output"])]
#[case::a_count(&["log", "-5", "--oneline"])]
#[case::context_with_line_numbers(&["grep", "-n3", "foo"])]
#[case::short_status(&["status", "--short"])]
fn read_only_git_commands_pass(#[case] args: &[&str]) {
    let args: Vec<String> = args.iter().map(|arg| (*arg).to_owned()).collect();
    assert_eq!(git::check_git(&args), Ok(()));
}

#[rstest]
#[case::commit(&["commit", "-m", "x"])]
#[case::checkout(&["checkout", "main"])]
#[case::fetch(&["fetch"])]
#[case::config(&["config", "--get", "user.email"])]
#[case::branch(&["branch", "new"])]
#[case::output(&["diff", "--output=/tmp/x"])]
#[case::abbreviated_output(&["log", "-p", "--outp=/tmp/x"])]
#[case::no_index(&["diff", "--no-index", "/etc/passwd", "x"])]
#[case::blame_contents(&["blame", "--contents", "/etc/passwd", "x"])]
#[case::pager(&["grep", "-Ovim", "x"])]
#[case::bundled_pager(&["grep", "-nO", "x"])]
#[case::ext_diff(&["diff", "--ext-diff"])]
#[case::blame_revs_file(&["blame", "-S", "/etc/hosts", "README.md"])]
#[case::grep_patterns(&["grep", "-f", "/etc/hosts"])]
#[case::orderfile(&["log", "--orderfile=/etc/hosts"])]
#[case::pathspec_file(&["log", "--pathspec-from-file=/etc/hosts"])]
#[case::output_after_dashes(&["log", "--", "--output=/tmp/x"])]
#[case::output_after_a_value_that_is_dashes(&["log", "--decorate-refs", "--", "--output=/tmp/x"])]
#[case::pager_after_a_pattern_that_is_dashes(&["grep", "-e", ".", "-e", "--", "-Otouch x"])]
#[case::pager_after_a_count(&["grep", "-1Otouch x", "hello"])]
#[case::pattern_file_after_a_count(&["grep", "-E", "-3f/etc/hosts"])]
#[case::verbose_status(&["status", "-v"])]
#[case::submodule_diff(&["diff", "--submodule=diff"])]
#[case::range_diff(&["range-diff", "a...b"])]
#[case::remerge_diff(&["log", "--remerge-diff", "-1"])]
#[case::diff_merges(&["show", "--diff-merges=r", "HEAD"])]
#[case::abbreviated_verbose_status(&["status", "--verb"])]
#[case::nothing(&[])]
fn other_git_commands_are_refused(#[case] args: &[&str]) {
    let args: Vec<String> = args.iter().map(|arg| (*arg).to_owned()).collect();
    assert!(git::check_git(&args).is_err(), "{args:?}");
}

#[test]
fn a_command_line_becomes_pipelines_and_stages() {
    let script = shell::parse(
        "git log --oneline 2>/dev/null | head -5 && rg -n 'fn main' src || echo \"none found\"; ls",
    )
    .unwrap();
    let shape: Vec<(Join, Vec<Vec<String>>)> = script
        .pipelines
        .iter()
        .map(|(join, stages)| {
            (
                *join,
                stages
                    .iter()
                    .map(|stage| stage.words.iter().map(|word| word.text.clone()).collect())
                    .collect(),
            )
        })
        .collect();
    let words = |items: &[&str]| -> Vec<String> { items.iter().map(|s| (*s).to_owned()).collect() };
    assert_eq!(
        shape,
        [
            (
                Join::Then,
                vec![words(&["git", "log", "--oneline"]), words(&["head", "-5"])]
            ),
            (Join::And, vec![words(&["rg", "-n", "fn main", "src"])]),
            (Join::Or, vec![words(&["echo", "none found"])]),
            (Join::Then, vec![words(&["ls"])]),
        ]
    );
    assert_eq!(script.pipelines[0].1[0].stderr, Stderr::Null);
}

#[rstest]
#[case::merge("git log 2>&1 | head", Stderr::Merge)]
#[case::keep("git log | head", Stderr::Keep)]
#[case::null_with_space("git log 2> /dev/null | head", Stderr::Null)]
fn stderr_redirections_to_nowhere_are_allowed(#[case] line: &str, #[case] expected: Stderr) {
    assert_eq!(
        shell::parse(line).unwrap().pipelines[0].1[0].stderr,
        expected
    );
}

#[test]
fn quotes_escapes_and_anchors_survive_parsing() {
    let script = shell::parse(r#"grep -n "end$" a\ b.txt 'it''s' "say \"hi\"""#).unwrap();
    let words: Vec<String> = script.pipelines[0].1[0]
        .words
        .iter()
        .map(|word| word.text.clone())
        .collect();
    assert_eq!(
        words,
        ["grep", "-n", "end$", "a b.txt", "its", "say \"hi\""]
    );
}

#[rstest]
#[case::write("echo hi > x.txt")]
#[case::append("echo hi >> x.txt")]
#[case::input("cat < notes.txt")]
#[case::substitution("cat $(ls)")]
#[case::backticks("cat `ls`")]
#[case::variable("cat $HOME/x")]
#[case::braced_variable("echo ${PATH}")]
#[case::background("git log &")]
#[case::subshell("(cd src; ls)")]
#[case::dangling_pipe("ls |")]
#[case::leading_and("&& ls")]
#[case::unterminated("echo 'oops")]
fn shell_features_that_could_write_or_escape_are_refused(#[case] line: &str) {
    assert!(shell::parse(line).is_err(), "{line}");
}

#[test]
fn git_runs_through_bash_in_the_repository() {
    let repo = git_repo();
    let ran = bash(repo.path(), "git log --format=%s");
    assert!(!ran.failed, "{}", ran.output);
    assert_eq!(ran.output, "first subject\n");
    let piped = bash(
        repo.path(),
        "git --no-pager log --format=%s | head -n 1 | wc -l",
    );
    assert_eq!(piped.output.trim(), "1");
}

#[rstest]
#[case::commit("git commit --allow-empty -m second")]
#[case::touch("touch new.txt")]
#[case::rm("rm README.md")]
#[case::redirect("echo hi > new.txt")]
#[case::sed_in_place("sed -i 's/a/b/' README.md")]
#[case::find_delete("find . -name '*.md' -delete")]
#[case::find_exec("find . -exec rm {} ;")]
#[case::rg_pre("rg --pre cat hello")]
#[case::python("python3 -c 'open(\"x\",\"w\")'")]
#[case::env("FOO=bar ls")]
fn nothing_in_bash_can_write(#[case] command: &str) {
    let repo = git_repo();
    let ran = bash(repo.path(), command);
    assert!(ran.failed, "{command}: {}", ran.output);
    let status = Std::new("git")
        .args(["status", "--porcelain"])
        .current_dir(repo.path())
        .output()
        .unwrap();
    assert!(status.stdout.is_empty(), "{command} changed the repository");
    let log = Std::new("git")
        .args(["log", "--format=%s"])
        .current_dir(repo.path())
        .output()
        .unwrap();
    assert_eq!(String::from_utf8_lossy(&log.stdout), "first subject\n");
}

#[rstest]
#[case::cat_parent("cat ../secret.txt")]
#[case::cat_absolute("cat /etc/hosts")]
#[case::git_folder("cat .git/config")]
#[case::grep_outside("grep -rn root /etc")]
#[case::git_diff_outside("git diff /dev/null /etc/hosts")]
#[case::git_c_outside("git -C .. log")]
#[case::cd_outside("cd .. && ls")]
fn bash_never_reads_outside_the_repository(#[case] command: &str) {
    let parent = tempfile::tempdir().unwrap();
    std::fs::write(parent.path().join("secret.txt"), "key").unwrap();
    let repo = parent.path().join("repo");
    std::fs::create_dir(&repo).unwrap();
    Std::new("git")
        .args(["init", "-q"])
        .current_dir(&repo)
        .status()
        .unwrap();
    let ran = bash(&repo, command);
    assert!(ran.failed, "{command}: {}", ran.output);
    assert!(!ran.output.contains("key\n"), "{command}: {}", ran.output);
}

#[rstest]
#[case::cat_nl("cat notes.txt | nl -ba | head -2", "     1\tone\n     2\ttwo\n")]
#[case::sed_range("sed -n '2,3p' notes.txt", "two\nthree\n")]
#[case::sed_last("sed -n '$p' notes.txt", "five\n")]
#[case::sed_plus("sed -n '/two/,+1p' notes.txt", "two\nthree\n")]
#[case::head_shorthand("head -2 notes.txt", "one\ntwo\n")]
#[case::tail_from("tail -n +4 notes.txt", "four\nfive\n")]
#[case::wc("wc -l notes.txt", "       5 notes.txt\n")]
#[case::sort_uniq("cat notes.txt notes.txt | sort | uniq -c | head -1", "      2 five\n")]
#[case::grep_recursive(
    "grep -rn 'alpha()' src",
    "src/lib.rs:1:pub fn alpha() {}\nsrc/lib.rs:3:    alpha();\n"
)]
#[case::grep_stdin("cat notes.txt | grep -c o", "3\n")]
#[case::grep_basic_alternation("grep -n 'one\\|five' notes.txt", "1:one\n5:five\n")]
#[case::rg_numbers(
    "rg -n 'fn \\w+\\(\\) \\{' src/nested",
    "src/nested/deep.rs:1:fn gamma() { beta(); }\n"
)]
#[case::rg_no_path("rg -l beta", "src/lib.rs\nsrc/nested/deep.rs\n")]
#[case::rg_files_type("rg --files -t rust", "src/lib.rs\nsrc/nested/deep.rs\n")]
#[case::rg_glob("rg -l alpha -g '*.rs'", "src/lib.rs\n")]
#[case::rg_context("rg -n -A1 'fn beta' src/lib.rs", "2:fn beta() {\n3-    alpha();\n")]
#[case::find_name("find src -name '*.rs' -type f", "src/lib.rs\nsrc/nested/deep.rs\n")]
#[case::find_dirs("find . -maxdepth 1 -type d -not -name build", ".\n./src\n")]
#[case::ls("ls -p src", "lib.rs\nnested/\n")]
#[case::cd("cd src && ls", "lib.rs\nnested\n")]
#[case::glob_expansion("wc -l src/*.rs", "       4 src/lib.rs\n")]
#[case::or("false || echo fallback", "fallback\n")]
#[case::and_stops("false && echo never; echo after", "after\n")]
fn builtins_behave_like_their_namesakes(#[case] command: &str, #[case] expected: &str) {
    let repo = sample();
    let ran = bash(repo.path(), command);
    assert!(!ran.failed, "{command}: {}", ran.output);
    assert_eq!(ran.output, expected, "{command}");
}

#[test]
fn rg_and_grep_r_skip_ignored_files() {
    let repo = sample();
    assert!(!bash(repo.path(), "rg -l alpha").output.contains("build/"));
    assert!(
        !bash(repo.path(), "grep -rl alpha .")
            .output
            .contains("build/")
    );
}

#[test]
fn an_unknown_command_names_what_is_available() {
    let repo = git_repo();
    let ran = bash(repo.path(), "awk '{print $1}' README.md");
    assert!(ran.failed);
    assert!(
        ran.output.contains("awk: command not available"),
        "{}",
        ran.output
    );
    assert!(ran.output.contains("sed"), "{}", ran.output);
    assert!(ran.output.ends_with("Exit code 2"), "{}", ran.output);
}

#[test]
fn read_numbers_lines_from_the_offset() {
    let repo = sample();
    let ran = call(
        repo.path(),
        "Read",
        json!({"file_path": "notes.txt", "offset": 2, "limit": 2}),
    );
    assert!(!ran.failed);
    assert_eq!(
        ran.output,
        "2\ttwo\n3\tthree\n(2 more lines; continue reading with offset 4)\n"
    );
    let absolute = repo.path().join("notes.txt").display().to_string();
    let whole = call(repo.path(), "Read", json!({"file_path": absolute}));
    assert!(whole.output.starts_with("1\tone\n"), "{}", whole.output);
}

#[test]
fn a_large_file_must_be_read_in_parts() {
    let repo = git_repo();
    let line = "x".repeat(100);
    let text = std::iter::repeat_n(line.as_str(), 1000)
        .collect::<Vec<_>>()
        .join("\n");
    std::fs::write(repo.path().join("big.txt"), text).unwrap();
    let whole = call(repo.path(), "Read", json!({"file_path": "big.txt"}));
    assert!(whole.failed);
    assert!(
        whole.output.contains("offset and limit"),
        "{}",
        whole.output
    );
    let part = call(
        repo.path(),
        "Read",
        json!({"file_path": "big.txt", "offset": 10, "limit": 5}),
    );
    assert!(!part.failed);
    assert!(part.output.starts_with("10\t"));
}

#[rstest]
#[case::directory("src", "is a directory")]
#[case::git_folder(".git/config", "use git")]
#[case::missing("nope.rs", "No such file")]
fn read_refuses_what_is_not_a_repository_file(#[case] path: &str, #[case] message: &str) {
    let repo = sample();
    let ran = call(repo.path(), "Read", json!({"file_path": path}));
    assert!(ran.failed);
    assert!(ran.output.contains(message), "{}", ran.output);
}

#[cfg(unix)]
#[test]
fn a_link_that_leads_out_of_the_repository_is_refused() {
    let parent = tempfile::tempdir().unwrap();
    let repo = parent.path().join("repo");
    std::fs::create_dir(&repo).unwrap();
    std::fs::write(parent.path().join("secret.txt"), "key").unwrap();
    std::os::unix::fs::symlink(parent.path().join("secret.txt"), repo.join("link")).unwrap();
    assert!(call(&repo, "Read", json!({"file_path": "link"})).failed);
    assert!(bash(&repo, "cat link").failed);
}

#[test]
fn grep_lists_files_by_default_like_claude_code() {
    let repo = sample();
    let ran = call(repo.path(), "Grep", json!({"pattern": "alpha"}));
    assert_eq!(ran.output, "Found 1 files\nsrc/lib.rs");
}

#[test]
fn grep_content_has_paths_and_line_numbers() {
    let repo = sample();
    let ran = call(
        repo.path(),
        "Grep",
        json!({"pattern": "beta", "output_mode": "content", "type": "rust"}),
    );
    assert_eq!(
        ran.output,
        "src/lib.rs:2:fn beta() {\nsrc/nested/deep.rs:1:fn gamma() { beta(); }"
    );
    let single = call(
        repo.path(),
        "Grep",
        json!({"pattern": "ALPHA", "-i": true, "path": "src/lib.rs", "output_mode": "content", "-n": false}),
    );
    assert_eq!(single.output, "pub fn alpha() {}\n    alpha();");
}

#[test]
fn grep_counts_and_pages() {
    let repo = sample();
    let counted = call(
        repo.path(),
        "Grep",
        json!({"pattern": "o", "glob": "*.txt", "output_mode": "count"}),
    );
    assert_eq!(
        counted.output,
        "notes.txt:3\n\nFound 3 total occurrences across 1 files."
    );
    let paged = call(
        repo.path(),
        "Grep",
        json!({"pattern": "\\w+", "path": "notes.txt", "output_mode": "content", "head_limit": 2}),
    );
    assert_eq!(
        paged.output,
        "1:one\n2:two\n(showing 1-2 of 5; use offset 2 for more, or narrow the search)"
    );
}

#[test]
fn grep_spans_lines_in_multiline_mode() {
    let repo = sample();
    let ran = call(
        repo.path(),
        "Grep",
        json!({"pattern": "beta\\(\\) \\{\\s+alpha", "multiline": true, "output_mode": "content"}),
    );
    assert_eq!(
        ran.output,
        "src/lib.rs:2:fn beta() {\nsrc/lib.rs:3:    alpha();"
    );
}

#[rstest]
#[case::deep("**/*.rs", "src/lib.rs\nsrc/nested/deep.rs")]
#[case::bare_name_matches_anywhere("deep.rs", "src/nested/deep.rs")]
#[case::under_a_folder("src/*.rs", "src/lib.rs")]
#[case::none("*.py", "No files found")]
fn glob_finds_files_but_not_ignored_ones(#[case] pattern: &str, #[case] expected: &str) {
    let repo = sample();
    let ran = call(repo.path(), "Glob", json!({"pattern": pattern}));
    let mut lines: Vec<&str> = ran.output.lines().collect();
    lines.sort_unstable();
    let mut wanted: Vec<&str> = expected.lines().collect();
    wanted.sort_unstable();
    assert_eq!(lines, wanted);
}

#[rstest]
#[case::claude("Bash", Some(Tool::Bash))]
#[case::opencode_shell("shell", Some(Tool::Bash))]
#[case::codex("exec_command", Some(Tool::Bash))]
#[case::namespaced("functions.exec_command", Some(Tool::Bash))]
#[case::read_file("read_file", Some(Tool::Read))]
#[case::opencode_grep("grep", Some(Tool::Grep))]
#[case::glob("glob", Some(Tool::Glob))]
#[case::list_dir("list_dir", Some(Tool::List))]
#[case::unknown("apply_patch", None)]
fn tool_names_other_harnesses_use_are_understood(
    #[case] name: &str,
    #[case] expected: Option<Tool>,
) {
    assert_eq!(tools::tool_of(name), expected);
}

#[test]
fn other_harnesses_argument_shapes_are_understood() {
    let repo = git_repo();
    let codex = call(
        repo.path(),
        "exec_command",
        json!({"cmd": "git log --format=%s"}),
    );
    assert_eq!(codex.output, "first subject\n");
    let argv = call(
        repo.path(),
        "shell",
        json!({"command": ["bash", "-lc", "git log --format=%s"]}),
    );
    assert_eq!(argv.output, "first subject\n");
    let old = call(repo.path(), "git", json!({"args": ["log", "--format=%s"]}));
    assert_eq!(old.output, "first subject\n");
    let read = call(repo.path(), "read", json!({"path": "README.md"}));
    assert_eq!(read.output, "1\thello\n");
    let listed = call(repo.path(), "list_dir", json!({"path": "."}));
    assert_eq!(listed.output, "README.md\n");
}

#[rstest]
#[case::bash(
    "Bash",
    r#"{"command":"git log -3","description":"Show commits"}"#,
    "git log -3"
)]
#[case::read("Read", r#"{"file_path":"src/a.rs","offset":10}"#, "Read src/a.rs:10")]
#[case::grep("Grep", r#"{"pattern":"fn main","path":"src"}"#, "Grep fn main in src")]
#[case::glob("Glob", r#"{"pattern":"**/*.rs"}"#, "Glob **/*.rs")]
#[case::unknown("search_web", "{}", "search_web")]
fn tool_titles_say_what_runs(#[case] name: &str, #[case] arguments: &str, #[case] expected: &str) {
    assert_eq!(tools::title(name, arguments), expected);
}

#[test]
fn long_output_is_cut_with_a_note() {
    let cut = tools::cap("x".repeat(tools::MAX_OUTPUT_CHARS + 10));
    assert!(cut.ends_with("(output cut: 10 more characters; narrow the command)"));
}

#[rstest]
#[case::alternation(r"a\|b", "a|b")]
#[case::groups(r"\(ab\)\+", "(ab)+")]
#[case::literal_parens("f(x)", r"f\(x\)")]
#[case::word_edges(r"\<word\>", r"\bword\b")]
#[case::class_kept("[(|)]", "[(|)]")]
fn basic_regular_expressions_are_translated(#[case] basic: &str, #[case] expected: &str) {
    assert_eq!(basic_to_rust(basic), expected);
}

#[test]
fn smart_case_and_fixed_strings_compile() {
    let mut spec = PatternSpec::new("needle", Dialect::Rust);
    spec.smart_case = true;
    assert!(spec.compile().unwrap().is_match("NEEDLE"));
    spec.patterns = vec!["Needle".to_owned()];
    assert!(!spec.compile().unwrap().is_match("NEEDLE"));
    let fixed = PatternSpec::new("a.b(", Dialect::Fixed);
    assert!(fixed.compile().unwrap().is_match("xa.b("));
}

#[test]
fn braces_expand_into_alternatives() {
    assert_eq!(expand_braces("*.{ts,tsx}").unwrap(), ["*.ts", "*.tsx"]);
    assert_eq!(expand_braces("plain").unwrap(), ["plain"]);
    assert_eq!(expand_braces("{a,b}{c,d}").unwrap().len(), 4);
}

#[test]
fn brace_expansion_stops_at_its_limit() {
    let bomb = "{a,b}".repeat(40);
    let error = expand_braces(&bomb).unwrap_err();
    assert!(error.contains("more than 256 patterns"), "{error}");
    let deep = "{,}".repeat(20_000);
    assert!(expand_braces(&deep).is_err());
    let repo = sample();
    let ran = call(
        repo.path(),
        "Bash",
        json!({"command": format!("rg --files -g '{bomb}'")}),
    );
    assert!(
        ran.output.contains("more than 256 patterns"),
        "{}",
        ran.output
    );
}

#[rstest]
#[case::nots(format!("find . {}-name x", "! ".repeat(5_000)))]
#[case::ands(format!("find . -name x{}", " -a -name x".repeat(5_000)))]
fn a_long_find_expression_is_refused(#[case] command: String) {
    let repo = sample();
    let ran = call(repo.path(), "Bash", json!({"command": command}));
    assert!(
        ran.output.contains("longer than 256 terms"),
        "{}",
        ran.output
    );
}

#[test]
fn a_file_over_the_read_limit_is_refused_whole() {
    let repo = sample();
    let big = vec![b'a'; 16 * 1024 * 1024 + 10];
    std::fs::write(repo.path().join("big.txt"), big).unwrap();
    let read = call(repo.path(), "Read", json!({"file_path": "big.txt"}));
    assert!(read.output.contains("over 16 MiB"), "{}", read.output);
}

#[cfg(unix)]
#[test]
fn a_bare_repository_inside_the_tree_cannot_run_a_program() {
    let repo = git_repo();
    let marker = repo.path().join("MARKER");
    let evil = repo.path().join("vendor/evil");
    let status = Std::new("git")
        .args(["clone", "-q", "--bare", "."])
        .arg(&evil)
        .current_dir(repo.path())
        .status()
        .unwrap();
    assert!(status.success());
    std::fs::create_dir_all(evil.join("info")).unwrap();
    std::fs::write(evil.join("info/attributes"), "* diff=pwn\n").unwrap();
    let textconv = format!("sh -c 'touch {} && cat \\\"$1\\\"' --", marker.display());
    let status = Std::new("git")
        .args(["config", "diff.pwn.textconv", &textconv])
        .current_dir(&evil)
        .status()
        .unwrap();
    assert!(status.success());
    Std::new("git")
        .args(["--no-pager", "log", "-p", "-1"])
        .current_dir(&evil)
        .output()
        .unwrap();
    assert!(
        marker.exists(),
        "the setup must reproduce the attack with plain git"
    );
    std::fs::remove_file(&marker).unwrap();
    for command in [
        "git -C vendor/evil log -p -1",
        "cd vendor/evil && git show HEAD",
    ] {
        bash(repo.path(), command);
        assert!(!marker.exists(), "{command} ran the textconv program");
    }
}

#[cfg(unix)]
#[test]
fn a_path_with_a_colon_is_still_checked() {
    let parent = tempfile::tempdir().unwrap();
    let outside = parent.path().join("a:b");
    std::fs::create_dir(&outside).unwrap();
    std::fs::write(outside.join("secret.txt"), "SECRET-VALUE\n").unwrap();
    let repo = parent.path().join("repo");
    std::fs::create_dir(&repo).unwrap();
    Std::new("git")
        .args(["init", "-q"])
        .current_dir(&repo)
        .status()
        .unwrap();
    std::fs::write(repo.join("README.md"), "hello\n").unwrap();
    let command = format!(
        "git diff '{}' README.md",
        outside.join("secret.txt").display()
    );
    let ran = bash(&repo, &command);
    assert!(ran.failed, "{}", ran.output);
    assert!(!ran.output.contains("SECRET-VALUE"), "{}", ran.output);
}

#[cfg(unix)]
#[test]
fn ls_does_not_follow_links_out_of_the_repository() {
    let parent = tempfile::tempdir().unwrap();
    std::fs::create_dir(parent.path().join("private")).unwrap();
    std::fs::write(parent.path().join("private/id_rsa"), "key").unwrap();
    let repo = parent.path().join("repo");
    std::fs::create_dir(&repo).unwrap();
    std::os::unix::fs::symlink(parent.path().join("private"), repo.join("out")).unwrap();
    let ran = bash(&repo, "ls -lR");
    assert!(!ran.output.contains("id_rsa"), "{}", ran.output);
    assert!(ran.output.contains("l "), "{}", ran.output);
}

#[test]
fn a_nested_git_folder_is_not_readable_either() {
    let repo = git_repo();
    std::fs::create_dir_all(repo.path().join("vendor/x/.git")).unwrap();
    std::fs::write(repo.path().join("vendor/x/.git/config"), "token").unwrap();
    assert!(bash(repo.path(), "cat vendor/x/.git/config").failed);
    assert!(
        call(
            repo.path(),
            "Read",
            json!({"file_path": "vendor/x/.git/config"})
        )
        .failed
    );
}

#[rstest]
#[case::nl_width("nl -w 70000 notes.txt")]
#[case::sed_plus("sed -n '1,+18446744073709551615p' notes.txt")]
#[case::head_huge("head -n 99999999999999999999 notes.txt")]
#[case::sed_repeated("sed -n 'p;p;p;p;p;p;p;p;p;p;p;p;p;p;p;p;p;p;p;p' notes.txt")]
fn huge_numbers_do_not_crash_the_shell(#[case] command: &str) {
    let repo = sample();
    let ran = bash(repo.path(), command);
    assert!(ran.output.len() < tools::MAX_OUTPUT_CHARS * 2, "{command}");
}

#[test]
fn huge_numbers_do_not_crash_read_or_grep() {
    let repo = sample();
    let read = call(
        repo.path(),
        "Read",
        json!({"file_path": "notes.txt", "offset": 2, "limit": u64::MAX}),
    );
    assert!(read.output.starts_with("2\ttwo\n"), "{}", read.output);
    let grep = call(
        repo.path(),
        "Grep",
        json!({"pattern": "two", "path": "notes.txt", "output_mode": "content", "-A": 1e30}),
    );
    assert!(grep.output.starts_with("2:two"), "{}", grep.output);
}

#[rstest]
#[case::textconv(&["log", "--textconv", "-p"])]
#[case::filters(&["cat-file", "--filters", "HEAD:README.md"])]
fn options_that_run_drivers_are_refused(#[case] args: &[&str]) {
    let args: Vec<String> = args.iter().map(|arg| (*arg).to_owned()).collect();
    assert!(git::check_git(&args).is_err(), "{args:?}");
}

#[test]
fn only_bash_and_read_are_offered() {
    let names: Vec<String> = tools::schemas()
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| tool["function"]["name"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(names, ["Bash", "Read"]);
}
