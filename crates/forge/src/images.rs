use std::net::{Ipv4Addr, Ipv6Addr};

use url::{Host, Url};

use crate::ForgeKind;

pub fn image_url(kind: ForgeKind, base_url: &str, project: &str, src: &str) -> Option<String> {
    let base = Url::parse(base_url.trim()).ok()?;
    let src = src.trim();
    if kind == ForgeKind::GitLab && src.starts_with("/uploads/") {
        let (secret, file) = upload_parts(&src["/uploads/".len()..])?;
        return gitlab_upload(&base, project, secret, &file);
    }
    let url = match Url::parse(src) {
        Ok(url) => url,
        Err(url::ParseError::RelativeUrlWithoutBase) if src.starts_with("//") => {
            Url::parse(&format!("{}:{src}", base.scheme())).ok()?
        }
        Err(url::ParseError::RelativeUrlWithoutBase) if src.starts_with('/') => {
            let mut joined = base.clone();
            let prefix = base.path().trim_end_matches('/');
            let (path, query) = src.split_once('?').unwrap_or((src, ""));
            joined.set_path(&format!("{prefix}{path}"));
            joined.set_query((!query.is_empty()).then_some(query));
            joined
        }
        Err(_) => return None,
    };
    if !matches!(url.scheme(), "http" | "https") {
        return None;
    }
    if kind == ForgeKind::GitLab && url.origin() == base.origin() {
        let prefix = base.path().trim_end_matches('/');
        if let Some(path) = url.path().strip_prefix(prefix)
            && let Some(api) = gitlab_web_upload(&base, path)
        {
            return Some(api);
        }
    }
    Some(url.to_string())
}

pub fn image_token_allowed(kind: ForgeKind, base_url: &str, url: &str) -> bool {
    let (Ok(base), Ok(url)) = (Url::parse(base_url.trim()), Url::parse(url)) else {
        return false;
    };
    if url.origin() != base.origin() {
        return false;
    }
    let prefix = base.path().trim_end_matches('/');
    let Some(path) = url.path().strip_prefix(prefix) else {
        return false;
    };
    match kind {
        ForgeKind::GitLab => path
            .strip_prefix("/api/v4/projects/")
            .and_then(|rest| rest.split_once('/'))
            .is_some_and(|(_, rest)| rest.starts_with("uploads/")),
        ForgeKind::GitHub => {
            let segments: Vec<&str> = path.trim_start_matches('/').split('/').collect();
            let nonempty = |s: &&str| !s.is_empty();
            match segments.as_slice() {
                ["user-attachments", "assets", id] => nonempty(id),
                [owner, repo, "assets", number, id] => {
                    nonempty(owner)
                        && nonempty(repo)
                        && nonempty(id)
                        && !number.is_empty()
                        && number.chars().all(|c| c.is_ascii_digit())
                }
                _ => false,
            }
        }
    }
}

pub fn image_host_allowed(url: &Url, forge_bases: &[String]) -> bool {
    public_host(url)
        || forge_bases
            .iter()
            .any(|base| Url::parse(base.trim()).is_ok_and(|base| base.origin() == url.origin()))
}

pub fn public_host(url: &Url) -> bool {
    match url.host() {
        Some(Host::Domain(name)) => {
            let name = name.trim_end_matches('.').to_ascii_lowercase();
            let local = [".localhost", ".local", ".internal", ".lan", ".home.arpa"]
                .iter()
                .any(|suffix| name.ends_with(suffix));
            name.contains('.') && !local
        }
        Some(Host::Ipv4(ip)) => public_v4(ip),
        Some(Host::Ipv6(ip)) => match ip.to_ipv4_mapped() {
            Some(v4) => public_v4(v4),
            None => public_v6(ip),
        },
        None => false,
    }
}

fn public_v4(ip: Ipv4Addr) -> bool {
    let [a, b, ..] = ip.octets();
    !(ip.is_private()
        || ip.is_loopback()
        || ip.is_link_local()
        || ip.is_unspecified()
        || ip.is_broadcast()
        || ip.is_documentation()
        || a == 0
        || (a == 100 && (b & 0xc0) == 64)
        || a >= 224)
}

fn public_v6(ip: Ipv6Addr) -> bool {
    let first = ip.segments()[0];
    !(ip.is_loopback()
        || ip.is_unspecified()
        || ip.is_multicast()
        || (first & 0xfe00) == 0xfc00
        || (first & 0xffc0) == 0xfe80)
}

fn upload_parts(rest: &str) -> Option<(&str, Vec<&str>)> {
    let rest = rest.split(['?', '#']).next()?;
    let (secret, file) = rest.split_once('/')?;
    let file: Vec<&str> = file.split('/').filter(|s| !s.is_empty()).collect();
    let valid = !secret.is_empty()
        && secret.chars().all(|c| c.is_ascii_alphanumeric())
        && !file.is_empty()
        && file.iter().all(|s| *s != "." && *s != "..");
    valid.then_some((secret, file))
}

fn gitlab_upload(base: &Url, project: &str, secret: &str, file: &[&str]) -> Option<String> {
    let project = project.trim_matches('/');
    if project.is_empty() {
        return None;
    }
    api_upload(base, project, secret, file)
}

fn gitlab_web_upload(base: &Url, path: &str) -> Option<String> {
    let (owner, rest) = path.split_once("/uploads/")?;
    let (secret, file) = upload_parts(rest)?;
    if let Some(id) = owner.strip_prefix("/-/project/") {
        return id
            .chars()
            .all(|c| c.is_ascii_digit())
            .then(|| api_upload(base, id, secret, &file))
            .flatten();
    }
    let project = owner.trim_start_matches('/').trim_end_matches("/-");
    if project.is_empty() || project.starts_with("-/") || project.starts_with("groups/") {
        return None;
    }
    api_upload(base, project, secret, &file)
}

fn api_upload(base: &Url, project: &str, secret: &str, file: &[&str]) -> Option<String> {
    let mut url = base.clone();
    url.set_query(None);
    url.set_fragment(None);
    {
        let mut segments = url.path_segments_mut().ok()?;
        segments
            .pop_if_empty()
            .extend(["api", "v4", "projects", project, "uploads", secret]);
        for part in file {
            let decoded = percent_decode(part);
            segments.push(&decoded);
        }
    }
    Some(url.to_string())
}

fn percent_decode(text: &str) -> String {
    url::form_urlencoded::parse(format!("x={}", text.replace('+', "%2B")).as_bytes())
        .next()
        .map(|(_, value)| value.into_owned())
        .unwrap_or_else(|| text.to_string())
}
