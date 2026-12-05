use crate::error::Error;
use crate::models::{
    Approval, DiffRefs, Discussion, Draft, ForgeKind, NewPosition, Note, Position, Request,
    RequestState, User, Verdict,
};

const ISSUE_PREFIX: &str = "issue-";

pub(crate) fn gitlab_user(user: &gitlab::User) -> User {
    User {
        username: user.username.clone(),
        name: if user.name.trim().is_empty() {
            user.username.clone()
        } else {
            user.name.clone()
        },
        avatar_url: own_avatar(user.avatar_url.as_deref()),
    }
}

pub(crate) fn own_avatar(url: Option<&str>) -> Option<String> {
    let url = url?.trim();
    let host = url::Url::parse(url).ok()?.host_str()?.to_ascii_lowercase();
    let gravatar = host == "gravatar.com" || host.ends_with(".gravatar.com");
    if gravatar {
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| log::info!("avatars: not loading Gravatar pictures ({host})"));
        return None;
    }
    Some(url.to_string())
}

fn non_blank(text: Option<&str>) -> Option<String> {
    text.filter(|text| !text.trim().is_empty())
        .map(str::to_string)
}

pub(crate) fn gitlab_request(mr: &gitlab::MergeRequest) -> Request {
    Request {
        kind: ForgeKind::GitLab,
        number: mr.iid,
        title: mr.title.clone(),
        description: non_blank(mr.description.as_deref()),
        author: gitlab_user(&mr.author),
        source_branch: mr.source_branch.clone(),
        target_branch: mr.target_branch.clone(),
        web_url: mr.web_url.clone(),
        state: match mr.state.as_str() {
            "merged" => RequestState::Merged,
            "closed" => RequestState::Closed,
            _ => RequestState::Open,
        },
        draft: mr.draft,
        diff_refs: mr.diff_refs.as_ref().map(|refs| DiffRefs {
            base_sha: Some(refs.base_sha.clone()),
            start_sha: refs.start_sha.clone(),
            head_sha: refs.head_sha.clone(),
        }),
        reviewers: mr.reviewers.iter().map(gitlab_user).collect(),
        assignees: mr.assignees.iter().map(gitlab_user).collect(),
        comments: Some(mr.user_notes_count),
        created_at: mr.created_at.clone(),
        updated_at: mr.updated_at.clone(),
    }
}

pub(crate) fn gitlab_discussion(discussion: &gitlab::Discussion) -> Discussion {
    let position = discussion.position().map(|p| Position {
        base_sha: p.base_sha.clone(),
        start_sha: p.start_sha.clone(),
        head_sha: p.head_sha.clone(),
        old_path: p.old_path.clone(),
        new_path: p.new_path.clone(),
        old_line: p.old_line,
        new_line: p.new_line,
    });
    Discussion {
        id: discussion.id.clone(),
        notes: discussion
            .notes
            .iter()
            .map(|note| Note {
                id: note.id,
                body: note.body.clone(),
                author: gitlab_user(&note.author),
                created_at: note.created_at.clone(),
                system: note.system,
            })
            .collect(),
        position,
        can_reply: true,
        resolved: discussion.is_resolved(),
        resolve_id: discussion.is_resolvable().then(|| discussion.id.clone()),
    }
}

pub(crate) fn gitlab_position(position: &NewPosition) -> gitlab::NewPosition {
    gitlab::NewPosition {
        base_sha: position.base_sha.clone(),
        start_sha: position.start_sha.clone(),
        head_sha: position.head_sha.clone(),
        old_path: position.old_path.clone(),
        new_path: position.new_path.clone(),
        old_line: position.old_line,
        new_line: position.new_line,
    }
}

pub(crate) fn gitlab_line_position(position: &Position) -> Option<gitlab::NewPosition> {
    if position.old_line.is_none() && position.new_line.is_none() {
        return None;
    }
    let new_path = position.new_path.as_ref().or(position.old_path.as_ref())?;
    Some(gitlab::NewPosition {
        base_sha: position.base_sha.clone()?,
        start_sha: position.start_sha.clone()?,
        head_sha: position.head_sha.clone()?,
        old_path: position.old_path.as_ref().unwrap_or(new_path).clone(),
        new_path: new_path.clone(),
        old_line: position.old_line,
        new_line: position.new_line,
    })
}

