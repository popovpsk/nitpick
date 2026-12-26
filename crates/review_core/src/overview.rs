use crate::diff_link::{self, DiffLink};
use crate::hidden::{self, HideRules};
use crate::line_map::{Change, Side};
use crate::rail::Links;

pub const BLOCK_LINES: u32 = 180;
pub const BLOCK_FILES: usize = 6;
pub const BLOCK_LINES_LIMIT: u32 = 225;
pub const BLOCK_FILES_LIMIT: usize = 8;
pub const GIST_CHARS: usize = 200;
pub const TITLE_CHARS: usize = 60;
pub const WHY_CHARS: usize = 300;
pub const EVIDENCE_CHARS: usize = 140;
pub const MAX_IMPACTS: usize = 2;
pub const LABEL_ID_CHARS: usize = 16;

const RANGE: u8 = 0;
const FILE: u8 = 1;
const FOLDER: u8 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Module {
    Impact,
    Needs,
    Hidden,
}

impl Module {
    pub const ALL: [Module; 3] = [Module::Impact, Module::Needs, Module::Hidden];

    pub fn id(self) -> &'static str {
        match self {
            Module::Impact => "impact",
            Module::Needs => "needs",
            Module::Hidden => "hidden",
        }
    }

    pub fn tag(self) -> Option<&'static str> {
        match self {
            Module::Impact | Module::Needs => None,
            Module::Hidden => Some("hidden"),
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

    pub fn substantive(self) -> bool {
        self != Depth::Glance
    }

    fn from_word(word: &str) -> Option<Depth> {
        Depth::ALL
            .into_iter()
            .find(|depth| depth.keyword().eq_ignore_ascii_case(word))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ImpactKind {
    Api,
    Data,
    Removed,
    Infra,
    Contract,
}

impl ImpactKind {
    pub const ALL: [ImpactKind; 5] = [
        ImpactKind::Api,
        ImpactKind::Data,
        ImpactKind::Removed,
        ImpactKind::Infra,
        ImpactKind::Contract,
    ];

    pub fn keyword(self) -> &'static str {
        match self {
            ImpactKind::Api => "api",
            ImpactKind::Data => "data",
            ImpactKind::Removed => "removed",
            ImpactKind::Infra => "infra",
            ImpactKind::Contract => "contract",
        }
    }

    fn from_word(word: &str) -> Option<ImpactKind> {
        let word = word.to_ascii_lowercase();
        let word = match word.as_str() {
            "config" => "infra",
            "removal" => "removed",
            word => word,
        };
        ImpactKind::ALL
            .into_iter()
            .find(|kind| kind.keyword() == word)
    }
}

pub fn label_id_valid(id: &str) -> bool {
    id.len() <= LABEL_ID_CHARS
        && id.starts_with(|c: char| c.is_ascii_lowercase())
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
}

pub fn label_id_reserved(id: &str) -> bool {
    ImpactKind::from_word(id).is_some()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CustomLabel {
    pub id: String,
    pub hint: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Format {
    pub modules: Vec<Module>,
    pub kinds: Vec<ImpactKind>,
    pub custom: Vec<CustomLabel>,
    pub dormant: Vec<String>,
}

impl Default for Format {
    fn default() -> Self {
        Format::with_modules(&Module::ALL)
    }
}

impl Format {
    pub fn with_modules(modules: &[Module]) -> Format {
        Format {
            modules: modules.to_vec(),
            kinds: ImpactKind::ALL.to_vec(),
            custom: Vec::new(),
            dormant: Vec::new(),
        }
    }

    pub fn prompted(&self) -> Format {
        Format {
            dormant: Vec::new(),
            ..self.clone()
        }
    }

    pub fn impacts(&self) -> bool {
        self.modules.contains(&Module::Impact)
            && (!self.kinds.is_empty() || !self.custom.is_empty())
    }

    pub fn has(&self, module: Module) -> bool {
        match module {
            Module::Impact => self.impacts(),
            Module::Needs | Module::Hidden => self.modules.contains(&module),
        }
    }

    pub fn labels(&self) -> impl Iterator<Item = &str> {
        self.kinds
            .iter()
            .map(|kind| kind.keyword())
            .chain(self.custom.iter().map(|label| label.id.as_str()))
    }

    fn recognize(&self, word: &str) -> Option<String> {
        if let Some(kind) = ImpactKind::from_word(word) {
            return Some(kind.keyword().to_owned());
        }
        let word = word.to_ascii_lowercase();
        let known =
            self.custom.iter().any(|label| label.id == word) || self.dormant.contains(&word);
        known.then_some(word)
    }

    fn allows(&self, id: &str) -> bool {
        self.impacts() && self.labels().any(|known| known == id)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Impact {
    pub kind: String,
    pub evidence: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    pub path: String,
    pub range: Option<(Side, u32, u32)>,
    pub folder: bool,
}

impl Link {
    pub fn format(&self) -> String {
        let path = if self.folder {
            format!("{}/", self.path.trim_end_matches('/'))
        } else {
            self.path.clone()
        };
        diff_link::format(&DiffLink {
            path,
            range: if self.folder { None } else { self.range },
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Need {
    pub number: usize,
    pub what: String,
}

impl Need {
    fn usable(&self, block: usize) -> bool {
        (1..=block).contains(&self.number) && !self.what.trim().is_empty()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Block {
    pub depth: Depth,
    pub title: Option<String>,
    pub why: String,
    pub impacts: Vec<Impact>,
    pub needs: Vec<Need>,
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
    pub impacts: Vec<Impact>,
    pub blocks: Vec<Block>,
    pub hidden: Vec<HiddenCandidate>,
}

impl Overview {
    pub fn substantive_blocks(&self) -> usize {
        self.blocks
            .iter()
            .filter(|block| block.depth.substantive())
            .count()
    }

    pub fn has_blocks(&self) -> bool {
        self.substantive_blocks() >= 2
    }

    pub fn links(&self) -> Links {
        let all: Vec<usize> = (0..self.blocks.len()).collect();
        self.links_among(&all)
    }

    pub fn links_among(&self, shown: &[usize]) -> Links {
        Links::new(
            shown
                .iter()
                .map(|&block| {
                    self.blocks
                        .get(block)
                        .into_iter()
                        .flat_map(|given| &given.needs)
                        .filter(|need| need.usable(block))
                        .filter_map(|need| {
                            let at = shown.iter().position(|&ix| ix + 1 == need.number)?;
                            Some((at, need.what.clone()))
                        })
                        .collect()
                })
                .collect(),
        )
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
    Block { linked: bool, wrap: Wrap },
    Hidden,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Wrap {
    No,
    Evidence,
    Needs(usize),
    Drop,
}

pub fn is_ok(text: &str) -> bool {
    let mut lines = text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !is_fence(line));
    let Some(line) = lines.next() else {
        return false;
    };
    if lines.next().is_some() {
        return false;
    }
    let word = strip_list_marker(line).trim_matches(|c: char| {
        matches!(c, '*' | '`' | '_' | '.' | '!' | ':' | ';') || c.is_whitespace()
    });
    word.eq_ignore_ascii_case("@ok")
}

pub fn parse(text: &str, format: &Format, complete: bool) -> Option<Overview> {
    let body = if complete {
        text
    } else {
        text.rfind('\n').map_or("", |at| &text[..at])
    };
    let impacts_on = format.impacts();
    let needs_on = format.has(Module::Needs);
    let mut overview = Overview::default();
    let mut open = Open::Nothing;
    let mut promoted: Vec<usize> = Vec::new();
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
                    Open::Block {
                        linked: false,
                        wrap: Wrap::No,
                    }
                }
                Tag::Module(module) if format.has(module) => match module {
                    Module::Hidden => match hidden_header(rest) {
                        Some(candidate) => {
                            overview.hidden.push(candidate);
                            Open::Hidden
                        }
                        None => Open::Nothing,
                    },
                    Module::Impact | Module::Needs => Open::Nothing,
                },
                Tag::Module(_) => Open::Nothing,
            };
            continue;
        }
        match impact_of(line, format) {
            Some(Some(impact)) => {
                let allowed = format.allows(&impact.kind);
                match &mut open {
                    Open::Block { wrap, .. } => {
                        promoted.push(overview.blocks.len().saturating_sub(1));
                        let stored = allowed
                            && overview
                                .blocks
                                .last_mut()
                                .is_some_and(|block| add_impact(&mut block.impacts, impact));
                        *wrap = if stored { Wrap::Evidence } else { Wrap::Drop };
                    }
                    Open::Gist | Open::Nothing if allowed && overview.blocks.is_empty() => {
                        add_impact(&mut overview.impacts, impact);
                    }
                    _ => {}
                }
                if matches!(open, Open::Gist)
                    && overview.gist.as_deref().is_some_and(|g| !g.is_empty())
                {
                    open = Open::Nothing;
                }
                continue;
            }
            Some(None) if impacts_on => {
                if let Open::Block { wrap, .. } = &mut open {
                    *wrap = Wrap::No;
                }
                continue;
            }
            _ => {}
        }
        match needs_of(line) {
            Some(Some(needs)) => {
                if let Open::Block { wrap, .. } = &mut open {
                    let bare = needs.iter().all(|need| need.what.is_empty());
                    *wrap = match overview.blocks.last_mut() {
                        Some(block) if needs_on => match add_needs(&mut block.needs, needs) {
                            _ if bare && block.why.is_empty() => Wrap::No,
                            0 => Wrap::Drop,
                            stored => Wrap::Needs(stored),
                        },
                        _ => Wrap::Drop,
                    };
                }
                continue;
            }
            Some(None) if needs_on => {
                if let Open::Block { wrap, .. } = &mut open {
                    *wrap = Wrap::No;
                }
                continue;
            }
            _ => {}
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
            Open::Block { linked, wrap } => {
                let Some(block) = overview.blocks.last_mut() else {
                    continue;
                };
                if let Some(link) = link_of(line) {
                    block.links.push(link);
                    *linked = true;
                    *wrap = Wrap::No;
                } else if line.is_empty() {
                    *wrap = Wrap::No;
                } else if *wrap == Wrap::Evidence {
                    if let Some(last) = block.impacts.last_mut() {
                        append(&mut last.evidence, line);
                    }
                } else if let Wrap::Needs(stored) = *wrap {
                    for need in block.needs.iter_mut().rev().take(stored) {
                        append(&mut need.what, line);
                    }
                } else if *wrap == Wrap::No && !*linked {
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
    for ix in promoted {
        if let Some(block) = overview.blocks.get_mut(ix)
            && block.depth == Depth::Glance
        {
            block.depth = Depth::Skim;
        }
    }
    (overview.gist.is_some() || !overview.blocks.is_empty()).then_some(overview)
}

const MARKS: [char; 3] = ['*', '`', '_'];

fn field_of<'a>(line: &'a str, keyword: &str) -> Option<&'a str> {
    let line = strip_list_marker(line).trim_start_matches(MARKS);
    let (at, line) = match line.strip_prefix('@') {
        Some(line) => (true, line),
        None => (false, line),
    };
    let after = strip_prefix_ignore_case(line, keyword)?.trim_start_matches(MARKS);
    let rest = match after.trim_start().strip_prefix(':') {
        Some(rest) => rest,
        None if at && after.starts_with(char::is_whitespace) => after,
        None => return None,
    };
    Some(
        rest.trim_start_matches(MARKS)
            .trim_start()
            .trim_start_matches(MARKS),
    )
}

fn trim_separators(text: &str) -> &str {
    text.trim_start_matches(|c: char| {
        c.is_whitespace() || matches!(c, '—' | '–' | '-' | ':' | '|' | '·' | ',')
    })
    .trim()
}

pub fn has_needs(text: &str) -> bool {
    text.lines()
        .any(|line| matches!(needs_of(line.trim()), Some(Some(_))))
}

fn needs_of(line: &str) -> Option<Option<Vec<Need>>> {
    let mut rest = field_of(line, "needs")?;
    let mut numbers: Vec<usize> = Vec::new();
    while let Some((number, after)) = block_number(rest) {
        numbers.push(number);
        rest = after;
        let next = rest.trim_start();
        let listed = next.strip_prefix([',', '&']);
        let last = listed.unwrap_or(next).trim_start();
        let next = strip_prefix_ignore_case(last, "and ").or(listed);
        match next {
            Some(next) if block_number(next).is_some() => rest = next,
            _ => break,
        }
    }
    if numbers.is_empty() {
        return Some(None);
    }
    let what = trim_separators(rest.trim_start_matches('.'));
    Some(Some(
        numbers
            .into_iter()
            .map(|number| Need {
                number,
                what: what.to_owned(),
            })
            .collect(),
    ))
}

fn block_number(text: &str) -> Option<(usize, &str)> {
    let opening =
        |c: char| c.is_whitespace() || MARKS.contains(&c) || matches!(c, '@' | '#' | '[' | '(');
    let text = text.trim_start_matches(opening);
    let text = ["blocks ", "block "]
        .iter()
        .find_map(|word| strip_prefix_ignore_case(text, word))
        .unwrap_or(text)
        .trim_start_matches(opening);
    let digits = text.bytes().take_while(u8::is_ascii_digit).count();
    let (number, rest) = text.split_at(digits);
    let word = rest.strip_prefix(['-', '–', '.']).unwrap_or(rest);
    if word.starts_with(|c: char| c.is_alphanumeric()) {
        return None;
    }
    let rest = rest.trim_start_matches(|c: char| MARKS.contains(&c) || matches!(c, ')' | ']'));
    Some((number.parse().ok()?, rest))
}

fn add_needs(needs: &mut Vec<Need>, found: Vec<Need>) -> usize {
    needs.retain(|known| {
        !known.what.is_empty()
            || !found
                .iter()
                .any(|need| need.number == known.number && !need.what.is_empty())
    });
    let before = needs.len();
    for need in found {
        if !needs.iter().any(|known| known.number == need.number) {
            needs.push(need);
        }
    }
    needs.len() - before
}

fn impact_of(line: &str, format: &Format) -> Option<Option<Impact>> {
    let rest = field_of(line, "impact")?;
    let end = rest
        .find(|c: char| !c.is_ascii_alphanumeric())
        .unwrap_or(rest.len());
    let Some(kind) = format.recognize(&rest[..end]) else {
        return Some(None);
    };
    let after_kind = &rest[end..];
    let closed = after_kind.trim_start_matches(MARKS);
    let after_kind = if closed.is_empty() || closed.starts_with(char::is_whitespace) {
        closed
    } else {
        after_kind
    };
    Some(Some(Impact {
        kind,
        evidence: trim_separators(after_kind).to_owned(),
    }))
}

fn add_impact(impacts: &mut Vec<Impact>, impact: Impact) -> bool {
    let fits =
        impacts.len() < MAX_IMPACTS && !impacts.iter().any(|known| known.kind == impact.kind);
    if fits {
        impacts.push(impact);
    }
    fits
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
        Tag::Module(Module::ALL.into_iter().find(|module| {
            module
                .tag()
                .is_some_and(|tag| tag.eq_ignore_ascii_case(word))
        })?)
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
        impacts: Vec::new(),
        needs: Vec::new(),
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
    pub deleted: bool,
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
}

impl PlacedBlock {
    pub fn lines(&self) -> u32 {
        self.added + self.removed
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Layout {
    pub blocks: Vec<PlacedBlock>,
    pub deleted: Vec<Placement>,
    pub rest: Vec<Placement>,
    pub hidden: Vec<usize>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Audit {
    pub layout: Layout,
    pub empty_blocks: Vec<usize>,
    pub unmatched_links: Vec<Link>,
    pub dropped_needs: Vec<(usize, Need)>,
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
    let under = under_folder(files, &link.path);
    let kept: Vec<usize> = under
        .iter()
        .copied()
        .filter(|&file| !files[file].deleted && !files[file].hidden)
        .collect();
    if kept.is_empty() {
        (under, FOLDER)
    } else {
        (
            under
                .into_iter()
                .filter(|&file| !files[file].deleted)
                .collect(),
            FOLDER,
        )
    }
}

pub fn resolve(overview: &Overview, files: &[FileInput]) -> Layout {
    audit(overview, files).layout
}

pub fn audit(overview: &Overview, files: &[FileInput]) -> Audit {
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
    let mut unmatched_links: Vec<Link> = Vec::new();
    for (block_ix, block) in overview.blocks.iter().enumerate() {
        for link in &block.links {
            let (targets, precision) = link_targets(link, files);
            let mut matched = false;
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
                    matched = true;
                    let claim = (precision, block_ix);
                    if best[atom].is_none_or(|current| claim < current) {
                        best[atom] = Some(claim);
                    }
                }
            }
            if !matched && !unmatched_links.contains(link) {
                unmatched_links.push(link.clone());
            }
        }
    }
    let mut per_block: Vec<Vec<(usize, Option<usize>)>> = vec![Vec::new(); overview.blocks.len()];
    let mut deleted = Vec::new();
    let mut rest = Vec::new();
    for (atom, claim) in atoms.iter().zip(&best) {
        match claim {
            Some((_, block)) => per_block[*block].push(*atom),
            None if files[atom.0].deleted => deleted.push(*atom),
            None => rest.push(*atom),
        }
    }
    let empty_blocks: Vec<usize> = per_block
        .iter()
        .enumerate()
        .filter(|(_, atoms)| atoms.is_empty())
        .map(|(block, _)| block)
        .collect();
    let blocks = per_block
        .iter()
        .enumerate()
        .filter(|(_, atoms)| !atoms.is_empty())
        .map(|(block, atoms)| {
            let placed = placements(atoms, files);
            let added: u32 = placed.iter().map(|placement| placement.added).sum();
            let removed: u32 = placed.iter().map(|placement| placement.removed).sum();
            PlacedBlock {
                block,
                files: placed,
                added,
                removed,
            }
        })
        .collect();
    let layout = Layout {
        blocks,
        deleted: placements(&deleted, files),
        rest: placements(&rest, files),
        hidden: files
            .iter()
            .enumerate()
            .filter(|(_, file)| file.hidden)
            .map(|(ix, _)| ix)
            .collect(),
    };
    let dropped_needs = layout
        .blocks
        .iter()
        .flat_map(|placed| {
            let block = placed.block;
            overview.blocks[block]
                .needs
                .iter()
                .map(move |need| (block, need))
        })
        .filter(|(block, need)| {
            !need.usable(*block) || empty_blocks.iter().any(|&ix| ix + 1 == need.number)
        })
        .map(|(block, need)| (block, need.clone()))
        .collect();
    Audit {
        layout,
        empty_blocks,
        unmatched_links,
        dropped_needs,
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
    if pattern.is_empty() || pattern.starts_with('!') || pattern.contains('{') {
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
