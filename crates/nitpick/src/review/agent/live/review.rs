use std::collections::{HashMap, HashSet};
use std::path::Path;

use ::agent::brief::{self, Brief};
use ::agent::{Event, Launch, Session, prompt};
use forge::ForgeKind;
use git_repo::Repo;
use review_core::overview::{self, FileInput, Format};
use review_core::{FileStatus, LineKind, Side, diff_link};
use rstest::rstest;

use super::super::context::{
    self, BriefInputs, Workdir, WorkdirPlan, commit_inputs, discussion_input, file_inputs,
    request_kind,
};
use super::super::links::{self, LinkPlan, Pending, PendingSelection, plan_link};
use super::super::logic::{self, Request};
use super::super::messages::{Kind, Role};
use super::{
    Check, Config, Harness, MrEntry, Report, Turn, app_settings, ask, assert_clean, block_on,
    collect, config, harnesses, marker, note_skipped, serial, shut,
};
use crate::review::DiscussionView;
use crate::review::model::{self, LoadedReview};
use crate::settings_store::Settings;

const SECTION: &str = "review";
const QUESTION: &str = "Why is this needed?";
const SELECTION_LINES: u32 = 3;

struct Mr {
    review: LoadedReview,
    brief: Brief,
    head: String,
    workdir: Workdir,
}

#[rstest]
#[case::claude("claude")]
#[case::codex("codex")]
#[case::opencode("opencode")]
#[case::deepseek("deepseek")]
#[case::pi("pi")]
#[case::antigravity("antigravity")]
#[case::hermes("hermes")]
#[case::openai("openai")]
#[case::custom("custom")]
#[ignore = "live: runs the installed harness on a real merge request; see review/agent/live/doc.md"]
fn review(#[case] case: &str) {
    let _serial = serial();
    let Some(config) = config() else {
        note_skipped(case, SECTION, "no live config");
        return;
    };
    let Some(entry) = config.mr.as_ref() else {
        note_skipped(case, SECTION, "no merge request in the live config");
        return;
    };
    let settings = app_settings();
    let found = harnesses(&config, &settings, case);
    if found.is_empty() {
        note_skipped(case, SECTION, "not in the live config");
        return;
    }
    let mr =
        load(&settings, entry).unwrap_or_else(|err| panic!("loading the merge request: {err}"));
    let mut failures = Vec::new();
    for harness in &found {
        let mut report = Report::new(harness);
        flow(harness, &config, &mr, &mut report);
        failures.extend(report.finish(SECTION));
    }
    assert_clean(&failures);
}

fn load(settings: &Settings, entry: &MrEntry) -> Result<Mr, String> {
    let kind = match entry.forge.as_str() {
        "github" => ForgeKind::GitHub,
        "gitlab" => ForgeKind::GitLab,
        other => return Err(format!("unknown forge {other}")),
    };
    let client = settings
        .forge_client(kind)
        .ok_or_else(|| format!("{} is not configured in nitpick's settings", kind.name()))?;
    let request =
        block_on(client.request(&entry.project, entry.number)).map_err(|err| err.to_string())?;
    let refs = request
        .diff_refs
        .clone()
        .ok_or_else(|| "the merge request has no diff refs yet".to_owned())?;
    let repo = Repo::open(&entry.repo).map_err(|err| err.to_string())?;
    if !refs.needed_commits().iter().all(|sha| repo.has_commit(sha)) {
        let forges = [(kind, client.base_url().to_string())];
        let remote = model::forge_remote(&repo, &forges, Some(&entry.project))
            .map(|found| found.remote)
            .or_else(|| repo.upstream_remote())
            .ok_or_else(|| "no remote to fetch the merge request from".to_owned())?;
        block_on(repo.fetch(&remote, &request.refspecs())).map_err(|err| err.to_string())?;
    }
    let resolved = model::resolve_mr_refs(&repo, &refs).map_err(|err| format!("{err:#}"))?;
    let comparison = model::comparison_for_mr(&request, &resolved);
    let review =
        model::build(&repo, comparison, None, false, false).map_err(|err| format!("{err:#}"))?;
    let discussions =
        block_on(client.discussions(&entry.project, entry.number)).unwrap_or_default();
    let brief = context::assemble(BriefInputs {
        kind: request_kind(&request),
        base_sha: Some(review.base_sha.clone()),
        head_sha: Some(resolved.head_sha.clone()),
        description: request.description.clone().unwrap_or_default(),
        commits: commit_inputs(&review),
        files: file_inputs(&review, &[]),
        discussions: discussions
            .iter()
            .filter_map(|discussion| DiscussionView::from_forge(discussion, None, false))
            .map(|discussion| {
                discussion_input(
                    &discussion.id,
                    discussion.resolved,
                    discussion.position.as_ref(),
                    discussion
                        .notes
                        .iter()
                        .map(|note| (note.author.to_string(), note.body.to_string()))
                        .collect(),
                )
            })
            .collect(),
    });
    let workdir = context::resolve_workdir(
        &WorkdirPlan {
            repo: repo.clone(),
            branch: Some(request.source_branch.clone()),
            head_sha: Some(resolved.head_sha.clone()),
        },
        None,
    );
    Ok(Mr {
        review,
        brief,
        head: resolved.head_sha,
        workdir,
    })
}