pub(crate) fn github_user(user: &github::User) -> User {
    User {
        username: user.login.clone(),
        name: user.display_name().to_string(),
        avatar_url: own_avatar(user.avatar_url.as_deref()),
    }
}

pub(crate) fn github_request(pr: &github::PullRequest) -> Request {
    let state = if pr.is_merged() {
        RequestState::Merged
    } else if pr.state == "closed" {
        RequestState::Closed
    } else {
        RequestState::Open
    };
    let diff_refs = (!pr.head.sha.is_empty() && !pr.base.sha.is_empty()).then(|| DiffRefs {
        base_sha: None,
        start_sha: pr.base.sha.clone(),
        head_sha: pr.head.sha.clone(),
    });
    Request {
        kind: ForgeKind::GitHub,
        number: pr.number,
        title: pr.title.clone(),
        description: non_blank(pr.body.as_deref()),
        author: github_user(&pr.user),
        source_branch: pr.head.name.clone(),
        target_branch: pr.base.name.clone(),
        web_url: pr.html_url.clone(),
        state,
        draft: pr.draft,
        diff_refs,
        reviewers: pr.requested_reviewers.iter().map(github_user).collect(),
        assignees: pr.assignees.iter().map(github_user).collect(),
        comments: None,
        created_at: pr.created_at.clone(),
        updated_at: pr.updated_at.clone(),
    }
}

pub(crate) fn github_thread(thread: &github::ReviewThread) -> Discussion {
    let root = thread.root();
    let (sha, line) = match root.line {
        Some(line) => (&root.commit_id, Some(line)),
        None => (&root.original_commit_id, root.original_line),
    };
    let (old_line, new_line) = match root.side.unwrap_or_default() {
        github::Side::Left => (line, None),
        github::Side::Right => (None, line),
    };
    let path = (!root.path.is_empty()).then(|| root.path.clone());
    let position = Position {
        base_sha: None,
        start_sha: None,
        head_sha: (!sha.is_empty()).then(|| sha.clone()),
        old_path: path.clone(),
        new_path: path,
        old_line,
        new_line,
    };
    let resolved = thread.state.as_ref().is_some_and(|s| s.resolved);
    let resolve_id = thread
        .state
        .as_ref()
        .filter(|s| {
            if s.resolved {
                s.can_unresolve
            } else {
                s.can_resolve
            }
        })
        .map(|s| s.id.clone());
    Discussion {
        id: root.id.to_string(),
        notes: thread
            .comments
            .iter()
            .map(|c| Note {
                id: c.id,
                body: c.body.clone(),
                author: github_user(&c.user),
                created_at: c.created_at.clone(),
                system: false,
            })
            .collect(),
        position: Some(position),
        can_reply: root.in_reply_to_id.is_none(),
        resolved,
        resolve_id,
    }
}

pub(crate) fn github_issue_comment(comment: &github::IssueComment) -> Discussion {
    Discussion {
        id: format!("{ISSUE_PREFIX}{}", comment.id),
        notes: vec![Note {
            id: comment.id,
            body: comment.body.clone(),
            author: github_user(&comment.user),
            created_at: comment.created_at.clone(),
            system: false,
        }],
        position: None,
        can_reply: false,
        resolved: false,
        resolve_id: None,
    }
}

pub(crate) fn github_discussions(
    threads: &[github::ReviewThread],
    comments: &[github::IssueComment],
) -> Vec<Discussion> {
    let mut all: Vec<Discussion> = threads
        .iter()
        .map(github_thread)
        .chain(comments.iter().map(github_issue_comment))
        .collect();
    all.sort_by(|a, b| first_time(a).cmp(first_time(b)));
    all
}

fn first_time(discussion: &Discussion) -> &str {
    discussion
        .notes
        .first()
        .map_or("", |note| note.created_at.as_str())
}

pub(crate) fn github_comment(
    body: &str,
    position: &NewPosition,
) -> Result<github::NewReviewComment, Error> {
    let (line, side) = match (position.new_line, position.old_line) {
        (Some(line), _) => (line, github::Side::Right),
        (None, Some(line)) => (line, github::Side::Left),
        (None, None) => return Err(Error::InvalidPosition),
    };
    Ok(github::NewReviewComment {
        body: body.to_string(),
        commit_id: position.head_sha.clone(),
        path: position.new_path.clone(),
        line,
        side,
    })
}

