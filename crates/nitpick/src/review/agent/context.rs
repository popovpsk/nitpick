use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use ::agent::brief::{self, Brief};
use forge::ForgeKind;
use git_repo::{ChangeStatus, DiffOptions, Repo};
use review_core::overview::{self, Format};
use review_core::{FileStatus, Side};
use ui_resources::i18n::Lang;

use crate::review::file_actions::checkout_of;
use crate::review::model::LoadedReview;
use crate::review::overview::{OverviewCard, StoredContext};
use crate::review::{LoadState, ReviewSource, ReviewView};

pub(in crate::review) struct ReviewContext {
    pub repo: String,
    pub key: String,
    pub head: String,
    pub local: bool,
    pub brief: Brief,
    pub overview_files: Rc<Vec<overview::FileInput>>,
    pub workdir: WorkdirPlan,
    pub stored: Option<Rc<StoredContext>>,
    pub card: Option<Rc<OverviewCard>>,
}

#[derive(Clone)]
pub(in crate::review) struct WorkdirPlan {
    pub repo: Repo,
    pub branch: Option<String>,
    pub head_sha: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Workdir {
    pub cwd: PathBuf,
    pub disk_matches_head: bool,
}

pub(super) struct FileInput {
    pub path: String,
    pub old_path: Option<String>,
    pub status: FileStatus,
    pub additions: u32,
    pub deletions: u32,
    pub binary: bool,
    pub hidden: bool,
}

pub(super) struct DiscussionInput {
    pub id: String,
    pub resolved: bool,
    pub position: Option<brief::Position>,
    pub notes: Vec<(String, String)>,
}

pub(super) struct BriefInputs {
    pub kind: brief::Kind,
    pub base_sha: Option<String>,
    pub head_sha: Option<String>,
    pub description: String,
    pub commits: Vec<brief::Commit>,
    pub files: Vec<FileInput>,
    pub discussions: Vec<DiscussionInput>,
}

pub(in crate::review) fn review_key(source: &ReviewSource) -> String {
    match source {
        ReviewSource::MergeRequest {
            forge,
            project,
            number,
        } => {
            let forge = match forge {
                ForgeKind::GitLab => "gitlab",
                ForgeKind::GitHub => "github",
            };
            format!("mr:{forge}:{project}:{number}")
        }
        ReviewSource::Branches { target, source } => format!("branches:{target}..{source}"),
        ReviewSource::WorkingTree { worktree: None } => "worktree".to_owned(),
        ReviewSource::WorkingTree {
            worktree: Some(path),
        } => format!("worktree:{}", path.to_string_lossy()),
    }
}

pub(super) fn local_head<'a>(files: impl IntoIterator<Item = (&'a str, &'a str)>) -> String {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    let mut feed = |bytes: &[u8]| {
        for byte in bytes {
            hash ^= u64::from(*byte);
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
        hash ^= 0xff;
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    };
    for (path, fingerprint) in files {
        feed(path.as_bytes());
        feed(fingerprint.as_bytes());
    }
    format!("local:{hash:016x}")
}

pub(super) fn thread_position(
    old_path: Option<&str>,
    new_path: Option<&str>,
    old_line: Option<u32>,
    new_line: Option<u32>,
) -> Option<brief::Position> {
    let (side, line) = match (new_line, old_line) {
        (Some(line), _) => (Side::New, line),
        (None, Some(line)) => (Side::Old, line),
        (None, None) => return None,
    };
    let path = match side {
        Side::New => new_path.or(old_path)?,
        Side::Old => old_path.or(new_path)?,
    };
    Some(brief::Position {
        path: path.to_owned(),
        side,
        line,
    })
}

pub(super) fn request_kind(request: &forge::Request) -> brief::Kind {
    let author = if request.author.name.is_empty() {
        request.author.username.clone()
    } else {
        request.author.name.clone()
    };
    brief::Kind::Request(brief::Request {
        kind: match request.kind {
            ForgeKind::GitLab => brief::RequestKind::MergeRequest,
            ForgeKind::GitHub => brief::RequestKind::PullRequest,
        },
        reference: request.reference(),
        title: request.title.clone(),
        url: request.web_url.clone(),
        author,
        source_branch: request.source_branch.clone(),
        target_branch: request.target_branch.clone(),
        state: match request.state {
            forge::RequestState::Open => brief::RequestState::Open,
            forge::RequestState::Merged => brief::RequestState::Merged,
            forge::RequestState::Closed => brief::RequestState::Closed,
        },
        draft: request.draft,
    })
}