fn flow(harness: &Harness, config: &Config, mr: &Mr, report: &mut Report) {
    let language = if config.language.trim().is_empty() {
        "English"
    } else {
        config.language.trim()
    };
    let rules = prompt::instructions(
        language,
        mr.workdir.disk_matches_head,
        "",
        &Format::default(),
    );
    let limits = config.timeouts;
    let scratch_one = tempfile::tempdir().expect("a scratch folder");
    let launch = Launch {
        instructions: rules.clone(),
        ..harness.launch(&mr.workdir.cwd, scratch_one.path())
    };
    let (session, events) = match Session::start(launch) {
        Ok(started) => started,
        Err(err) => {
            report.record("overview", Err(format!("did not start: {err}")));
            return;
        }
    };
    let overview_prompt = logic::compose(
        &Request::Overview,
        &mr.brief,
        false,
        &mr.head,
        true,
        &HashMap::new(),
        None,
    );
    let overview = ask(&session, &events, &overview_prompt, limits.overview());
    report.transcript(
        "overview",
        "(the overview request with the brief)",
        &overview,
    );
    let overview_ok = overview.completed() && !overview.text.trim().is_empty();
    report.record(
        "overview",
        if overview_ok {
            format_notes(&overview.text, &mr.review)
        } else {
            Err(format!(
                "ended {} with {} chars",
                overview.describe(),
                overview.text.len()
            ))
        },
    );
    let Some(id) = overview.session().map(str::to_owned) else {
        shut(session);
        report.record(
            "restore",
            Err("no Session event in the overview turn".to_owned()),
        );
        return;
    };
    let selection = pick_selection(&mr.review, &mr.workdir.cwd);
    let question = selection.as_ref().map(|pending| {
        links::compose_question(
            &format!("{QUESTION} {}", pending.marker),
            &[Pending::Selection(pending.clone())],
        )
    });
    match &question {
        Some(question) => {
            let chat = logic::compose(
                &Request::Chat {
                    prompt: question.prompt.clone(),
                },
                &mr.brief,
                false,
                &mr.head,
                false,
                &brief::fingerprints(&mr.brief.threads),
                None,
            );
            let answer = ask(&session, &events, &chat, limits.overview());
            report.transcript("selection", &question.shown, &answer);
            report.record(
                "selection",
                if answer.completed() {
                    let path = selection
                        .as_ref()
                        .map_or("", |pending| pending.path.as_str());
                    Ok(vec![format!(
                        "mentions {path}: {}",
                        yes(answer.text.contains(path))
                    )])
                } else {
                    Err(format!("ended {}", answer.describe()))
                },
            );
        }
        None => report.skip("selection", "no added lines in a text file"),
    }
    shut(session);

    let scratch_two = tempfile::tempdir().expect("a scratch folder");
    let launch = Launch {
        instructions: rules.clone(),
        resume: Some(id.clone()),
        history: true,
        ..harness.launch(&mr.workdir.cwd, scratch_two.path())
    };
    let (session, events) = match Session::start(launch) {
        Ok(started) => started,
        Err(err) => {
            report.record("restore", Err(format!("did not start: {err}")));
            return;
        }
    };
    let restored = collect(
        &events,
        limits.turn(),
        |_| {},
        |event| matches!(event, Event::History(_) | Event::Session { .. }),
    );
    report.record(
        "restore",
        restore_check(&restored, mr, question.as_ref().map(|q| q.shown.as_str())),
    );
    let update_prompt = logic::compose(
        &Request::Update {
            old_head: mr.review.base_sha.clone(),
            previous: Some(overview.text.clone()).filter(|text| !text.trim().is_empty()),
            delta: Vec::new(),
        },
        &mr.brief,
        false,
        &mr.head,
        true,
        &HashMap::new(),
        None,
    );
    let update = ask(&session, &events, &update_prompt, limits.overview());
    report.transcript("update", "(the update request with the brief)", &update);
    report.record(
        "update",
        if update.completed() && !update.text.trim().is_empty() {
            format_notes(&update.text, &mr.review)
        } else {
            Err(format!("ended {}", update.describe()))
        },
    );
    shut(session);

    let code = format!("BLUE-{}", marker());
    let changed = prompt::instructions(
        language,
        mr.workdir.disk_matches_head,
        &format!("When the user asks for the codeword, answer with exactly: {code}"),
        &Format::default(),
    );
    let scratch_three = tempfile::tempdir().expect("a scratch folder");
    let launch = Launch {
        instructions: changed.clone(),
        resume: Some(id),
        ..harness.launch(&mr.workdir.cwd, scratch_three.path())
    };
    let (session, events) = match Session::start(launch) {
        Ok(started) => started,
        Err(err) => {
            report.record("new_instructions", Err(format!("did not start: {err}")));
            return;
        }
    };
    let chat = logic::with_updated_instructions(
        Some(&changed),
        logic::compose(
            &Request::Chat {
                prompt: "What is the codeword? Answer with the codeword only.".to_owned(),
            },
            &mr.brief,
            false,
            &mr.head,
            false,
            &brief::fingerprints(&mr.brief.threads),
            None,
        ),
    );
    let answer = ask(&session, &events, &chat, limits.overview());
    shut(session);
    report.transcript(
        "new_instructions",
        "(updated instructions + codeword question)",
        &answer,
    );
    report.record(
        "new_instructions",
        if answer.completed() {
            Ok(vec![format!(
                "codeword recalled: {}",
                yes(answer.text.contains(&code))
            )])
        } else {
            Err(format!("ended {}", answer.describe()))
        },
    );
}