pub(crate) fn github_reply_target(discussion_id: &str) -> Result<u64, Error> {
    discussion_id
        .parse()
        .map_err(|_| Error::CannotReply(discussion_id.to_string()))
}

pub(crate) fn gitlab_approval(approvals: &gitlab::Approvals) -> Approval {
    Approval {
        approvers: approvals
            .approved_by
            .iter()
            .map(|a| gitlab_user(&a.user))
            .collect(),
        approved_by_me: approvals.user_has_approved,
        can_approve: !approvals.user_has_approved && approvals.user_can_approve.unwrap_or(true),
        can_unapprove: approvals.user_has_approved,
    }
}

pub(crate) fn github_approval(reviews: &[github::Review], me: &str, author: &str) -> Approval {
    let mut latest: Vec<(&github::User, &str)> = Vec::new();
    for review in reviews {
        if !matches!(
            review.state.as_str(),
            "APPROVED" | "CHANGES_REQUESTED" | "DISMISSED"
        ) {
            continue;
        }
        match latest
            .iter_mut()
            .find(|(user, _)| user.login == review.user.login)
        {
            Some(entry) => entry.1 = &review.state,
            None => latest.push((&review.user, &review.state)),
        }
    }
    let approvers: Vec<User> = latest
        .iter()
        .filter(|(_, state)| *state == "APPROVED")
        .map(|(user, _)| github_user(user))
        .collect();
    let approved_by_me = approvers.iter().any(|user| user.username == me);
    Approval {
        approvers,
        approved_by_me,
        can_approve: !approved_by_me && !me.is_empty() && me != author,
        can_unapprove: false,
    }
}

pub(crate) enum GithubComment {
    Review(u64),
    Issue(u64),
}

pub(crate) fn github_comment_kind(discussion_id: &str, note_id: u64) -> GithubComment {
    if discussion_id.starts_with(ISSUE_PREFIX) {
        GithubComment::Issue(note_id)
    } else {
        GithubComment::Review(note_id)
    }
}

pub(crate) fn gitlab_draft(draft: &gitlab::DraftNote) -> Draft {
    let position = draft
        .position
        .as_ref()
        .filter(|p| p.new_path.is_some() || p.old_path.is_some())
        .map(|p| Position {
            base_sha: p.base_sha.clone(),
            start_sha: p.start_sha.clone(),
            head_sha: p.head_sha.clone(),
            old_path: p.old_path.clone(),
            new_path: p.new_path.clone(),
            old_line: p.old_line,
            new_line: p.new_line,
        });
    Draft {
        id: draft.id.to_string(),
        body: draft.note.clone(),
        position,
        reply_to: draft.discussion_id.clone(),
        resolve: draft.resolve_discussion,
    }
}

pub(crate) fn github_draft(comment: &github::ReviewComment) -> Draft {
    let anchor = match comment.line.or(comment.original_line) {
        Some(line) => Some((comment.side.unwrap_or_default(), line)),
        None => comment.hunk_end(),
    };
    let line = anchor.map(|(_, line)| line);
    let left = matches!(anchor, Some((github::Side::Left, _)));
    let path = (!comment.path.is_empty()).then(|| comment.path.clone());
    let position = comment.in_reply_to_id.is_none().then(|| Position {
        base_sha: None,
        start_sha: None,
        head_sha: Some(comment.commit_id.clone()).filter(|sha| !sha.is_empty()),
        old_path: path.clone(),
        new_path: path.clone(),
        old_line: line.filter(|_| left),
        new_line: line.filter(|_| !left),
    });
    Draft {
        id: comment.node_id.clone(),
        body: comment.body.clone(),
        position,
        reply_to: comment.in_reply_to_id.map(|id| id.to_string()),
        resolve: false,
    }
}

pub(crate) fn github_verdict(verdict: Verdict) -> github::ReviewVerdict {
    match verdict {
        Verdict::Comment => github::ReviewVerdict::Comment,
        Verdict::Approve => github::ReviewVerdict::Approve,
        Verdict::RequestChanges => github::ReviewVerdict::RequestChanges,
    }
}