pub(super) fn file_inputs(review: &LoadedReview, hidden: &[bool]) -> Vec<FileInput> {
    review
        .files
        .iter()
        .enumerate()
        .map(|(ix, file)| FileInput {
            path: file.path.to_string(),
            old_path: Some(file.old_path.to_string()),
            status: file.status,
            additions: file.additions,
            deletions: file.deletions,
            binary: file.binary,
            hidden: hidden.get(ix).copied().unwrap_or(false),
        })
        .collect()
}

pub(super) fn commit_inputs(review: &LoadedReview) -> Vec<brief::Commit> {
    review
        .commits
        .iter()
        .map(|commit| brief::Commit {
            sha: commit.sha.clone(),
            subject: commit.subject.clone(),
            author: commit.author.clone(),
        })
        .collect()
}

pub(super) fn discussion_input(
    id: &str,
    resolved: bool,
    position: Option<&forge::Position>,
    notes: Vec<(String, String)>,
) -> DiscussionInput {
    DiscussionInput {
        id: id.to_owned(),
        resolved,
        position: position.and_then(|position| {
            thread_position(
                position.old_path.as_deref(),
                position.new_path.as_deref(),
                position.old_line,
                position.new_line,
            )
        }),
        notes,
    }
}

pub(super) fn assemble(inputs: BriefInputs) -> Brief {
    let mut hidden = Vec::new();
    let mut files = Vec::with_capacity(inputs.files.len());
    for file in inputs.files {
        if file.hidden {
            hidden.push(file.path.clone());
        }
        let status = match file.status {
            FileStatus::Added => brief::Status::Added,
            FileStatus::Deleted => brief::Status::Deleted,
            FileStatus::Modified => brief::Status::Modified,
            FileStatus::Renamed => brief::Status::Renamed,
        };
        let counted = (!file.binary).then_some((file.additions, file.deletions));
        files.push(brief::File {
            old_path: file.old_path.filter(|old| *old != file.path),
            path: file.path,
            status,
            added: counted.map(|(added, _)| added),
            removed: counted.map(|(_, removed)| removed),
        });
    }
    let mut threads: Vec<brief::Thread> = inputs
        .discussions
        .into_iter()
        .map(|discussion| brief::Thread {
            id: discussion.id,
            resolved: discussion.resolved,
            position: discussion.position,
            notes: discussion
                .notes
                .into_iter()
                .map(|(author, body)| brief::Note { author, body })
                .collect(),
        })
        .collect();
    threads.sort_by_key(|thread| thread.resolved);
    Brief {
        kind: inputs.kind,
        base_sha: inputs.base_sha,
        head_sha: inputs.head_sha,
        disk_matches_head: true,
        description: inputs.description,
        commits: inputs.commits,
        files,
        hidden,
        threads,
    }
}

pub(super) fn update_delta(
    repo: &Repo,
    old_head: &str,
    new_head: &str,
    brief: &Brief,
    previous: Option<&str>,
    format: &Format,
) -> Vec<brief::File> {
    if old_head.is_empty()
        || new_head.is_empty()
        || !repo.has_commit(old_head)
        || !repo.has_commit(new_head)
    {
        return Vec::new();
    }
    let changed = match repo.changed_files(old_head, new_head, &DiffOptions::default()) {
        Ok(files) => files,
        Err(err) => {
            log::debug!("computing overview update delta {old_head}..{new_head}: {err}");
            return Vec::new();
        }
    };
    let hidden: HashSet<&str> = brief.hidden.iter().map(String::as_str).collect();
    let mut relevant: HashSet<String> = HashSet::new();
    for file in &brief.files {
        relevant.insert(file.path.clone());
        if let Some(old) = &file.old_path {
            relevant.insert(old.clone());
        }
    }
    if let Some(parsed) = previous.and_then(|text| overview::parse(text, format, true)) {
        for block in parsed.blocks {
            for link in block.links {
                if !link.folder {
                    relevant.insert(link.path);
                }
            }
        }
    }
    changed
        .into_iter()
        .filter(|file| {
            !hidden.contains(file.path.as_str())
                && (relevant.contains(&file.path)
                    || file
                        .old_path
                        .as_deref()
                        .is_some_and(|old| relevant.contains(old)))
        })
        .map(|file| brief::File {
            old_path: file.old_path.filter(|old| *old != file.path),
            path: file.path,
            status: match file.status {
                ChangeStatus::Added => brief::Status::Added,
                ChangeStatus::Deleted => brief::Status::Deleted,
                ChangeStatus::Modified => brief::Status::Modified,
                ChangeStatus::Renamed => brief::Status::Renamed,
                ChangeStatus::Copied => brief::Status::Copied,
                ChangeStatus::TypeChanged => brief::Status::TypeChanged,
            },
            added: file.additions,
            removed: file.deletions,
        })
        .collect()
}