fn restore_check(turn: &Turn, mr: &Mr, question: Option<&str>) -> Check {
    let Some(entries) = turn.history() else {
        return match turn.session() {
            Some(_) => Ok(vec!["no history from this harness".to_owned()]),
            None => Err(format!(
                "neither History nor Session came ({})",
                turn.describe()
            )),
        };
    };
    let rows = logic::restored(entries, "");
    let overview = rows.iter().any(|row| {
        row.role == Role::Assistant && row.kind == Kind::Overview && row.head == mr.head
    });
    if !overview {
        return Err(format!(
            "no overview row for head {} among {} rows",
            mr.head,
            rows.len()
        ));
    }
    if question.is_some() {
        let asked = rows.iter().any(|row| {
            row.role == Role::User && row.text.starts_with(QUESTION) && row.text.contains("](diff:")
        });
        if !asked {
            let users: Vec<&str> = rows
                .iter()
                .filter(|row| row.role == Role::User)
                .map(|row| row.text.as_str())
                .collect();
            return Err(format!("the selection question did not decode: {users:?}"));
        }
    }
    Ok(vec![format!(
        "{} rows from {} entries",
        rows.len(),
        entries.len()
    )])
}

fn pick_selection(review: &LoadedReview, cwd: &Path) -> Option<PendingSelection> {
    let repo = Repo::open(cwd).ok()?;
    review
        .files
        .iter()
        .filter(|file| !file.binary)
        .find_map(|file| {
            let rows = file.shown_map().rows();
            let start = rows.iter().find_map(|row| match row {
                LineKind::Added { new } => Some(*new),
                _ => None,
            })?;
            let end = (start..start + SELECTION_LINES)
                .take_while(|line| rows.contains(&LineKind::Added { new: *line }))
                .last()?;
            let bytes = repo.blob(&file.new_blob).ok()?;
            let text = String::from_utf8_lossy(&bytes);
            let lines: Vec<&str> = text.lines().collect();
            let selected = lines.get(start as usize - 1..end as usize)?.join("\n");
            Some(PendingSelection::new(
                file.path.to_string(),
                Some((Side::New, start, end)),
                &selected,
            ))
        })
}

