use std::collections::HashSet;

use rstest::rstest;

use crate::line_map::{Change, LineKind, Side, Span, line_maps};
use crate::overview::*;

const ALL: &[Module] = &[Module::Impact, Module::Needs, Module::Hidden];

const EXAMPLE: &str = "\
@gist Moves sessions from cookies to JWT; the old path stays behind a flag.

@block careful New token type
Everything else is built on it. Look at how the lifetime is set.
impact: contract new public Token type that handlers and middleware build on
diff:src/auth/token.rs
diff:src/auth/claims.rs#R1-R60

@block careful Middleware check
Decides who gets in; handlers trust it.
impact: api requests without a bearer token are rejected unless the legacy flag is on
impact: infra new legacy_cookies flag, off by default
needs: 1 reads the claims and the lifetime
diff:src/auth/middleware.rs
diff:src/auth/claims.rs#R61-R120

@block skim Token tests
Describe the behaviour of the two blocks above.
needs: 1 checks how a token expires
needs: 2 checks which requests are rejected
diff:tests/token.rs

@block glance Rename Session → AuthSession
Mechanical rename across the module, no logic changes.
diff:src/handlers/

@hidden src/gen/schema.rs
Generated from proto/schema.proto: \"DO NOT EDIT\" header, changes together with it.
pattern: src/gen/**
";

fn link(path: &str) -> Link {
    Link {
        path: path.to_owned(),
        range: None,
        folder: false,
    }
}

fn ranged(path: &str, side: Side, first: u32, last: u32) -> Link {
    Link {
        path: path.to_owned(),
        range: Some((side, first, last)),
        folder: false,
    }
}

fn folder(path: &str) -> Link {
    Link {
        path: path.to_owned(),
        range: None,
        folder: true,
    }
}

fn with(modules: &[Module]) -> Format {
    Format::with_modules(modules)
}

fn parsed(text: &str) -> Overview {
    parse(text, &with(ALL), true).expect("an overview")
}

fn impact(kind: ImpactKind, evidence: &str) -> Impact {
    labelled(kind.keyword(), evidence)
}

fn labelled(id: &str, evidence: &str) -> Impact {
    Impact {
        kind: id.to_owned(),
        evidence: evidence.to_owned(),
    }
}

fn kinds(impacts: &[Impact]) -> Vec<&str> {
    impacts.iter().map(|impact| impact.kind.as_str()).collect()
}

fn custom(id: &str) -> CustomLabel {
    CustomLabel {
        id: id.to_owned(),
        hint: "a hint".to_owned(),
    }
}

#[test]
fn the_example_parses_into_its_parts() {
    let overview = parsed(EXAMPLE);
    assert_eq!(
        overview.gist.as_deref(),
        Some("Moves sessions from cookies to JWT; the old path stays behind a flag.")
    );
    assert_eq!(overview.blocks.len(), 4);
    let first = &overview.blocks[0];
    assert_eq!(first.depth, Depth::Careful);
    assert_eq!(first.title.as_deref(), Some("New token type"));
    assert_eq!(
        first.why,
        "Everything else is built on it. Look at how the lifetime is set."
    );
    assert_eq!(
        first.links,
        vec![
            link("src/auth/token.rs"),
            ranged("src/auth/claims.rs", Side::New, 1, 60)
        ]
    );
    assert_eq!(
        first.impacts,
        vec![impact(
            ImpactKind::Contract,
            "new public Token type that handlers and middleware build on"
        )]
    );
    assert_eq!(kinds(&overview.blocks[1].impacts), vec!["api", "infra"]);
    assert!(overview.impacts.is_empty());
    assert_eq!(overview.blocks[2].depth, Depth::Skim);
    assert_eq!(overview.blocks[3].depth, Depth::Glance);
    assert_eq!(overview.blocks[3].links, vec![folder("src/handlers")]);
    assert_eq!(
        overview.hidden,
        vec![HiddenCandidate {
            path: "src/gen/schema.rs".to_owned(),
            evidence: "Generated from proto/schema.proto: \"DO NOT EDIT\" header, changes together with it."
                .to_owned(),
            pattern: "src/gen/**".to_owned(),
        }]
    );
    assert_eq!(overview.substantive_blocks(), 3);
    assert!(overview.has_blocks());
}

#[test]
fn an_introduction_and_fences_are_dropped() {
    let text = "Sure, here is the overview.\n\n```\n@gist One thing.\n@block careful A\nWhy.\ndiff:a.rs\n```\nHope it helps.\n";
    let overview = parsed(text);
    assert_eq!(overview.gist.as_deref(), Some("One thing."));
    assert_eq!(overview.blocks.len(), 1);
    assert_eq!(overview.blocks[0].links, vec![link("a.rs")]);
    assert_eq!(overview.blocks[0].why, "Why.");
}

#[test]
fn an_unknown_at_word_is_plain_text_of_the_reason() {
    let text = "@block careful Overrides\nEvery @Override here changes dispatch.\n@user asked for it.\ndiff:a.rs\n";
    let overview = parsed(text);
    assert_eq!(overview.blocks.len(), 1);
    assert_eq!(
        overview.blocks[0].why,
        "Every @Override here changes dispatch. @user asked for it."
    );
}

#[rstest]
#[case::unknown_depth("@block deep Title here\n", Depth::Skim, Some("deep Title here"))]
#[case::no_depth("@block Title here\n", Depth::Skim, Some("Title here"))]
#[case::no_title("@block glance\n", Depth::Glance, None)]
#[case::nothing("@block\n", Depth::Skim, None)]
#[case::bracketed("@block [careful] — Title\n", Depth::Careful, Some("Title"))]
#[case::capitalised("@block Careful Title\n", Depth::Careful, Some("Title"))]
#[case::bold("**@block careful Title**\n", Depth::Careful, Some("Title"))]
fn block_headers_are_read_leniently(
    #[case] text: &str,
    #[case] depth: Depth,
    #[case] title: Option<&str>,
) {
    let overview = parsed(text);
    assert_eq!(overview.blocks[0].depth, depth);
    assert_eq!(overview.blocks[0].title.as_deref(), title);
}

#[test]
fn the_first_gist_wins() {
    let overview = parsed("@gist First.\n@gist Second.\n");
    assert_eq!(overview.gist.as_deref(), Some("First."));
}

#[test]
fn a_gist_may_continue_on_the_next_line() {
    let overview = parsed("@gist\nMoves sessions\nto JWT.\n\nNot part of it.\n");
    assert_eq!(overview.gist.as_deref(), Some("Moves sessions to JWT."));
}

#[rstest]
#[case::bare("diff:src/a.rs", link("src/a.rs"))]
#[case::dash("- diff:src/a.rs", link("src/a.rs"))]
#[case::star("* diff:src/a.rs", link("src/a.rs"))]
#[case::numbered("1. diff:src/a.rs", link("src/a.rs"))]
#[case::backticks("`diff:src/a.rs#R3-R9`", ranged("src/a.rs", Side::New, 3, 9))]
#[case::markdown("- [the token](diff:src/a.rs#L4)", ranged("src/a.rs", Side::Old, 4, 4))]
#[case::text_after(
    "diff:src/a.rs#R1-R5 — the constructor",
    ranged("src/a.rs", Side::New, 1, 5)
)]
#[case::text_before("See diff:src/a.rs, then the rest", link("src/a.rs"))]
#[case::encoded("diff:src/my%20file.rs", link("src/my file.rs"))]
#[case::folder_with_slash("diff:src/handlers/", folder("src/handlers"))]
#[case::folder_with_range("diff:src/handlers/#R1-R9", folder("src/handlers"))]
#[case::space_after_the_scheme("diff: src/a.rs#R2", ranged("src/a.rs", Side::New, 2, 2))]
#[case::trailing_colon("diff:src/a.rs:", link("src/a.rs"))]
fn diff_lines_are_read_leniently(#[case] line: &str, #[case] expected: Link) {
    let overview = parsed(&format!("@block careful A\nWhy.\n{line}\n"));
    assert_eq!(overview.blocks[0].links, vec![expected]);
}

#[rstest]
#[case::english("The diff: it adds a type.")]
#[case::russian("Небольшой diff: только переименования.")]
fn the_word_diff_in_a_reason_is_not_a_link(#[case] line: &str) {
    let overview = parsed(&format!(
        "@block careful A\n{line}\nMore why.\ndiff:src/a.rs\n"
    ));
    assert_eq!(overview.blocks[0].why, format!("{line} More why."));
    assert_eq!(overview.blocks[0].links, vec![link("src/a.rs")]);
}

#[test]
fn a_folder_without_a_slash_is_a_file_link_until_resolved() {
    let overview = parsed("@block glance A\ndiff:src/handlers\n");
    assert_eq!(overview.blocks[0].links, vec![link("src/handlers")]);
}

#[test]
fn text_after_the_first_link_of_a_block_is_dropped() {
    let overview =
        parsed("@block careful A\nWhy.\ndiff:a.rs\nThis is a closing remark.\ndiff:b.rs\n");
    assert_eq!(overview.blocks[0].why, "Why.");
    assert_eq!(overview.blocks[0].links, vec![link("a.rs"), link("b.rs")]);
}

#[test]
fn an_unfinished_line_waits_for_its_end_while_streaming() {
    let text = "@gist Moves sessions.\n@block careful New tok";
    let streaming = parse(text, &with(ALL), false).unwrap();
    assert!(streaming.blocks.is_empty());
    let done = parse(text, &with(ALL), true).unwrap();
    assert_eq!(done.blocks[0].title.as_deref(), Some("New tok"));
    assert_eq!(parse("@gist Half a sent", &with(ALL), false), None);
}

#[test]
fn russian_text_is_kept() {
    let overview = parsed(
        "@gist Переводит сессии на JWT.\n@block careful Новый тип токена\nНа нём всё держится.\ndiff:src/токен.rs\n",
    );
    assert_eq!(overview.gist.as_deref(), Some("Переводит сессии на JWT."));
    assert_eq!(
        overview.blocks[0].title.as_deref(),
        Some("Новый тип токена")
    );
    assert_eq!(overview.blocks[0].why, "На нём всё держится.");
    assert_eq!(overview.blocks[0].links, vec![link("src/токен.rs")]);
}

#[rstest]
#[case::short("short", 10, "short", false)]
#[case::exact("abcde", 5, "abcde", false)]
#[case::long("abcdef", 5, "abcde\u{2026}", true)]
#[case::russian("приветствие", 6, "привет\u{2026}", true)]
#[case::trailing_space("ab   cd", 3, "ab\u{2026}", true)]
fn clipping_counts_characters(
    #[case] text: &str,
    #[case] max: usize,
    #[case] shown: &str,
    #[case] cut: bool,
) {
    assert_eq!(clip(text, max), (shown.to_owned(), cut));
}

#[test]
fn a_disabled_module_is_filtered_out() {
    let overview = parse(EXAMPLE, &with(&[]), true).unwrap();
    assert!(overview.hidden.is_empty());
    assert_eq!(overview.blocks.len(), 4);
    assert!(overview.blocks.iter().all(|block| block.impacts.is_empty()));
    assert_eq!(
        overview.blocks[0].why,
        "Everything else is built on it. Look at how the lifetime is set."
    );
}

#[rstest]
#[case::plain(
    "impact: api pub fn parse gets a required argument",
    ImpactKind::Api,
    "pub fn parse gets a required argument"
)]
#[case::dash(
    "- impact: data — adds the users.tier column",
    ImpactKind::Data,
    "adds the users.tier column"
)]
#[case::bold(
    "**impact:** removed drops the size check",
    ImpactKind::Removed,
    "drops the size check"
)]
#[case::capitalised(
    "Impact: Contract new /v2/tokens endpoint",
    ImpactKind::Contract,
    "new /v2/tokens endpoint"
)]
#[case::alias(
    "impact: config retries default to 5",
    ImpactKind::Infra,
    "retries default to 5"
)]
#[case::no_space("impact:infra", ImpactKind::Infra, "")]
#[case::code_kept(
    "impact: api `parse(*args)` changes",
    ImpactKind::Api,
    "`parse(*args)` changes"
)]
#[case::identifier(
    "impact: removed _check_size is gone",
    ImpactKind::Removed,
    "_check_size is gone"
)]
#[case::dunder(
    "impact: api __init__ takes a mode",
    ImpactKind::Api,
    "__init__ takes a mode"
)]
#[case::kind_in_backticks(
    "impact: `api` parse() takes a mode",
    ImpactKind::Api,
    "parse() takes a mode"
)]
#[case::as_a_tag(
    "@impact api parse() takes a mode",
    ImpactKind::Api,
    "parse() takes a mode"
)]
fn impact_lines_are_read_leniently(
    #[case] line: &str,
    #[case] kind: ImpactKind,
    #[case] evidence: &str,
) {
    let overview = parsed(&format!("@block careful A\nWhy.\n{line}\ndiff:a.rs\n"));
    assert_eq!(overview.blocks[0].impacts, vec![impact(kind, evidence)]);
    assert_eq!(overview.blocks[0].why, "Why.");
}

#[rstest]
#[case::unknown_kind("impact: dep adds serde_yaml")]
#[case::empty("impact:")]
fn an_impact_line_with_an_unknown_kind_is_dropped(#[case] line: &str) {
    let overview = parsed(&format!("@block careful A\nWhy.\n{line}\ndiff:a.rs\n"));
    assert!(overview.blocks[0].impacts.is_empty());
    assert_eq!(overview.blocks[0].why, "Why.");
}

#[rstest]
#[case::sentence("Impact on callers: none, the signature stays.")]
#[case::longer_word("Impactful: it touches every handler.")]
fn a_reason_that_starts_with_impact_stays_a_reason(#[case] line: &str) {
    let overview = parsed(&format!("@block careful A\n{line}\ndiff:a.rs\n"));
    assert!(overview.blocks[0].impacts.is_empty());
    assert_eq!(overview.blocks[0].why, line);
}

#[test]
fn a_wrapped_impact_line_continues_its_evidence() {
    let overview = parsed(
        "@block careful A\nWhy.\nimpact: api requests without a token are\nrejected unless the flag is on\ndiff:a.rs\n",
    );
    assert_eq!(
        overview.blocks[0].impacts,
        vec![impact(
            ImpactKind::Api,
            "requests without a token are rejected unless the flag is on"
        )]
    );
    assert_eq!(overview.blocks[0].why, "Why.");
}

#[test]
fn the_wrap_of_an_impact_that_was_not_kept_is_dropped() {
    let overview = parsed(
        "@block careful A\nWhy.\nimpact: api one\nimpact: api two\nmore of two\ndiff:a.rs\n",
    );
    assert_eq!(
        overview.blocks[0].impacts,
        vec![impact(ImpactKind::Api, "one")]
    );
    assert_eq!(overview.blocks[0].why, "Why.");
}

#[test]
fn with_the_module_off_impact_lines_go_but_a_reason_that_starts_with_impact_stays() {
    let text = "@block careful A\nImpact: handlers now reject unsigned tokens.\nimpact: api parse() changes\nmore of it\ndiff:a\n@block glance B\nimpact: infra CI image\ndiff:b\n";
    let off = parse(text, &with(&[Module::Hidden]), true).unwrap();
    assert_eq!(
        off.blocks[0].why,
        "Impact: handlers now reject unsigned tokens."
    );
    assert!(off.blocks.iter().all(|block| block.impacts.is_empty()));
    let on = parsed(text);
    assert_eq!(on.blocks[0].why, "");
    assert_eq!(off.blocks[1].depth, Depth::Skim);
    assert_eq!(on.blocks[1].depth, Depth::Skim);
    assert_eq!(off.has_blocks(), on.has_blocks());
}

#[test]
fn a_block_keeps_two_impacts_of_different_kinds() {
    let overview = parsed(
        "@block careful A\nWhy.\nimpact: api one\nimpact: api two\nimpact: data three\nimpact: infra four\ndiff:a.rs\n",
    );
    assert_eq!(
        overview.blocks[0].impacts,
        vec![
            impact(ImpactKind::Api, "one"),
            impact(ImpactKind::Data, "three")
        ]
    );
}

#[test]
fn an_impact_after_the_links_still_belongs_to_its_block() {
    let overview = parsed("@block careful A\nWhy.\ndiff:a.rs\nimpact: data new column\n");
    assert_eq!(
        overview.blocks[0].impacts,
        vec![impact(ImpactKind::Data, "new column")]
    );
}

#[test]
fn a_glance_block_with_an_impact_becomes_skim() {
    let overview =
        parsed("@block glance A\nimpact: infra CI image\ndiff:a\n@block glance B\ndiff:b\n");
    assert_eq!(overview.blocks[0].depth, Depth::Skim);
    assert_eq!(overview.blocks[1].depth, Depth::Glance);
}

#[rstest]
#[case::right_after("@gist Adds a column.\nimpact: data users.tier column\n")]
#[case::after_a_blank_line("@gist Adds a column.\n\nimpact: data users.tier column\n")]
fn without_blocks_impacts_belong_to_the_whole_change(#[case] text: &str) {
    let overview = parsed(text);
    assert_eq!(overview.gist.as_deref(), Some("Adds a column."));
    assert_eq!(
        overview.impacts,
        vec![impact(ImpactKind::Data, "users.tier column")]
    );
}

#[test]
fn an_impact_outside_a_block_after_the_blocks_began_is_dropped() {
    let overview = parsed(
        "@gist G.\n@block careful A\ndiff:a.rs\n@hidden gen.rs\nimpact: data x\nGenerated.\n",
    );
    assert!(overview.impacts.is_empty());
    assert!(overview.blocks[0].impacts.is_empty());
    assert_eq!(overview.hidden[0].evidence, "Generated.");
}

fn need(number: usize, what: &str) -> Need {
    Need {
        number,
        what: what.to_owned(),
    }
}

#[test]
fn the_example_connects_its_blocks() {
    let overview = parsed(EXAMPLE);
    assert!(overview.blocks[0].needs.is_empty());
    assert_eq!(
        overview.blocks[1].needs,
        vec![need(1, "reads the claims and the lifetime")]
    );
    assert_eq!(overview.blocks[1].impacts.len(), 2);
    assert_eq!(overview.blocks[2].needs.len(), 2);
    assert_eq!(
        overview.blocks[2].why,
        "Describe the behaviour of the two blocks above."
    );
    let links = overview.links();
    assert_eq!(links.users(0), [1, 2]);
    assert_eq!(links.users(1), [2]);
    assert!(links.needs(3).is_empty());
}

#[rstest]
#[case::plain("needs: 1 the `Token` type", vec![need(1, "the `Token` type")])]
#[case::code_first("needs: 1 `Token` type", vec![need(1, "`Token` type")])]
#[case::list_and_bold("- **needs:** 1 — the Token type", vec![need(1, "the Token type")])]
#[case::bold_number("needs: **1** the Token type", vec![need(1, "the Token type")])]
#[case::hash("Needs: #1: the Token type", vec![need(1, "the Token type")])]
#[case::word("needs: block 1 the Token type", vec![need(1, "the Token type")])]
#[case::brackets("needs: [1] the Token type", vec![need(1, "the Token type")])]
#[case::as_a_tag("@needs 1 the Token type", vec![need(1, "the Token type")])]
#[case::several("needs: 1, 2 both types", vec![need(1, "both types"), need(2, "both types")])]
#[case::several_words("needs: 1 and 2 both types", vec![need(1, "both types"), need(2, "both types")])]
#[case::word_in_brackets("needs: [block 1] the Token type", vec![need(1, "the Token type")])]
#[case::word_for_several("needs: blocks 1 and 2 both types", vec![need(1, "both types"), need(2, "both types")])]
#[case::a_tag_as_the_word("needs: @block 1 the Token type", vec![need(1, "the Token type")])]
#[case::comma_and("needs: 1, 2, and 3 types", vec![need(1, "types"), need(2, "types"), need(3, "types")])]
#[case::several_bold("needs: **1**, **2** both types", vec![need(1, "both types"), need(2, "both types")])]
#[case::several_without_spaces("needs: 1,2 both types", vec![need(1, "both types"), need(2, "both types")])]
#[case::counted_word_in_the_reason("needs: 1 and 2-way sync", vec![need(1, "and 2-way sync")])]
#[case::and_in_the_reason("needs: 1 and its tests", vec![need(1, "and its tests")])]
#[case::comma_and_in_the_reason("needs: 1, and its tests", vec![need(1, "and its tests")])]
#[case::comma_in_the_reason("needs: 1, the Token type", vec![need(1, "the Token type")])]
#[case::number_in_the_reason("needs: 1 2 new fields", vec![need(1, "2 new fields")])]
#[case::no_reason("needs: 1", vec![need(1, "")])]
fn needs_lines_are_read_leniently(#[case] line: &str, #[case] expected: Vec<Need>) {
    let overview = parsed(&format!("@block careful A\nWhy.\n{line}\ndiff:a.rs\n"));
    assert_eq!(overview.blocks[0].needs, expected);
    assert_eq!(overview.blocks[0].why, "Why.");
}

#[rstest]
#[case::none("needs: none")]
#[case::empty("needs:")]
#[case::title("needs: New token type")]
#[case::not_a_number("needs: 3rd party crate")]
#[case::counted_word("needs: 3-way merge helper")]
#[case::version("needs: 2.5 of the protocol")]
#[case::huge("needs: 99999999999999999999999 x")]
fn a_needs_line_without_a_block_number_is_dropped(#[case] line: &str) {
    let overview = parsed(&format!("@block careful A\nWhy.\n{line}\ndiff:a.rs\n"));
    assert!(overview.blocks[0].needs.is_empty());
    assert_eq!(overview.blocks[0].why, "Why.");
}

#[rstest]
#[case::first("")]
#[case::after_an_impact("impact: api changes the response\n")]
#[case::after_a_need("needs: 1 x\n")]
#[case::after_a_repeated_need("needs: 1 x\nneeds: 1 y\n")]
fn a_reason_after_an_empty_needs_line_is_kept(#[case] before: &str) {
    let overview = parsed(&format!(
        "@block careful A\n{before}needs: none\nHolds the claims.\ndiff:a.rs\n"
    ));
    let block = &overview.blocks[0];
    assert_eq!(block.why, "Holds the claims.");
    assert!(
        block
            .impacts
            .iter()
            .all(|i| i.evidence == "changes the response")
    );
    assert!(block.needs.iter().all(|need| need.what == "x"));
}

#[test]
fn a_reason_after_an_empty_impact_line_does_not_join_the_need() {
    let overview = parsed(
        "@block careful A\nneeds: 1 the claims\nimpact: none\nHolds the state.\ndiff:a.rs\n",
    );
    assert_eq!(overview.blocks[0].why, "Holds the state.");
    assert_eq!(overview.blocks[0].needs, vec![need(1, "the claims")]);
}

#[rstest]
#[case::the_block_has_no_reason_yet("", "Holds the state.", "")]
#[case::the_block_has_its_reason("Why.\n", "Why.", "Holds the state.")]
fn the_line_after_a_bare_number_goes_where_a_reason_is_missing(
    #[case] before: &str,
    #[case] why: &str,
    #[case] what: &str,
) {
    let overview = parsed(&format!(
        "@block careful A\n{before}needs: 1\nHolds the state.\ndiff:a.rs\n"
    ));
    assert_eq!(overview.blocks[0].why, why);
    assert_eq!(overview.blocks[0].needs, vec![need(1, what)]);
}

#[rstest]
#[case::plain("@block A\nneeds: 1 x", true)]
#[case::list_and_bold("@block A\n - **Needs:** 1 x", true)]
#[case::none("@block A\nneeds: none", false)]
#[case::prose("Needs a careful look.", false)]
fn a_text_with_needs_is_found_as_leniently_as_it_is_read(#[case] text: &str, #[case] found: bool) {
    assert_eq!(has_needs(text), found);
}

#[test]
fn a_later_line_gives_the_reason_a_bare_number_lacks() {
    let overview = parsed(
        "@block careful A\nneeds: 1, 2\nneeds: 1 the claims\nand the lifetime\nneeds: 1 again\ndiff:a.rs\n",
    );
    assert_eq!(
        overview.blocks[0].needs,
        vec![need(2, ""), need(1, "the claims and the lifetime")]
    );
}

#[test]
fn a_reason_that_starts_with_needs_stays_a_reason() {
    let line = "Needs a careful look: 1 lock guards both maps.";
    let overview = parsed(&format!("@block careful A\n{line}\ndiff:a.rs\n"));
    assert!(overview.blocks[0].needs.is_empty());
    assert_eq!(overview.blocks[0].why, line);
}

#[test]
fn a_wrapped_needs_line_continues_every_need_of_the_line() {
    let overview = parsed(
        "@block careful A\nneeds: 1 one\nneeds: 2, 3 the claims\nand the lifetime\nneeds: 3 again\nmore\ndiff:a.rs\nneeds: 4 after the links\n",
    );
    assert_eq!(
        overview.blocks[0].needs,
        vec![
            need(1, "one"),
            need(2, "the claims and the lifetime"),
            need(3, "the claims and the lifetime"),
            need(4, "after the links"),
        ]
    );
    assert_eq!(overview.blocks[0].why, "");
}

#[test]
fn with_the_needs_module_off_the_lines_go_with_their_wrap() {
    let text = "@block careful A\nWhy.\nneeds: 1 the claims\nand the lifetime\ndiff:a.rs\n";
    let off = parse(text, &with(&[Module::Impact]), true).unwrap();
    assert!(off.blocks[0].needs.is_empty());
    assert_eq!(off.blocks[0].why, "Why.");
}

#[test]
fn only_needs_of_an_earlier_shown_block_with_a_reason_become_links() {
    let overview = parsed(
        "@block careful A\nneeds: 1 itself\nneeds: 2 later\ndiff:a.rs\n@block careful B\nneeds: 1\ndiff:gone.rs\n@block careful C\nneeds: 0 none\nneeds: 1 a\nneeds: 2 b\nneeds: 9 far\ndiff:c.rs\n",
    );
    let links = overview.links();
    assert!(links.needs(0).is_empty());
    assert!(links.needs(1).is_empty());
    assert_eq!(links.needs(2), [(0, "a".to_owned()), (1, "b".to_owned())]);
    let files = [input("a.rs", vec![]), input("c.rs", vec![])];
    let audit = audit(&overview, &files);
    assert_eq!(audit.empty_blocks, vec![1]);
    let shown: Vec<usize> = audit.layout.blocks.iter().map(|b| b.block).collect();
    assert_eq!(overview.links_among(&shown).needs(1), [(0, "a".to_owned())]);
    assert_eq!(
        audit.dropped_needs,
        vec![
            (0, need(1, "itself")),
            (0, need(2, "later")),
            (2, need(0, "none")),
            (2, need(2, "b")),
            (2, need(9, "far")),
        ]
    );
}

#[test]
fn a_custom_label_is_read_like_a_builtin_one() {
    let format = Format {
        custom: vec![custom("perf"), custom("i18n")],
        ..Format::default()
    };
    let text = "@block careful A\nWhy.\nimpact: Perf the hot loop allocates\nimpact: i18n new strings\ndiff:a.rs\n@block glance B\nimpact: perf cache size\ndiff:b.rs\n";
    let overview = parse(text, &format, true).unwrap();
    assert_eq!(
        overview.blocks[0].impacts,
        vec![
            labelled("perf", "the hot loop allocates"),
            labelled("i18n", "new strings")
        ]
    );
    assert_eq!(overview.blocks[0].why, "Why.");
    assert_eq!(overview.blocks[1].depth, Depth::Skim);
    assert!(parsed(text).blocks[0].impacts.is_empty());
}

#[test]
fn a_dormant_label_is_dropped_even_with_the_impact_part_off() {
    let text = "@block glance A\nWhy.\nimpact: perf slower loop\nmore of it\ndiff:a.rs\n";
    let dormant = Format {
        kinds: Vec::new(),
        dormant: vec!["perf".to_owned()],
        ..Format::default()
    };
    let overview = parse(text, &dormant, true).unwrap();
    assert!(overview.blocks[0].impacts.is_empty());
    assert_eq!(overview.blocks[0].why, "Why.");
    assert_eq!(overview.blocks[0].depth, Depth::Skim);
    let forgotten = Format {
        kinds: Vec::new(),
        ..Format::default()
    };
    assert_eq!(
        parse(text, &forgotten, true).unwrap().blocks[0].why,
        "Why. impact: perf slower loop more of it"
    );
    assert!(dormant.prompted().dormant.is_empty());
}

#[test]
fn a_disabled_label_is_dropped_and_the_rest_stay() {
    let format = Format {
        kinds: vec![ImpactKind::Data],
        ..Format::default()
    };
    let text = "@block glance A\nWhy.\nimpact: api one\nmore of one\nimpact: data two\ndiff:a.rs\n";
    let overview = parse(text, &format, true).unwrap();
    assert_eq!(
        overview.blocks[0].impacts,
        vec![impact(ImpactKind::Data, "two")]
    );
    assert_eq!(overview.blocks[0].why, "Why.");
    assert_eq!(overview.blocks[0].depth, Depth::Skim);
}

#[test]
fn without_any_label_the_impact_module_is_off() {
    let format = Format {
        kinds: Vec::new(),
        ..Format::default()
    };
    assert!(!format.impacts());
    assert!(!format.has(Module::Impact));
    assert!(format.has(Module::Hidden));
    let text = "@block careful A\nImpact: callers keep working.\nimpact: dep serde\ndiff:a.rs\n";
    let overview = parse(text, &format, true).unwrap();
    assert_eq!(
        overview.blocks[0].why,
        "Impact: callers keep working. impact: dep serde"
    );
}

#[rstest]
#[case::short("perf", true)]
#[case::digits("i18n", true)]
#[case::longest("abcdefghijklmnop", true)]
#[case::too_long("abcdefghijklmnopq", false)]
#[case::empty("", false)]
#[case::upper("Perf", false)]
#[case::leading_digit("1x", false)]
#[case::dash("hot-path", false)]
#[case::cyrillic("перф", false)]
fn label_ids_are_short_latin_words(#[case] id: &str, #[case] valid: bool) {
    assert_eq!(label_id_valid(id), valid);
}

#[rstest]
#[case::builtin("api", true)]
#[case::alias("config", true)]
#[case::alias_removal("removal", true)]
#[case::free("perf", false)]
fn builtin_keywords_and_aliases_are_reserved(#[case] id: &str, #[case] reserved: bool) {
    assert_eq!(label_id_reserved(id), reserved);
}

#[test]
fn a_disabled_module_still_closes_the_block_before_it() {
    let text = "@block careful A\nWhy.\ndiff:a.rs\n@hidden gen.rs\nGenerated.\ndiff:b.rs\n";
    let overview = parse(text, &with(&[]), true).unwrap();
    assert_eq!(overview.blocks[0].links, vec![link("a.rs")]);
}

#[rstest]
#[case::plain_markdown(
    "## Overview\n\nThis change moves sessions.\n\n1. Read [token](diff:a.rs).\n"
)]
#[case::only_modules("@hidden gen.rs\nGenerated.\n")]
#[case::empty("")]
fn a_text_without_gist_and_blocks_is_markdown(#[case] text: &str) {
    assert_eq!(parse(text, &with(ALL), true), None);
}

#[test]
fn a_hidden_entry_keeps_one_line_of_evidence_and_reads_a_link_header() {
    let overview = parsed(
        "@gist G.\n@hidden [schema](diff:src/gen/schema.rs)\nGenerated from proto.\npattern: src/gen/**\nLet me know if you need more.\n",
    );
    assert_eq!(overview.hidden[0].path, "src/gen/schema.rs");
    assert_eq!(overview.hidden[0].evidence, "Generated from proto.");
    assert_eq!(overview.hidden[0].pattern, "src/gen/**");
}

#[test]
fn a_hidden_entry_without_a_pattern_hides_the_exact_path() {
    let overview = parsed("@gist G.\n@hidden src/gen/[id].rs\nGenerated.\n");
    assert_eq!(overview.hidden[0].pattern, "/src/gen/\\[id\\].rs");
}

#[test]
fn modules_are_enabled_unless_listed() {
    assert_eq!(Module::enabled(&[]), ALL);
    assert_eq!(
        Module::enabled(&["hidden".to_owned()]),
        vec![Module::Impact, Module::Needs]
    );
    assert_eq!(
        Module::enabled(&["hidden".to_owned(), " impact ".to_owned()]),
        vec![Module::Needs]
    );
    assert_eq!(Module::enabled(&["future".to_owned()]), ALL);
}

fn run(old: (u32, u32), new: (u32, u32)) -> Change {
    Change {
        first: LineKind::Added { new: new.0 },
        anchor: LineKind::Added { new: new.0 },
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

fn input(path: &str, runs: Vec<Change>) -> FileInput {
    let added = runs.iter().map(|run| run.new.len).sum::<u32>().max(1);
    let removed = runs.iter().map(|run| run.old.len).sum::<u32>();
    FileInput {
        path: path.to_owned(),
        old_path: None,
        runs,
        added,
        removed,
        hidden: false,
        deleted: false,
    }
}

fn block(depth: Depth, links: Vec<Link>) -> Block {
    Block {
        depth,
        title: None,
        why: String::new(),
        impacts: Vec::new(),
        needs: Vec::new(),
        links,
    }
}

fn overview(blocks: Vec<Block>) -> Overview {
    Overview {
        gist: Some("G".to_owned()),
        impacts: Vec::new(),
        blocks,
        hidden: Vec::new(),
    }
}

type Placed = (usize, Vec<(usize, Vec<usize>)>);

fn placed(layout: &Layout) -> Vec<Placed> {
    layout
        .blocks
        .iter()
        .map(|block| {
            (
                block.block,
                block
                    .files
                    .iter()
                    .map(|placement| (placement.file, placement.runs.clone()))
                    .collect(),
            )
        })
        .collect()
}

fn rest(layout: &Layout) -> Vec<(usize, Vec<usize>)> {
    layout
        .rest
        .iter()
        .map(|placement| (placement.file, placement.runs.clone()))
        .collect()
}

fn two_runs() -> Vec<Change> {
    vec![run((10, 2), (10, 3)), run((40, 0), (41, 5))]
}

#[test]
fn a_range_beats_a_file_and_a_file_beats_a_folder() {
    let files = vec![
        input("src/a.rs", two_runs()),
        input("src/b.rs", vec![run((1, 1), (1, 1))]),
    ];
    let layout = resolve(
        &overview(vec![
            block(Depth::Glance, vec![folder("src")]),
            block(Depth::Careful, vec![link("src/a.rs")]),
            block(Depth::Careful, vec![ranged("src/a.rs", Side::New, 41, 41)]),
        ]),
        &files,
    );
    assert_eq!(
        placed(&layout),
        vec![
            (0, vec![(1, vec![0])]),
            (1, vec![(0, vec![0])]),
            (2, vec![(0, vec![1])]),
        ]
    );
    assert!(layout.rest.is_empty());
}

#[test]
fn equal_precision_goes_to_the_earlier_block() {
    let files = vec![input("a.rs", two_runs())];
    let layout = resolve(
        &overview(vec![
            block(Depth::Careful, vec![link("a.rs")]),
            block(Depth::Careful, vec![link("a.rs")]),
        ]),
        &files,
    );
    assert_eq!(placed(&layout), vec![(0, vec![(0, vec![0, 1])])]);
}

#[rstest]
#[case::touches_the_added_lines(Side::New, 12, 20, vec![0])]
#[case::touches_a_pure_deletion_point_from_above(Side::New, 25, 30, vec![1])]
#[case::touches_a_pure_deletion_point_inside(Side::New, 31, 35, vec![1])]
#[case::misses_a_pure_deletion_point(Side::New, 32, 35, vec![])]
#[case::touches_the_removed_lines(Side::Old, 31, 31, vec![1])]
#[case::touches_a_pure_addition_point(Side::Old, 8, 9, vec![0])]
#[case::misses(Side::New, 50, 60, vec![])]
fn a_range_takes_the_runs_it_touches(
    #[case] side: Side,
    #[case] first: u32,
    #[case] last: u32,
    #[case] runs: Vec<usize>,
) {
    let changes = vec![run((10, 0), (10, 3)), run((30, 2), (31, 0))];
    let files = vec![input("a.rs", changes)];
    let layout = resolve(
        &overview(vec![block(
            Depth::Careful,
            vec![ranged("a.rs", side, first, last)],
        )]),
        &files,
    );
    let taken: Vec<usize> = layout
        .blocks
        .first()
        .map(|block| block.files[0].runs.clone())
        .unwrap_or_default();
    assert_eq!(taken, runs);
    let left: Vec<usize> = (0..2).filter(|r| !runs.contains(r)).collect();
    if left.is_empty() {
        assert!(layout.rest.is_empty());
    } else {
        assert_eq!(rest(&layout), vec![(0, left)]);
    }
}

#[test]
fn a_file_without_runs_is_one_atom() {
    let mut binary = input("logo.png", Vec::new());
    binary.added = 0;
    let files = vec![binary, input("a.rs", two_runs())];
    let layout = resolve(
        &overview(vec![block(
            Depth::Glance,
            vec![ranged("logo.png", Side::New, 1, 2)],
        )]),
        &files,
    );
    assert_eq!(placed(&layout), vec![(0, vec![(0, vec![])])]);
    assert_eq!(rest(&layout), vec![(1, vec![0, 1])]);
}

#[test]
fn a_link_finds_the_old_path_and_both_entries_of_a_path() {
    let mut renamed = input("src/new.rs", vec![run((1, 1), (1, 1))]);
    renamed.old_path = Some("src/old.rs".to_owned());
    let mut moved = input("lib/old.rs", vec![run((1, 1), (1, 1))]);
    moved.old_path = Some("legacy/old.rs".to_owned());
    let files = vec![
        renamed,
        moved,
        input("link", vec![run((1, 1), (1, 0))]),
        input("link", vec![run((1, 0), (1, 1))]),
    ];
    let layout = resolve(
        &overview(vec![
            block(Depth::Careful, vec![link("src/old.rs"), link("link")]),
            block(Depth::Careful, vec![folder("legacy")]),
        ]),
        &files,
    );
    assert_eq!(
        placed(&layout),
        vec![
            (0, vec![(0, vec![0]), (2, vec![0]), (3, vec![0])]),
            (1, vec![(1, vec![0])]),
        ]
    );
    assert!(layout.rest.is_empty());
}

#[test]
fn the_current_name_wins_over_another_files_old_name() {
    let mut renamed = input("b.rs", vec![run((1, 1), (1, 1))]);
    renamed.old_path = Some("a.rs".to_owned());
    let files = vec![renamed, input("a.rs", vec![run((1, 1), (1, 1))])];
    let layout = resolve(
        &overview(vec![block(Depth::Careful, vec![link("a.rs")])]),
        &files,
    );
    assert_eq!(placed(&layout), vec![(0, vec![(1, vec![0])])]);
}

#[test]
fn a_folder_matches_by_the_old_path_and_without_a_slash() {
    let mut moved = input("new/x.rs", vec![run((1, 1), (1, 1))]);
    moved.old_path = Some("old/x.rs".to_owned());
    let files = vec![moved, input("src/handlers/a.rs", vec![run((1, 1), (1, 1))])];
    let layout = resolve(
        &overview(vec![
            block(Depth::Glance, vec![link("old")]),
            block(Depth::Glance, vec![link("src/handlers")]),
        ]),
        &files,
    );
    assert_eq!(
        placed(&layout),
        vec![(0, vec![(0, vec![0])]), (1, vec![(1, vec![0])])]
    );
}

#[test]
fn a_block_without_atoms_disappears_and_a_missed_file_is_not_in_it() {
    let files = vec![
        input("a.rs", two_runs()),
        input("b.rs", vec![run((1, 1), (1, 1))]),
    ];
    let layout = resolve(
        &overview(vec![
            block(
                Depth::Careful,
                vec![link("a.rs"), ranged("b.rs", Side::New, 90, 99)],
            ),
            block(Depth::Careful, vec![link("missing.rs")]),
            block(Depth::Careful, vec![link("a.rs")]),
        ]),
        &files,
    );
    assert_eq!(placed(&layout), vec![(0, vec![(0, vec![0, 1])])]);
    assert_eq!(rest(&layout), vec![(1, vec![0])]);
}

#[test]
fn hidden_files_are_not_laid_out() {
    let mut generated = input("gen/schema.rs", vec![run((1, 1), (1, 1))]);
    generated.hidden = true;
    let files = vec![generated, input("a.rs", two_runs())];
    let layout = resolve(
        &overview(vec![block(
            Depth::Careful,
            vec![link("gen/schema.rs"), link("a.rs")],
        )]),
        &files,
    );
    assert_eq!(placed(&layout), vec![(0, vec![(1, vec![0, 1])])]);
    assert!(layout.rest.is_empty());
    assert_eq!(layout.hidden, vec![0]);
}

#[test]
fn deleted_files_no_block_claims_are_laid_out_on_their_own() {
    let mut gone = input("old/a.rs", vec![run((1, 40), (0, 0))]);
    gone.deleted = true;
    let mut kept = input("old/b.rs", vec![run((1, 10), (0, 0))]);
    kept.deleted = true;
    let files = vec![gone, kept, input("src/c.rs", two_runs())];
    let layout = resolve(
        &overview(vec![block(
            Depth::Careful,
            vec![link("old/b.rs"), ranged("src/c.rs", Side::New, 10, 12)],
        )]),
        &files,
    );
    assert_eq!(placed(&layout), vec![(0, vec![(1, vec![0]), (2, vec![0])])]);
    let deleted: Vec<(usize, Vec<usize>)> = layout
        .deleted
        .iter()
        .map(|placement| (placement.file, placement.runs.clone()))
        .collect();
    assert_eq!(deleted, vec![(0, vec![0])]);
    assert_eq!(rest(&layout), vec![(2, vec![1])]);
    assert_every_run_once(&layout, &files);
}

#[rstest]
#[case::mixed_folder(vec![("old/a.rs", true), ("old/b.rs", false)], vec![1], vec![0])]
#[case::deleted_folder(vec![("old/a.rs", true), ("old/c.rs", true)], vec![0, 1], vec![])]
fn a_folder_link_takes_deleted_files_only_when_it_holds_nothing_else(
    #[case] given: Vec<(&str, bool)>,
    #[case] in_block: Vec<usize>,
    #[case] deleted: Vec<usize>,
) {
    let files: Vec<FileInput> = given
        .iter()
        .map(|(path, gone)| {
            let mut file = input(path, vec![run((1, 5), (1, 1))]);
            file.deleted = *gone;
            file
        })
        .collect();
    let layout = resolve(
        &overview(vec![block(Depth::Glance, vec![folder("old")])]),
        &files,
    );
    let claimed: Vec<usize> = layout
        .blocks
        .iter()
        .flat_map(|block| &block.files)
        .map(|placement| placement.file)
        .collect();
    let listed: Vec<usize> = layout
        .deleted
        .iter()
        .map(|placement| placement.file)
        .collect();
    assert_eq!((claimed, listed), (in_block, deleted));
    assert_every_run_once(&layout, &files);
}

#[test]
fn sizes_come_from_the_atoms() {
    let big = vec![run((1, 100), (1, 130))];
    let files: Vec<FileInput> = (0..3)
        .map(|ix| input(&format!("f{ix}.rs"), big.clone()))
        .collect();
    let layout = resolve(
        &overview(vec![
            block(Depth::Careful, vec![link("f0.rs")]),
            block(Depth::Glance, vec![link("f1.rs"), link("f2.rs")]),
        ]),
        &files,
    );
    assert_eq!(layout.blocks[0].lines(), 230);
    assert_eq!(
        (layout.blocks[0].added, layout.blocks[0].removed),
        (130, 100)
    );
    assert_eq!(layout.blocks[1].lines(), 460);
}

fn patch(files: &[(&str, &str)]) -> String {
    let mut out = String::new();
    for (path, ops) in files {
        let old = ops.chars().filter(|op| *op != '+').count();
        let new = ops.chars().filter(|op| *op != '-').count();
        out.push_str(&format!(
            "diff --git a/{path} b/{path}\n--- a/{path}\n+++ b/{path}\n@@ -1,{old} +1,{new} @@\n"
        ));
        for (ix, op) in ops.chars().enumerate() {
            let prefix = if op == '.' { ' ' } else { op };
            out.push_str(&format!("{prefix}line {ix}\n"));
        }
    }
    out
}

fn inputs_of(files: &[(&str, &str)]) -> Vec<FileInput> {
    let maps = line_maps(&patch(files));
    files
        .iter()
        .zip(maps)
        .map(|((path, _), map)| input(path, map.changes().to_vec()))
        .collect()
}

fn assert_every_run_once(layout: &Layout, files: &[FileInput]) {
    let mut seen: HashSet<(usize, Option<usize>)> = HashSet::new();
    let all = layout
        .blocks
        .iter()
        .flat_map(|block| &block.files)
        .chain(&layout.deleted)
        .chain(&layout.rest);
    for placement in all {
        if placement.runs.is_empty() {
            assert!(seen.insert((placement.file, None)), "{placement:?} twice");
        }
        for &run in &placement.runs {
            assert!(
                seen.insert((placement.file, Some(run))),
                "{placement:?} twice"
            );
        }
    }
    for (ix, file) in files.iter().enumerate().filter(|(_, f)| !f.hidden) {
        if file.runs.is_empty() {
            assert!(seen.contains(&(ix, None)), "file {ix} is nowhere");
        }
        for run in 0..file.runs.len() {
            assert!(
                seen.contains(&(ix, Some(run))),
                "run {run} of file {ix} is nowhere"
            );
        }
    }
}

#[rstest]
#[case::one_file(&[("src/a.rs", ".-+..+..--.+")])]
#[case::several(&[("src/a.rs", "-+.."), ("src/b.rs", "..++"), ("tests/t.rs", "+++")])]
#[case::deletions_only(&[("src/a.rs", "--..--"), ("src/c/d.rs", ".-.")])]
#[case::mixed(&[("src/a.rs", "+.-.+.-"), ("src/handlers/x.rs", ".+."), ("README", "-")])]
fn every_run_lands_in_exactly_one_place(#[case] files: &[(&str, &str)]) {
    let inputs = inputs_of(files);
    let blocks = vec![
        block(Depth::Careful, vec![ranged("src/a.rs", Side::New, 1, 3)]),
        block(
            Depth::Careful,
            vec![ranged("src/a.rs", Side::Old, 2, 6), link("src/b.rs")],
        ),
        block(Depth::Skim, vec![link("tests/t.rs"), link("src/a.rs")]),
        block(Depth::Glance, vec![folder("src")]),
    ];
    let layout = resolve(&overview(blocks), &inputs);
    assert_every_run_once(&layout, &inputs);
    let none = resolve(&overview(Vec::new()), &inputs);
    assert_every_run_once(&none, &inputs);
}

#[test]
fn a_new_patch_is_laid_out_again() {
    let blocks = vec![block(Depth::Careful, vec![ranged("a.rs", Side::New, 1, 2)])];
    let before = resolve(&overview(blocks.clone()), &inputs_of(&[("a.rs", "+....+")]));
    assert_eq!(placed(&before), vec![(0, vec![(0, vec![0])])]);
    assert_eq!(rest(&before), vec![(0, vec![1])]);
    let after = resolve(&overview(blocks), &inputs_of(&[("a.rs", "..+...")]));
    assert!(after.blocks.is_empty());
    assert_eq!(rest(&after), vec![(0, vec![0])]);
}

#[rstest]
#[case::small(vec![10, 20], true)]
#[case::at_the_limits(vec![25; 8].into_iter().map(|l| l + 3).collect(), true)]
#[case::too_many_lines(vec![200, 26], false)]
#[case::too_many_files(vec![1; 9], false)]
#[case::nothing(vec![], true)]
fn the_threshold_is_one_block_with_tolerance(#[case] lines: Vec<u32>, #[case] fits: bool) {
    assert_eq!(fits_one_block(lines), fits);
}

#[rstest]
#[case::none("@gist G.\n", false)]
#[case::one("@gist G.\n@block careful A\ndiff:a\n@block glance B\ndiff:b\n", false)]
#[case::two("@block careful A\ndiff:a\n@block skim B\ndiff:b\n", true)]
fn blocks_need_two_substantive_ones(#[case] text: &str, #[case] has: bool) {
    assert_eq!(parsed(text).has_blocks(), has);
}

fn candidate(path: &str, pattern: &str) -> HiddenCandidate {
    HiddenCandidate {
        path: path.to_owned(),
        evidence: String::new(),
        pattern: pattern.to_owned(),
    }
}

const FILES: &[(&str, bool)] = &[
    ("src/gen/schema.rs", false),
    ("src/gen/types.rs", false),
    ("src/main.rs", false),
    ("vendor/lib.rs", true),
];

#[rstest]
#[case::hides_two(candidate("src/gen/schema.rs", "src/gen/**"), HiddenCheck::Hides(2))]
#[case::exact_path(
    candidate("src/gen/schema.rs", "/src/gen/schema.rs"),
    HiddenCheck::Hides(1)
)]
#[case::negation(candidate("src/gen/schema.rs", "!src/gen/**"), HiddenCheck::Refused)]
#[case::alternation(
    candidate("src/gen/schema.rs", "{src/gen/schema.rs,**/auth/**}"),
    HiddenCheck::Refused
)]
#[case::misses_its_path(candidate("src/gen/schema.rs", "*.go"), HiddenCheck::Refused)]
#[case::path_outside(candidate("src/other.rs", "src/**"), HiddenCheck::Refused)]
#[case::hides_everything(candidate("src/main.rs", "*.rs"), HiddenCheck::Refused)]
#[case::already_hidden(candidate("vendor/lib.rs", "vendor/"), HiddenCheck::Hidden)]
#[case::empty(candidate("src/gen/schema.rs", "  "), HiddenCheck::Refused)]
fn hidden_patterns_are_checked(#[case] candidate: HiddenCandidate, #[case] expected: HiddenCheck) {
    assert_eq!(check_hidden(&candidate, FILES), expected);
}

#[test]
fn match_files_prefers_the_current_path_and_keeps_every_entry() {
    let files = [
        ("a.rs", Some("old.rs")),
        ("old.rs", Some("older.rs")),
        ("same", Some("same")),
        ("same", Some("same")),
    ];
    assert_eq!(match_files(files, "old.rs"), vec![1]);
    assert_eq!(match_files(files, "older.rs"), vec![1]);
    assert_eq!(match_files(files, "same"), vec![2, 3]);
    assert_eq!(match_files(files, "none"), Vec::<usize>::new());
}

#[rstest]
#[case::plain("@ok", true)]
#[case::spaced("\n  @OK. \n", true)]
#[case::fenced("```\n@ok\n```\n", true)]
#[case::formatted("- **`@ok`**!", true)]
#[case::with_overview("@ok\n@gist Something.\n", false)]
#[case::with_comment("@ok looks good", false)]
#[case::empty("   \n", false)]
fn ok_confirmation_recognizes_a_single_ok_token(#[case] text: &str, #[case] expected: bool) {
    assert_eq!(is_ok(text), expected);
}

#[test]
fn audit_reports_empty_blocks_and_unmatched_links() {
    let files = vec![
        input("a.rs", two_runs()),
        input("b.rs", vec![run((1, 1), (1, 1))]),
    ];
    let ov = overview(vec![
        block(
            Depth::Careful,
            vec![
                link("a.rs"),
                ranged("b.rs", Side::New, 90, 99),
                ranged("b.rs", Side::New, 90, 99),
            ],
        ),
        block(Depth::Careful, vec![link("missing.rs")]),
        block(Depth::Careful, vec![link("a.rs")]),
    ]);
    let report = audit(&ov, &files);
    assert_eq!(report.layout, resolve(&ov, &files));
    assert_eq!(report.empty_blocks, vec![1, 2]);
    assert_eq!(
        report.unmatched_links,
        vec![ranged("b.rs", Side::New, 90, 99), link("missing.rs")]
    );
}

#[test]
fn audit_reports_hidden_links_as_unmatched() {
    let mut hidden = input("gen/schema.rs", vec![run((1, 1), (1, 1))]);
    hidden.hidden = true;
    let files = vec![hidden, input("a.rs", two_runs())];
    let ov = overview(vec![
        block(Depth::Careful, vec![link("gen/schema.rs")]),
        block(Depth::Careful, vec![link("a.rs")]),
    ]);
    let report = audit(&ov, &files);
    assert_eq!(report.empty_blocks, vec![0]);
    assert_eq!(report.unmatched_links, vec![link("gen/schema.rs")]);
}

#[test]
fn link_format_encodes_files_ranges_and_folders() {
    assert_eq!(link("src/my file.rs").format(), "diff:src/my%20file.rs");
    assert_eq!(
        ranged("a.rs", Side::New, 10, 20).format(),
        "diff:a.rs#R10-R20"
    );
    assert_eq!(ranged("a.rs", Side::Old, 7, 7).format(), "diff:a.rs#L7");
    assert_eq!(folder("src/auth").format(), "diff:src/auth/");
    assert_eq!(
        Link {
            path: "src/auth/".into(),
            range: Some((Side::New, 1, 5)),
            folder: true,
        }
        .format(),
        "diff:src/auth/"
    );
}