pub(super) fn language_name(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "English",
        Lang::Ru => "Russian",
    }
}

pub(super) fn disk_matches(disk_head: Option<&str>, head_sha: Option<&str>) -> bool {
    match (disk_head, head_sha) {
        (Some(disk), Some(head)) => !head.is_empty() && disk == head,
        _ => false,
    }
}

pub(super) fn resolve_workdir(plan: &WorkdirPlan, fixed: Option<&Path>) -> Workdir {
    let cwd = match fixed {
        Some(cwd) => cwd.to_path_buf(),
        None => plan
            .branch
            .as_deref()
            .and_then(|branch| checkout_of(&plan.repo, branch))
            .unwrap_or_else(|| plan.repo.root().to_path_buf()),
    };
    let Some(head_sha) = plan.head_sha.as_deref() else {
        return Workdir {
            cwd,
            disk_matches_head: true,
        };
    };
    let disk_head = if cwd == plan.repo.root() {
        plan.repo.resolve("HEAD").ok()
    } else {
        Repo::open(&cwd)
            .and_then(|repo| repo.resolve("HEAD"))
            .inspect_err(|err| log::warn!("{}: {err}", cwd.display()))
            .ok()
    };
    Workdir {
        disk_matches_head: disk_matches(disk_head.as_deref(), Some(head_sha)),
        cwd,
    }
}

pub(in crate::review) fn review_head(view: &ReviewView) -> Option<String> {
    let review = view.review.as_deref()?;
    Some(match (&view.source, &view.mr) {
        (ReviewSource::MergeRequest { .. }, Some(mr)) => mr.refs.head_sha.clone(),
        (ReviewSource::MergeRequest { .. }, None) => return None,
        (ReviewSource::Branches { .. }, _) => review.head_sha.clone(),
        (ReviewSource::WorkingTree { .. }, _) => local_head(
            review
                .files
                .iter()
                .map(|file| (file.path.as_ref(), file.fingerprint.as_str())),
        ),
    })
}

pub(in crate::review) fn from_view(view: &ReviewView) -> Option<ReviewContext> {
    let review = view.review.as_deref()?;
    if review.commit.is_some()
        || !matches!(view.load_state, LoadState::Ready)
        || !view.overview.loaded
    {
        return None;
    }
    let (kind, head_sha, description, branch, local) = match (&view.source, &view.mr) {
        (ReviewSource::MergeRequest { .. }, Some(mr)) => {
            let request = &mr.request;
            (
                request_kind(request),
                Some(mr.refs.head_sha.clone()),
                request.description.clone().unwrap_or_default(),
                Some(request.source_branch.clone()),
                false,
            )
        }
        (ReviewSource::MergeRequest { .. }, None) => return None,
        (ReviewSource::Branches { .. }, _) => (
            brief::Kind::Branches {
                source: review.source.clone(),
                target: review.target.clone(),
            },
            Some(review.head_sha.clone()),
            String::new(),
            Some(review.source.clone()),
            false,
        ),
        (ReviewSource::WorkingTree { .. }, _) => (
            brief::Kind::Local {
                branch: Some(review.target.clone()).filter(|branch| !branch.is_empty()),
            },
            None,
            String::new(),
            None,
            true,
        ),
    };
    let head = review_head(view).unwrap_or_default();
    let files = file_inputs(review, &view.hidden_mask);
    let overview_files = Rc::new(crate::review::overview::file_inputs(
        &review.files,
        &view.hidden_mask,
    ));
    let discussions = view
        .discussions
        .iter()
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
        .collect();
    let commits = commit_inputs(review);
    let brief = assemble(BriefInputs {
        kind,
        base_sha: Some(review.base_sha.clone()),
        head_sha: head_sha.clone(),
        description,
        commits,
        files,
        discussions,
    });
    Some(ReviewContext {
        repo: view.repo.root().to_string_lossy().into_owned(),
        key: review_key(&view.source),
        head,
        local,
        brief,
        overview_files,
        workdir: WorkdirPlan {
            repo: view.working_tree_repo(),
            branch,
            head_sha,
        },
        stored: view.overview.stored.clone(),
        card: view.overview_card().map(Rc::new),
    })
}
