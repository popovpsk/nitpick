use std::path::Path;
use std::process::Command as Std;
use std::time::Duration;

use rstest::rstest;
use serde_json::json;

use crate::api::tools::{self, Tools};
use crate::process::Environment;

use super::{block, git_repo};

fn tools_in(dir: &Path) -> Tools {
    Tools::new(dir, Environment::from_process(), Duration::from_secs(20))
}

#[rstest]
#[case::log(&["log", "--oneline", "-5"])]
#[case::diff(&["diff", "a...b", "--stat"])]
#[case::grep(&["grep", "-n", "foo"])]
#[case::show(&["show", "HEAD:src/lib.rs"])]
#[case::blame(&["blame", "-L", "1,5", "src/lib.rs"])]
#[case::oneline_is_not_output(&["log", "--oneline"])]
#[case::a_path_after_dashes(&["log", "--", "--output"])]
fn read_only_git_commands_pass(#[case] args: &[&str]) {
    let args: Vec<String> = args.iter().map(|arg| (*arg).to_owned()).collect();
    assert_eq!(tools::check_git(&args), Ok(()));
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
#[case::long_pager(&["grep", "--open-files-in-pager=vim", "x"])]
#[case::ext_diff(&["diff", "--ext-diff"])]
#[case::nothing(&[])]
fn other_git_commands_are_refused(#[case] args: &[&str]) {
    let args: Vec<String> = args.iter().map(|arg| (*arg).to_owned()).collect();
    assert!(tools::check_git(&args).is_err(), "{args:?}");
}

#[test]
fn git_args_accept_a_line_and_drop_a_leading_git() {
    assert_eq!(
        tools::git_args(&json!({"args": "git log --oneline"})).unwrap(),
        ["log", "--oneline"]
    );
    assert!(tools::git_args(&json!({})).is_err());
}

#[rstest]
#[case::git("git", r#"{"args":["log","-3"]}"#, "git log -3")]
#[case::read("read_file", r#"{"path":"src/a.rs","offset":10}"#, "read src/a.rs:10")]
#[case::read_whole("read_file", r#"{"path":"src/a.rs"}"#, "read src/a.rs")]
#[case::list("list_dir", "{}", "list .")]
#[case::unknown("search", "{}", "search")]
#[case::broken("git", "{not json", "git")]
fn tool_titles_say_what_runs(#[case] name: &str, #[case] arguments: &str, #[case] expected: &str) {
    assert_eq!(tools::title(name, arguments), expected);
}

#[test]
fn long_output_is_cut_with_a_note() {
    let text = "x".repeat(tools::MAX_OUTPUT_CHARS + 10);
    let cut = tools::cap(text);
    assert!(cut.ends_with("(output cut: 10 more characters; narrow the command)"));
}

#[test]
fn read_file_numbers_lines_from_the_offset() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.txt"), "one\ntwo\nthree\n").unwrap();
    let ran =
        block(tools_in(dir.path()).run("read_file", r#"{"path":"a.txt","offset":2,"limit":1}"#));
    assert!(!ran.failed);
    assert_eq!(
        ran.output,
        "2\ttwo\n(1 more lines; read on with offset 3)\n"
    );
}

#[test]
fn files_outside_the_repository_are_refused() {
    let parent = tempfile::tempdir().unwrap();
    let repo = parent.path().join("repo");
    std::fs::create_dir(&repo).unwrap();
    std::fs::write(parent.path().join("secret.txt"), "key").unwrap();
    let tools = tools_in(&repo);
    for path in [
        "../secret.txt".to_owned(),
        parent.path().join("secret.txt").display().to_string(),
    ] {
        let ran = block(tools.run("read_file", &json!({"path": path}).to_string()));
        assert!(ran.failed, "{path}");
        assert!(
            ran.output.contains("outside the repository"),
            "{}",
            ran.output
        );
    }
}

#[cfg(unix)]
#[test]
fn a_link_that_leads_out_of_the_repository_is_refused() {
    let parent = tempfile::tempdir().unwrap();
    let repo = parent.path().join("repo");
    std::fs::create_dir(&repo).unwrap();
    std::fs::write(parent.path().join("secret.txt"), "key").unwrap();
    std::os::unix::fs::symlink(parent.path().join("secret.txt"), repo.join("link")).unwrap();
    let ran = block(tools_in(&repo).run("read_file", r#"{"path":"link"}"#));
    assert!(ran.failed);
}

#[test]
fn the_git_folder_is_not_readable_as_files() {
    let repo = git_repo();
    let ran = block(tools_in(repo.path()).run("read_file", r#"{"path":".git/config"}"#));
    assert!(ran.failed);
    assert!(ran.output.contains("git tool"));
}

#[test]
fn list_dir_lists_files_then_folders_and_skips_git() {
    let repo = git_repo();
    std::fs::create_dir(repo.path().join("src")).unwrap();
    std::fs::write(repo.path().join("src/lib.rs"), "").unwrap();
    let ran = block(tools_in(repo.path()).run("list_dir", "{}"));
    assert_eq!(ran.output, "README.md\nsrc/");
}

#[test]
fn git_runs_in_the_repository() {
    let repo = git_repo();
    let ran = block(tools_in(repo.path()).run("git", r#"{"args":["log","--format=%s"]}"#));
    assert!(!ran.failed, "{}", ran.output);
    assert_eq!(ran.output, "first subject\n");
}

#[test]
fn a_refused_git_command_changes_nothing() {
    let repo = git_repo();
    let ran = block(tools_in(repo.path()).run(
        "git",
        r#"{"args":["commit","--allow-empty","-m","second"]}"#,
    ));
    assert!(ran.failed);
    assert!(ran.output.contains("not allowed"));
    let log = Std::new("git")
        .args(["log", "--format=%s"])
        .current_dir(repo.path())
        .output()
        .unwrap();
    assert_eq!(String::from_utf8_lossy(&log.stdout), "first subject\n");
}

#[test]
fn a_failing_git_command_reports_its_error() {
    let repo = git_repo();
    let ran = block(tools_in(repo.path()).run("git", r#"{"args":["show","no-such-rev"]}"#));
    assert!(ran.failed);
    assert!(ran.output.starts_with("git exited with"), "{}", ran.output);
}

#[test]
fn bad_arguments_and_unknown_tools_are_told_to_the_model() {
    let dir = tempfile::tempdir().unwrap();
    let tools = tools_in(dir.path());
    let broken = block(tools.run("read_file", "{not json"));
    assert!(broken.failed && broken.output.contains("not valid JSON"));
    let unknown = block(tools.run("bash", "{}"));
    assert!(unknown.failed && unknown.output.contains("There is no tool `bash`"));
}

#[rstest]
#[case::absolute_outside(&["diff", "/dev/null", "/etc/hosts"])]
#[case::parent(&["diff", "--", "README.md", "../x"])]
#[case::git_folder(&["diff", "README.md", ".git/config"])]
#[case::show_outside(&["log", "--", "/etc"])]
fn git_paths_outside_the_repository_are_refused(#[case] args: &[&str]) {
    let repo = git_repo();
    let json = json!({"args": args}).to_string();
    let ran = block(tools_in(repo.path()).run("git", &json));
    assert!(ran.failed, "{args:?}: {}", ran.output);
    assert!(
        ran.output.contains("only the repository can be read"),
        "{}",
        ran.output
    );
}

#[rstest]
#[case::blame_revs_file(&["blame", "-S", "/etc/hosts", "README.md"])]
#[case::ignore_revs(&["blame", "--ignore-revs-file=/etc/hosts", "README.md"])]
#[case::grep_patterns(&["grep", "-f", "/etc/hosts"])]
#[case::grep_bundle(&["grep", "-nf", "/etc/hosts"])]
#[case::orderfile(&["diff", "-O/etc/hosts"])]
#[case::long_orderfile(&["log", "--orderfile=/etc/hosts"])]
#[case::exclude_from(&["ls-files", "-X", "/etc/hosts"])]
#[case::pathspec_file(&["log", "--pathspec-from-file=/etc/hosts"])]
fn git_options_that_read_a_file_are_refused(#[case] args: &[&str]) {
    let args: Vec<String> = args.iter().map(|arg| (*arg).to_owned()).collect();
    assert!(tools::check_git(&args).is_err(), "{args:?}");
}

#[rstest]
#[case::pickaxe(&["log", "-Sneedle"])]
#[case::revision_range(&["log", "main..HEAD"])]
#[case::rev_and_path(&["show", "HEAD:README.md"])]
#[case::line_range(&["blame", "-L", "1,5", "README.md"])]
fn git_arguments_inside_the_repository_pass(#[case] args: &[&str]) {
    let repo = git_repo();
    let root = std::fs::canonicalize(repo.path()).unwrap();
    let args: Vec<String> = args.iter().map(|arg| (*arg).to_owned()).collect();
    assert_eq!(tools::check_git(&args), Ok(()));
    for arg in &args[1..] {
        if !arg.starts_with('-') {
            assert_eq!(tools::path_escape(&root, arg), None, "{arg}");
        }
    }
}
