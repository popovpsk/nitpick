use crate::diff_link::{self, DiffLink};
use crate::hidden::{self, HideRules};
use crate::line_map::{Change, Side};

pub const BLOCK_LINES: u32 = 180;
pub const BLOCK_FILES: usize = 6;
pub const BLOCK_LINES_LIMIT: u32 = 225;
pub const BLOCK_FILES_LIMIT: usize = 8;
pub const GIST_CHARS: usize = 200;
pub const TITLE_CHARS: usize = 60;
pub const WHY_CHARS: usize = 300;

const RANGE: u8 = 0;
const FILE: u8 = 1;
const FOLDER: u8 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Module {
    Hidden,
}

impl Module {
    pub const ALL: [Module; 1] = [Module::Hidden];

    pub fn id(self) -> &'static str {
        match self {
            Module::Hidden => "hidden",
        }
    }

    pub fn tag(self) -> &'static str {
        match self {
            Module::Hidden => "hidden",
        }
    }

    pub fn enabled(disabled: &[String]) -> Vec<Module> {
        Module::ALL
            .into_iter()
            .filter(|module| !disabled.iter().any(|id| id.trim() == module.id()))
            .collect()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Depth {
    Careful,
    Skim,
    Glance,
}

impl Depth {
    pub const ALL: [Depth; 3] = [Depth::Careful, Depth::Skim, Depth::Glance];

    pub fn keyword(self) -> &'static str {
        match self {
            Depth::Careful => "careful",
            Depth::Skim => "skim",
            Depth::Glance => "glance",
        }
    }

    pub fn has_limit(self) -> bool {
        self != Depth::Glance
    }

    fn from_word(word: &str) -> Option<Depth> {
        Depth::ALL
            .into_iter()
            .find(|depth| depth.keyword().eq_ignore_ascii_case(word))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    pub path: String,
    pub range: Option<(Side, u32, u32)>,
    pub folder: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Block {
    pub depth: Depth,
    pub title: Option<String>,
    pub why: String,
    pub links: Vec<Link>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HiddenCandidate {
    pub path: String,
    pub evidence: String,
    pub pattern: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Overview {
    pub gist: Option<String>,
    pub blocks: Vec<Block>,
    pub hidden: Vec<HiddenCandidate>,
}

impl Overview {
    pub fn substantive_blocks(&self) -> usize {
        self.blocks
            .iter()
            .filter(|block| block.depth.has_limit())
            .count()
    }

    pub fn has_blocks(&self) -> bool {
        self.substantive_blocks() >= 2
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tag {
    Gist,
    Block,
    Module(Module),
}

enum Open {
    Nothing,
    Gist,
    Block { linked: bool },
    Hidden,
}

pub fn parse(text: &str, enabled: &[Module], complete: bool) -> Option<Overview> {
    let body = if complete {
        text
    } else {
        text.rfind('\n').map_or("", |at| &text[..at])
    };
    let mut overview = Overview::default();
    let mut open = Open::Nothing;
    for raw in body.lines() {
        let line = raw.trim();
        if is_fence(line) {
            continue;
        }
        if let Some((tag, rest)) = tag_of(line) {
            open = match tag {
                Tag::Gist if overview.gist.as_deref().is_none_or(str::is_empty) => {
                    overview.gist = Some(rest.to_owned());
                    Open::Gist
                }
                Tag::Gist => Open::Nothing,
                Tag::Block => {
                    overview.blocks.push(block_header(rest));
                    Open::Block { linked: false }
                }
                Tag::Module(module) if enabled.contains(&module) => match module {
                    Module::Hidden => match hidden_header(rest) {
                        Some(candidate) => {
                            overview.hidden.push(candidate);
                            Open::Hidden
                        }
                        None => Open::Nothing,
                    },
                },
                Tag::Module(_) => Open::Nothing,
            };
            continue;
        }
        match &mut open {
            Open::Nothing => {}
            Open::Gist => {
                let gist = overview.gist.get_or_insert_default();
                if line.is_empty() {
                    if !gist.is_empty() {
                        open = Open::Nothing;
                    }
                } else {
                    append(gist, line);
                }
            }
            Open::Block { linked } => {
                let Some(block) = overview.blocks.last_mut() else {
                    continue;
                };
                if let Some(link) = link_of(line) {
                    block.links.push(link);
                    *linked = true;
                } else if !*linked && !line.is_empty() {
                    append(&mut block.why, line);
                }
            }
            Open::Hidden => {
                let Some(candidate) = overview.hidden.last_mut() else {
                    continue;
                };
                if let Some(pattern) = strip_prefix_ignore_case(line, "pattern:") {
                    let pattern = pattern.replace('`', "");
                    if !pattern.trim().is_empty() {
                        candidate.pattern = pattern.trim().to_owned();
                    }
                } else if !line.is_empty() && candidate.evidence.is_empty() {
                    candidate.evidence = line.to_owned();
                }
            }
        }
    }
    overview.gist = overview
        .gist
        .map(|gist| gist.trim().to_owned())
        .filter(|gist| !gist.is_empty());
    (overview.gist.is_some() || !overview.blocks.is_empty()).then_some(overview)
}

fn append(text: &mut String, line: &str) {
    if !text.is_empty() {
        text.push(' ');
    }
    text.push_str(line);
}

fn is_fence(line: &str) -> bool {
    line.starts_with("```") || line.starts_with("~~~")
}

fn tag_of(line: &str) -> Option<(Tag, &str)> {
    let line =
        line.trim_start_matches(|c: char| matches!(c, '#' | '*' | '>' | '-') || c.is_whitespace());
    let rest = line.strip_prefix('@')?;
    let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
    let word = rest[..end].trim_end_matches(['*', ':']);
    let tag = if word.eq_ignore_ascii_case("gist") {
        Tag::Gist
    } else if word.eq_ignore_ascii_case("block") {
        Tag::Block
    } else {
        Tag::Module(
            Module::ALL
                .into_iter()
                .find(|module| module.tag().eq_ignore_ascii_case(word))?,
        )
    };
    let tail = rest[end..].trim().trim_matches('*').trim();
    Some((tag, tail))
}

fn block_header(rest: &str) -> Block {
    let (first, tail) = match rest.split_once(char::is_whitespace) {
        Some((first, tail)) => (first, tail),
        None => (rest, ""),
    };
    let word = first.trim_matches(|c: char| matches!(c, '[' | ']' | '(' | ')' | '*' | ':' | '`'));
    let (depth, title) = match Depth::from_word(word) {
        Some(depth) => (depth, tail),
        None => (Depth::Skim, rest),
    };
    let title = title
        .trim()
        .trim_start_matches(['—', '–', '-', ':', '|', '·'])
        .trim()
        .trim_matches('*')
        .trim();
    Block {
        depth,
        title: (!title.is_empty()).then(|| title.to_owned()),
        why: String::new(),
        links: Vec::new(),
    }
}

fn hidden_header(rest: &str) -> Option<HiddenCandidate> {
    let rest = rest.replace('`', "");
    let path = match diff_link::extract(&rest).into_iter().next() {
        Some(link) => link.path,
        None => {
            let token = rest.split_whitespace().next()?;
            if starts_with_scheme(token) {
                diff_link::parse(token)?.path
            } else {
                token.to_owned()
            }
        }
    };
    let path = path.trim_matches('/').to_owned();
    if path.is_empty() {
        return None;
    }
    Some(HiddenCandidate {
        pattern: hidden::file_pattern(&path),
        path,
        evidence: String::new(),
    })
}

fn strip_prefix_ignore_case<'a>(line: &'a str, prefix: &str) -> Option<&'a str> {
    let head = line.get(..prefix.len())?;
    head.eq_ignore_ascii_case(prefix)
        .then(|| &line[prefix.len()..])
}

fn starts_with_scheme(token: &str) -> bool {
    token
        .get(..5)
        .is_some_and(|head| head.eq_ignore_ascii_case("diff:"))
}

fn strip_list_marker(line: &str) -> &str {
    let line = line.trim();
    for marker in ["- ", "* ", "+ "] {
        if let Some(rest) = line.strip_prefix(marker) {
            return rest.trim_start();
        }
    }
    let digits = line.bytes().take_while(u8::is_ascii_digit).count();
    if digits > 0
        && let Some(rest) = line[digits..]
            .strip_prefix(". ")
            .or_else(|| line[digits..].strip_prefix(") "))
    {
        return rest.trim_start();
    }
    line
}

fn link_of(line: &str) -> Option<Link> {
    let line = strip_list_marker(line).replace('`', "");
    let link = diff_link::extract(&line)
        .into_iter()
        .next()
        .or_else(|| bare_link(&line))?;
    let DiffLink { path, range } = link;
    let folder = path.ends_with('/');
    let path = path.trim_end_matches('/').to_owned();
    if path.is_empty() {
        return None;
    }
    Some(Link {
        path,
        range: if folder { None } else { range },
        folder,
    })
}

fn bare_link(line: &str) -> Option<DiffLink> {
    let clean = |token: &str| -> String {
        token
            .trim_start_matches(['(', '<', '['])
            .trim_end_matches([')', '>', ']', '.', ',', ';', '!', '?'])
            .to_owned()
    };
    let tokens: Vec<&str> = line.split_whitespace().collect();
    let at = tokens
        .iter()
        .position(|token| starts_with_scheme(token.trim_start_matches(['(', '<', '['])))?;
    let token = clean(tokens[at]);
    let token = if token.eq_ignore_ascii_case("diff:") {
        if at > 0 {
            return None;
        }
        format!("diff:{}", clean(tokens.get(at + 1)?))
    } else {
        token.trim_end_matches(':').to_owned()
    };
    diff_link::parse(&token)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileInput {
    pub path: String,
    pub old_path: Option<String>,
    pub runs: Vec<Change>,
    pub added: u32,
    pub removed: u32,
    pub hidden: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Placement {
    pub file: usize,
    pub runs: Vec<usize>,
    pub added: u32,
    pub removed: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlacedBlock {
    pub block: usize,
    pub files: Vec<Placement>,
    pub added: u32,
    pub removed: u32,
    pub over: bool,
}

impl PlacedBlock {
    pub fn lines(&self) -> u32 {
        self.added + self.removed
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Layout {
    pub blocks: Vec<PlacedBlock>,
    pub rest: Vec<Placement>,
    pub hidden: Vec<usize>,
}

pub fn match_files<'a>(
    files: impl IntoIterator<Item = (&'a str, Option<&'a str>)> + Clone,
    path: &str,
) -> Vec<usize> {
    let current: Vec<usize> = files
        .clone()
        .into_iter()
        .enumerate()
        .filter(|(_, (new, _))| *new == path)
        .map(|(ix, _)| ix)
        .collect();
    if !current.is_empty() {
        return current;
    }
    files
        .into_iter()
        .enumerate()
        .filter(|(_, (_, old))| old.is_some_and(|old| old == path))
        .map(|(ix, _)| ix)
        .collect()
}

fn inside(path: &str, folder: &str) -> bool {
    path.strip_prefix(folder)
        .is_some_and(|rest| rest.starts_with('/'))
}

fn under_folder(files: &[FileInput], folder: &str) -> Vec<usize> {
    let folder = folder.trim_matches('/');
    if folder.is_empty() {
        return Vec::new();
    }
    files
        .iter()
        .enumerate()
        .filter(|(_, file)| {
            inside(&file.path, folder)
                || file
                    .old_path
                    .as_deref()
                    .is_some_and(|old| inside(old, folder))
        })
        .map(|(ix, _)| ix)
        .collect()
}

fn link_targets(link: &Link, files: &[FileInput]) -> (Vec<usize>, u8) {
    if !link.folder {
        let pairs = files
            .iter()
            .map(|file| (file.path.as_str(), file.old_path.as_deref()));
        let found = match_files(pairs, &link.path);
        if !found.is_empty() {
            return (found, if link.range.is_some() { RANGE } else { FILE });
        }
    }
    (under_folder(files, &link.path), FOLDER)
}

pub fn resolve(overview: &Overview, files: &[FileInput]) -> Layout {
    let mut atoms: Vec<(usize, Option<usize>)> = Vec::new();
    let mut first_atom = vec![0usize; files.len() + 1];
    for (ix, file) in files.iter().enumerate() {
        first_atom[ix] = atoms.len();
        if file.hidden {
            continue;
        }
        if file.runs.is_empty() {
            atoms.push((ix, None));
        } else {
            atoms.extend((0..file.runs.len()).map(|run| (ix, Some(run))));
        }
    }
    first_atom[files.len()] = atoms.len();
    let mut best: Vec<Option<(u8, usize)>> = vec![None; atoms.len()];
    for (block_ix, block) in overview.blocks.iter().enumerate() {
        for link in &block.links {
            let (targets, precision) = link_targets(link, files);
            for file in targets {
                for atom in first_atom[file]..first_atom[file + 1] {
                    let precision = match (precision, link.range, atoms[atom].1) {
                        (RANGE, Some((side, first, last)), Some(run)) => {
                            if !files[file].runs[run].side(side).touches(first, last) {
                                continue;
                            }
                            RANGE
                        }
                        (RANGE, _, None) => FILE,
                        (precision, _, _) => precision,
                    };
                    let claim = (precision, block_ix);
                    if best[atom].is_none_or(|current| claim < current) {
                        best[atom] = Some(claim);
                    }
                }
            }
        }
    }
    let mut per_block: Vec<Vec<(usize, Option<usize>)>> = vec![Vec::new(); overview.blocks.len()];
    let mut rest = Vec::new();
    for (atom, claim) in atoms.iter().zip(&best) {
        match claim {
            Some((_, block)) => per_block[*block].push(*atom),
            None => rest.push(*atom),
        }
    }
    let blocks = per_block
        .iter()
        .enumerate()
        .filter(|(_, atoms)| !atoms.is_empty())
        .map(|(block, atoms)| {
            let placed = placements(atoms, files);
            let added: u32 = placed.iter().map(|placement| placement.added).sum();
            let removed: u32 = placed.iter().map(|placement| placement.removed).sum();
            let over = overview.blocks[block].depth.has_limit()
                && (added + removed > BLOCK_LINES_LIMIT || placed.len() > BLOCK_FILES_LIMIT);
            PlacedBlock {
                block,
                files: placed,
                added,
                removed,
                over,
            }
        })
        .collect();
    Layout {
        blocks,
        rest: placements(&rest, files),
        hidden: files
            .iter()
            .enumerate()
            .filter(|(_, file)| file.hidden)
            .map(|(ix, _)| ix)
            .collect(),
    }
}

fn placements(atoms: &[(usize, Option<usize>)], files: &[FileInput]) -> Vec<Placement> {
    let mut out: Vec<Placement> = Vec::new();
    for &(file, run) in atoms {
        let (added, removed) = match run {
            Some(run) => (files[file].runs[run].new.len, files[file].runs[run].old.len),
            None => (files[file].added, files[file].removed),
        };
        match out.last_mut() {
            Some(last) if last.file == file => {
                last.runs.extend(run);
                last.added += added;
                last.removed += removed;
            }
            _ => out.push(Placement {
                file,
                runs: run.into_iter().collect(),
                added,
                removed,
            }),
        }
    }
    out
}

pub fn fits_one_block(lines_per_file: impl IntoIterator<Item = u32>) -> bool {
    let (files, lines) = lines_per_file
        .into_iter()
        .fold((0usize, 0u32), |(files, lines), file| {
            (files + 1, lines.saturating_add(file))
        });
    files <= BLOCK_FILES_LIMIT && lines <= BLOCK_LINES_LIMIT
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HiddenCheck {
    Hides(usize),
    Hidden,
    Refused,
}

pub fn check_hidden(candidate: &HiddenCandidate, files: &[(&str, bool)]) -> HiddenCheck {
    let Some(&(_, hidden_now)) = files.iter().find(|(path, _)| *path == candidate.path) else {
        return HiddenCheck::Refused;
    };
    if hidden_now {
        return HiddenCheck::Hidden;
    }
    let pattern = candidate.pattern.trim();
    if pattern.is_empty() || pattern.starts_with('!') {
        return HiddenCheck::Refused;
    }
    let (rules, errors) = HideRules::new(&[], &[pattern.to_owned()]);
    if !errors.is_empty() || !rules.is_hidden(&candidate.path) {
        return HiddenCheck::Refused;
    }
    let (tracked, hides) = files
        .iter()
        .filter(|(_, hidden)| !hidden)
        .fold((0usize, 0usize), |(tracked, hides), (path, _)| {
            (tracked + 1, hides + usize::from(rules.is_hidden(path)))
        });
    if hides >= tracked {
        HiddenCheck::Refused
    } else {
        HiddenCheck::Hides(hides)
    }
}

pub fn clip(text: &str, max_chars: usize) -> (String, bool) {
    match text.char_indices().nth(max_chars) {
        None => (text.to_owned(), false),
        Some((cut, _)) => (format!("{}\u{2026}", text[..cut].trim_end()), true),
    }
}