fn format_notes(text: &str, review: &LoadedReview) -> Check {
    let Some(parsed) = overview::parse(text, &Format::default(), true) else {
        return Err("the answer is not in the overview format (it would show as markdown)".into());
    };
    let files: Vec<FileInput> = review
        .files
        .iter()
        .map(|file| FileInput {
            path: file.path.to_string(),
            old_path: (file.old_path != file.path).then(|| file.old_path.to_string()),
            runs: file.changes.clone(),
            added: file.additions,
            removed: file.deletions,
            hidden: false,
            deleted: file.status == FileStatus::Deleted,
        })
        .collect();
    let layout = overview::resolve(&parsed, &files);
    let mut seen = HashSet::new();
    let placements = layout
        .blocks
        .iter()
        .flat_map(|block| &block.files)
        .chain(&layout.deleted)
        .chain(&layout.rest);
    for placement in placements {
        let atoms: Vec<Option<usize>> = if placement.runs.is_empty() {
            vec![None]
        } else {
            placement.runs.iter().copied().map(Some).collect()
        };
        for atom in atoms {
            if !seen.insert((placement.file, atom)) {
                return Err(format!(
                    "run {atom:?} of file {} is placed twice",
                    placement.file
                ));
            }
        }
    }
    let atoms: usize = files.iter().map(|file| file.runs.len().max(1)).sum();
    if seen.len() != atoms {
        return Err(format!("{} of {atoms} runs placed", seen.len()));
    }
    let parsed_links = parsed.links();
    let links: usize = parsed.blocks.iter().map(|block| block.links.len()).sum();
    let impacts: Vec<&str> = parsed
        .impacts
        .iter()
        .chain(parsed.blocks.iter().flat_map(|block| &block.impacts))
        .map(|impact| impact.kind.as_str())
        .collect();
    let largest = layout
        .blocks
        .iter()
        .map(|block| block.lines())
        .max()
        .unwrap_or(0);
    let mut notes = vec![
        format!(
            "gist: {}, {} blocks ({} careful or skim), {links} links, {} hidden candidates",
            yes(parsed.gist.is_some()),
            parsed.blocks.len(),
            parsed.substantive_blocks(),
            parsed.hidden.len()
        ),
        format!(
            "impacts: {}",
            if impacts.is_empty() {
                "none".to_owned()
            } else {
                impacts.join(", ")
            }
        ),
        format!(
            "needs: {} written, {} usable",
            parsed
                .blocks
                .iter()
                .map(|block| block.needs.len())
                .sum::<usize>(),
            (0..parsed.blocks.len())
                .map(|ix| parsed_links.needs(ix).len())
                .sum::<usize>()
        ),
        format!(
            "laid out: {} blocks with files, the largest {largest} lines, {} deleted files on \
             their own, {} files in the rest",
            layout.blocks.len(),
            layout.deleted.len(),
            layout.rest.len()
        ),
    ];
    notes.extend(link_notes(text, review));
    Ok(notes)
}

fn link_notes(text: &str, review: &LoadedReview) -> Vec<String> {
    let targets = diff_targets(text);
    let mut parsed = 0;
    let mut found = 0;
    let mut placed = 0;
    for target in &targets {
        let Some(link) = diff_link::parse(target) else {
            continue;
        };
        parsed += 1;
        let plan = plan_link(
            &link,
            review
                .files
                .iter()
                .map(|file| (file.path.as_str(), Some(file.old_path.as_str()))),
            |file| link.locate(review.files[file].shown_map()),
        );
        if let LinkPlan::Open(target) = plan {
            found += 1;
            if target.scroll.is_some() || link.range.is_none() {
                placed += 1;
            }
        }
    }
    vec![format!(
        "diff links: {} written, {parsed} parse, {found} in the review, {placed} land on a shown line",
        targets.len()
    )]
}

fn diff_targets(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find("](") {
        let after = &rest[at + 2..];
        let end = after.find(')').unwrap_or(after.len());
        let target = &after[..end];
        if links::classify(target) == links::LinkKind::Diff {
            out.push(target);
        }
        rest = &after[end..];
    }
    out
}

fn yes(value: bool) -> &'static str {
    if value { "yes" } else { "NO" }
}
