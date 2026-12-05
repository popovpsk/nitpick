use std::collections::{BTreeMap, HashMap, HashSet};

use crate::line_map::parse_hunk_header;

const WINDOW: usize = 3;
const MIN_LINES: usize = 4;
const MIN_CHARS: usize = 60;
const MAX_SEED_HITS: usize = 8;
const MAX_MERGE_GAP: usize = 4;
const MAX_EDGE_ABSORB: usize = 2;
const MAX_SIMILAR_TOKENS: usize = 128;
const MIN_MATCH_NUM: usize = 7;
const MIN_MATCH_DEN: usize = 10;
const MAX_INDEXED_LINES: usize = 50_000;
const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MovedSpan {
    pub file: usize,
    pub start: u32,
    pub end: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MovedBlock {
    pub from: MovedSpan,
    pub to: MovedSpan,
    pub edited: bool,
}

struct NormLine {
    line: u32,
    norm: String,
    chars: usize,
    hash: u64,
}

struct Run {
    file: usize,
    change_id: usize,
    lines: Vec<NormLine>,
}

struct ExactMatch {
    rem: usize,
    r_start: usize,
    r_end: usize,
    add: usize,
    a_start: usize,
    a_end: usize,
    chars: usize,
}

struct Merged {
    r_start: usize,
    r_end: usize,
    a_start: usize,
    a_end: usize,
    matched_lines: usize,
    matched_chars: usize,
    edited: bool,
}

pub fn detect(sections: &[&str]) -> Vec<MovedBlock> {
    let (rem_runs, add_runs) = extract_runs(sections);
    if rem_runs.is_empty() || add_runs.is_empty() {
        return Vec::new();
    }

    let mut rem_used: Vec<Vec<bool>> = rem_runs
        .iter()
        .map(|run| vec![false; run.lines.len()])
        .collect();
    let mut add_used: Vec<Vec<bool>> = add_runs
        .iter()
        .map(|run| vec![false; run.lines.len()])
        .collect();

    cancel_in_place_matches(&rem_runs, &add_runs, &mut rem_used, &mut add_used);

    let mut seeds: HashMap<u64, Vec<(usize, usize)>> = HashMap::new();
    for (add_ix, run) in add_runs.iter().enumerate() {
        if run.lines.len() < WINDOW {
            continue;
        }
        for pos in 0..=run.lines.len() - WINDOW {
            if add_used[add_ix][pos..pos + WINDOW].iter().any(|&u| u) {
                continue;
            }
            let key = window_hash(&run.lines[pos..pos + WINDOW]);
            let entry = seeds.entry(key).or_default();
            if entry.len() <= MAX_SEED_HITS {
                entry.push((add_ix, pos));
            }
        }
    }

    let mut candidates: Vec<ExactMatch> = Vec::new();
    let mut seen_starts: HashSet<(usize, usize, usize, usize)> = HashSet::new();
    for (rem_ix, rem) in rem_runs.iter().enumerate() {
        if rem.lines.len() < WINDOW {
            continue;
        }
        for r_pos in 0..=rem.lines.len() - WINDOW {
            if rem_used[rem_ix][r_pos..r_pos + WINDOW].iter().any(|&u| u) {
                continue;
            }
            let key = window_hash(&rem.lines[r_pos..r_pos + WINDOW]);
            let Some(hits) = seeds.get(&key) else {
                continue;
            };
            if hits.len() > MAX_SEED_HITS {
                continue;
            }
            let prev_seeded = r_pos > 0
                && !rem_used[rem_ix][r_pos - 1]
                && seeds
                    .get(&window_hash(&rem.lines[r_pos - 1..r_pos - 1 + WINDOW]))
                    .is_some_and(|prev_hits| prev_hits.len() <= MAX_SEED_HITS);
            for &(add_ix, a_pos) in hits {
                let add = &add_runs[add_ix];
                if rem.file == add.file && rem.change_id == add.change_id {
                    continue;
                }
                if prev_seeded
                    && a_pos > 0
                    && !add_used[add_ix][a_pos - 1]
                    && rem.lines[r_pos - 1].norm == add.lines[a_pos - 1].norm
                {
                    continue;
                }
                if !lines_equal(
                    &rem.lines[r_pos..r_pos + WINDOW],
                    &add.lines[a_pos..a_pos + WINDOW],
                ) {
                    continue;
                }
                let mut back = 0;
                while r_pos > back
                    && a_pos > back
                    && !rem_used[rem_ix][r_pos - 1 - back]
                    && !add_used[add_ix][a_pos - 1 - back]
                    && rem.lines[r_pos - 1 - back].norm == add.lines[a_pos - 1 - back].norm
                {
                    back += 1;
                }
                let r_start = r_pos - back;
                let a_start = a_pos - back;
                if !seen_starts.insert((rem_ix, r_start, add_ix, a_start)) {
                    continue;
                }
                let mut fwd = WINDOW;
                while r_pos + fwd < rem.lines.len()
                    && a_pos + fwd < add.lines.len()
                    && !rem_used[rem_ix][r_pos + fwd]
                    && !add_used[add_ix][a_pos + fwd]
                    && rem.lines[r_pos + fwd].norm == add.lines[a_pos + fwd].norm
                {
                    fwd += 1;
                }
                let r_end = r_pos + fwd;
                let a_end = a_pos + fwd;
                let chars = rem.lines[r_start..r_end]
                    .iter()
                    .map(|line| line.chars)
                    .sum();
                candidates.push(ExactMatch {
                    rem: rem_ix,
                    r_start,
                    r_end,
                    add: add_ix,
                    a_start,
                    a_end,
                    chars,
                });
            }
        }
    }

    let mut pair_totals: HashMap<(usize, usize), usize> = HashMap::new();
    for candidate in &candidates {
        *pair_totals
            .entry((candidate.rem, candidate.add))
            .or_default() += candidate.r_end - candidate.r_start;
    }

    candidates.sort_by(|a, b| {
        let len_a = a.r_end - a.r_start;
        let len_b = b.r_end - b.r_start;
        let total_a = pair_totals.get(&(a.rem, a.add)).copied().unwrap_or(0);
        let total_b = pair_totals.get(&(b.rem, b.add)).copied().unwrap_or(0);
        len_b
            .cmp(&len_a)
            .then_with(|| total_b.cmp(&total_a))
            .then_with(|| b.chars.cmp(&a.chars))
            .then_with(|| rem_runs[a.rem].file.cmp(&rem_runs[b.rem].file))
            .then_with(|| a.r_start.cmp(&b.r_start))
            .then_with(|| add_runs[a.add].file.cmp(&add_runs[b.add].file))
            .then_with(|| a.a_start.cmp(&b.a_start))
    });

    let mut grouped: BTreeMap<(usize, usize), Vec<ExactMatch>> = BTreeMap::new();
    for candidate in candidates {
        let mut r = candidate.r_start;
        let mut a = candidate.a_start;
        while r < candidate.r_end {
            if rem_used[candidate.rem][r] || add_used[candidate.add][a] {
                r += 1;
                a += 1;
                continue;
            }
            let r_start = r;
            let a_start = a;
            while r < candidate.r_end && !rem_used[candidate.rem][r] && !add_used[candidate.add][a]
            {
                r += 1;
                a += 1;
            }
            let len = r - r_start;
            if len >= WINDOW {
                for offset in 0..len {
                    rem_used[candidate.rem][r_start + offset] = true;
                    add_used[candidate.add][a_start + offset] = true;
                }
                let chars = rem_runs[candidate.rem].lines[r_start..r]
                    .iter()
                    .map(|line| line.chars)
                    .sum();
                grouped
                    .entry((candidate.rem, candidate.add))
                    .or_default()
                    .push(ExactMatch {
                        rem: candidate.rem,
                        r_start,
                        r_end: r,
                        add: candidate.add,
                        a_start,
                        a_end: a,
                        chars,
                    });
            }
        }
    }

    let mut out: Vec<MovedBlock> = Vec::new();
    for ((rem_ix, add_ix), mut matches) in grouped {
        matches.sort_by_key(|m| m.r_start);
        let mut merged: Vec<Merged> = Vec::new();
        for item in matches {
            let item_len = item.r_end - item.r_start;
            if let Some(prev) = merged.last_mut()
                && item.r_start >= prev.r_end
                && item.a_start >= prev.a_end
            {
                let r_gap = item.r_start - prev.r_end;
                let a_gap = item.a_start - prev.a_end;
                let gap_free = !rem_used[rem_ix][prev.r_end..item.r_start]
                    .iter()
                    .any(|&u| u)
                    && !add_used[add_ix][prev.a_end..item.a_start]
                        .iter()
                        .any(|&u| u);
                let new_r_len = item.r_end - prev.r_start;
                let new_a_len = item.a_end - prev.a_start;
                let new_matched = prev.matched_lines + item_len;
                if r_gap <= MAX_MERGE_GAP
                    && a_gap <= MAX_MERGE_GAP
                    && gap_free
                    && ratio_ok(new_matched, new_r_len.max(new_a_len))
                {
                    for u in &mut rem_used[rem_ix][prev.r_end..item.r_start] {
                        *u = true;
                    }
                    for u in &mut add_used[add_ix][prev.a_end..item.a_start] {
                        *u = true;
                    }
                    prev.r_end = item.r_end;
                    prev.a_end = item.a_end;
                    prev.matched_lines = new_matched;
                    prev.matched_chars += item.chars;
                    if r_gap > 0 || a_gap > 0 {
                        prev.edited = true;
                    }
                    continue;
                }
            }
            merged.push(Merged {
                r_start: item.r_start,
                r_end: item.r_end,
                a_start: item.a_start,
                a_end: item.a_end,
                matched_lines: item_len,
                matched_chars: item.chars,
                edited: false,
            });
        }

        let rem = &rem_runs[rem_ix];
        let add = &add_runs[add_ix];
        for block in &mut merged {
            extend_backward(
                rem,
                add,
                &mut rem_used[rem_ix],
                &mut add_used[add_ix],
                block,
            );
            extend_forward(
                rem,
                add,
                &mut rem_used[rem_ix],
                &mut add_used[add_ix],
                block,
            );

            if block.matched_lines < MIN_LINES || block.matched_chars < MIN_CHARS {
                for u in &mut rem_used[rem_ix][block.r_start..block.r_end] {
                    *u = false;
                }
                for u in &mut add_used[add_ix][block.a_start..block.a_end] {
                    *u = false;
                }
                continue;
            }

            for _ in 0..MAX_EDGE_ABSORB {
                if block.r_start == 0 || block.a_start == 0 {
                    break;
                }
                let r_prev = block.r_start - 1;
                let a_prev = block.a_start - 1;
                if rem_used[rem_ix][r_prev]
                    || add_used[add_ix][a_prev]
                    || !lines_similar(&rem.lines[r_prev].norm, &add.lines[a_prev].norm)
                {
                    break;
                }
                let exact = rem.lines[r_prev].norm == add.lines[a_prev].norm;
                let new_matched = block.matched_lines + usize::from(exact);
                let new_r_len = block.r_end - r_prev;
                let new_a_len = block.a_end - a_prev;
                if !ratio_ok(new_matched, new_r_len.max(new_a_len)) {
                    break;
                }
                rem_used[rem_ix][r_prev] = true;
                add_used[add_ix][a_prev] = true;
                block.r_start = r_prev;
                block.a_start = a_prev;
                if exact {
                    block.matched_lines = new_matched;
                    block.matched_chars += rem.lines[r_prev].chars;
                } else {
                    block.edited = true;
                }
            }

            for _ in 0..MAX_EDGE_ABSORB {
                if block.r_end >= rem.lines.len() || block.a_end >= add.lines.len() {
                    break;
                }
                let r_next = block.r_end;
                let a_next = block.a_end;
                if rem_used[rem_ix][r_next]
                    || add_used[add_ix][a_next]
                    || !lines_similar(&rem.lines[r_next].norm, &add.lines[a_next].norm)
                {
                    break;
                }
                let exact = rem.lines[r_next].norm == add.lines[a_next].norm;
                let new_matched = block.matched_lines + usize::from(exact);
                let new_r_len = (r_next + 1) - block.r_start;
                let new_a_len = (a_next + 1) - block.a_start;
                if !ratio_ok(new_matched, new_r_len.max(new_a_len)) {
                    break;
                }
                rem_used[rem_ix][r_next] = true;
                add_used[add_ix][a_next] = true;
                block.r_end = r_next + 1;
                block.a_end = a_next + 1;
                if exact {
                    block.matched_lines = new_matched;
                    block.matched_chars += rem.lines[r_next].chars;
                } else {
                    block.edited = true;
                }
            }

            out.push(MovedBlock {
                from: MovedSpan {
                    file: rem.file,
                    start: rem.lines[block.r_start].line,
                    end: rem.lines[block.r_end - 1].line,
                },
                to: MovedSpan {
                    file: add.file,
                    start: add.lines[block.a_start].line,
                    end: add.lines[block.a_end - 1].line,
                },
                edited: block.edited,
            });
        }
    }

    out.sort_by_key(|block| {
        (
            block.from.file,
            block.from.start,
            block.to.file,
            block.to.start,
        )
    });
    out
}

fn extend_backward(
    rem: &Run,
    add: &Run,
    rem_used: &mut [bool],
    add_used: &mut [bool],
    block: &mut Merged,
) {
    loop {
        let r_avail = unclaimed_before(rem_used, block.r_start);
        let a_avail = unclaimed_before(add_used, block.a_start);
        let mut found = None;
        for r_gap in 0..=MAX_EDGE_ABSORB.min(r_avail) {
            for a_gap in 0..=MAX_EDGE_ABSORB.min(a_avail) {
                if r_gap == 0 && a_gap == 0 {
                    continue;
                }
                if r_gap >= r_avail || a_gap >= a_avail {
                    continue;
                }
                let r_end = block.r_start - r_gap;
                let a_end = block.a_start - a_gap;
                let mut len = 0;
                while len < r_avail - r_gap
                    && len < a_avail - a_gap
                    && rem.lines[r_end - 1 - len].norm == add.lines[a_end - 1 - len].norm
                {
                    len += 1;
                }
                if len >= 2 {
                    let new_r_start = r_end - len;
                    let new_a_start = a_end - len;
                    let new_matched = block.matched_lines + len;
                    let span = (block.r_end - new_r_start).max(block.a_end - new_a_start);
                    if ratio_ok(new_matched, span) {
                        found = Some((new_r_start, new_a_start, r_end, len));
                        break;
                    }
                }
            }
            if found.is_some() {
                break;
            }
        }
        let Some((new_r_start, new_a_start, r_end, len)) = found else {
            break;
        };
        for u in &mut rem_used[new_r_start..block.r_start] {
            *u = true;
        }
        for u in &mut add_used[new_a_start..block.a_start] {
            *u = true;
        }
        let added_chars: usize = rem.lines[new_r_start..r_end]
            .iter()
            .map(|line| line.chars)
            .sum();
        block.r_start = new_r_start;
        block.a_start = new_a_start;
        block.matched_lines += len;
        block.matched_chars += added_chars;
        block.edited = true;
    }
}

fn extend_forward(
    rem: &Run,
    add: &Run,
    rem_used: &mut [bool],
    add_used: &mut [bool],
    block: &mut Merged,
) {
    loop {
        let r_avail = unclaimed_after(rem_used, block.r_end);
        let a_avail = unclaimed_after(add_used, block.a_end);
        let mut found = None;
        for r_gap in 0..=MAX_EDGE_ABSORB.min(r_avail) {
            for a_gap in 0..=MAX_EDGE_ABSORB.min(a_avail) {
                if r_gap == 0 && a_gap == 0 {
                    continue;
                }
                if r_gap >= r_avail || a_gap >= a_avail {
                    continue;
                }
                let r_start = block.r_end + r_gap;
                let a_start = block.a_end + a_gap;
                let mut len = 0;
                while len < r_avail - r_gap
                    && len < a_avail - a_gap
                    && rem.lines[r_start + len].norm == add.lines[a_start + len].norm
                {
                    len += 1;
                }
                if len >= 2 {
                    let new_r_end = r_start + len;
                    let new_a_end = a_start + len;
                    let new_matched = block.matched_lines + len;
                    let span = (new_r_end - block.r_start).max(new_a_end - block.a_start);
                    if ratio_ok(new_matched, span) {
                        found = Some((r_start, new_r_end, new_a_end, len));
                        break;
                    }
                }
            }
            if found.is_some() {
                break;
            }
        }
        let Some((r_start, new_r_end, new_a_end, len)) = found else {
            break;
        };
        for u in &mut rem_used[block.r_end..new_r_end] {
            *u = true;
        }
        for u in &mut add_used[block.a_end..new_a_end] {
            *u = true;
        }
        let added_chars: usize = rem.lines[r_start..new_r_end]
            .iter()
            .map(|line| line.chars)
            .sum();
        block.r_end = new_r_end;
        block.a_end = new_a_end;
        block.matched_lines += len;
        block.matched_chars += added_chars;
        block.edited = true;
    }
}

fn cancel_in_place_matches(
    rem_runs: &[Run],
    add_runs: &[Run],
    rem_used: &mut [Vec<bool>],
    add_used: &mut [Vec<bool>],
) {
    let mut add_by_change: HashMap<(usize, usize), usize> = HashMap::new();
    for (ix, run) in add_runs.iter().enumerate() {
        add_by_change.insert((run.file, run.change_id), ix);
    }
    for (rem_ix, rem) in rem_runs.iter().enumerate() {
        let Some(&add_ix) = add_by_change.get(&(rem.file, rem.change_id)) else {
            continue;
        };
        let add = &add_runs[add_ix];
        if rem.lines.len() < WINDOW || add.lines.len() < WINDOW {
            continue;
        }
        let mut local_seeds: HashMap<u64, Vec<usize>> = HashMap::new();
        for pos in 0..=add.lines.len() - WINDOW {
            let key = window_hash(&add.lines[pos..pos + WINDOW]);
            let entry = local_seeds.entry(key).or_default();
            if entry.len() <= MAX_SEED_HITS {
                entry.push(pos);
            }
        }
        for r_pos in 0..=rem.lines.len() - WINDOW {
            if rem_used[rem_ix][r_pos..r_pos + WINDOW].iter().any(|&u| u) {
                continue;
            }
            let key = window_hash(&rem.lines[r_pos..r_pos + WINDOW]);
            let Some(hits) = local_seeds.get(&key) else {
                continue;
            };
            if hits.len() > MAX_SEED_HITS {
                continue;
            }
            let best = hits
                .iter()
                .filter_map(|&a_pos| {
                    if add_used[add_ix][a_pos..a_pos + WINDOW].iter().any(|&u| u)
                        || !lines_equal(
                            &rem.lines[r_pos..r_pos + WINDOW],
                            &add.lines[a_pos..a_pos + WINDOW],
                        )
                    {
                        return None;
                    }
                    let mut len = WINDOW;
                    while r_pos + len < rem.lines.len()
                        && a_pos + len < add.lines.len()
                        && !rem_used[rem_ix][r_pos + len]
                        && !add_used[add_ix][a_pos + len]
                        && rem.lines[r_pos + len].norm == add.lines[a_pos + len].norm
                    {
                        len += 1;
                    }
                    Some((len, a_pos))
                })
                .max_by_key(|&(len, _)| len);
            if let Some((len, a_pos)) = best {
                for offset in 0..len {
                    rem_used[rem_ix][r_pos + offset] = true;
                    add_used[add_ix][a_pos + offset] = true;
                }
            }
        }
    }
}

fn lines_similar(a: &str, b: &str) -> bool {
    if a == b {
        return true;
    }
    fn words(text: &str) -> Option<Vec<&str>> {
        let mut out = Vec::new();
        for token in text
            .split(|c: char| !c.is_alphanumeric() && c != '_')
            .filter(|w| !w.is_empty())
        {
            if out.len() >= MAX_SIMILAR_TOKENS {
                return None;
            }
            out.push(token);
        }
        out.sort_unstable();
        Some(out)
    }
    let (Some(wa), Some(wb)) = (words(a), words(b)) else {
        return false;
    };
    let min = wa.len().min(wb.len());
    if min == 0 {
        return false;
    }
    let (mut i, mut j, mut shared) = (0, 0, 0);
    while i < wa.len() && j < wb.len() {
        match wa[i].cmp(wb[j]) {
            std::cmp::Ordering::Equal => {
                shared += 1;
                i += 1;
                j += 1;
            }
            std::cmp::Ordering::Less => i += 1,
            std::cmp::Ordering::Greater => j += 1,
        }
    }
    shared * 2 >= min
}

fn ratio_ok(matched: usize, span: usize) -> bool {
    matched * MIN_MATCH_DEN >= span * MIN_MATCH_NUM
}

fn unclaimed_before(used: &[bool], pos: usize) -> usize {
    used[..pos].iter().rev().take_while(|&&u| !u).count()
}

fn unclaimed_after(used: &[bool], pos: usize) -> usize {
    used[pos..].iter().take_while(|&&u| !u).count()
}

fn lines_equal(a: &[NormLine], b: &[NormLine]) -> bool {
    a.len() == b.len()
        && a.iter()
            .zip(b)
            .all(|(x, y)| x.hash == y.hash && x.norm == y.norm)
}

fn line_hash(text: &str) -> u64 {
    let mut hash = FNV_OFFSET;
    for byte in text.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(FNV_PRIME);
    }
    hash
}

fn window_hash(window: &[NormLine]) -> u64 {
    let mut hash = FNV_OFFSET;
    for line in window {
        for byte in line.hash.to_le_bytes() {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(FNV_PRIME);
        }
    }
    hash
}

fn make_norm_line(line: u32, text: &str) -> Option<NormLine> {
    let norm = text.trim();
    if norm.is_empty() {
        return None;
    }
    let chars = norm.chars().filter(|c| !c.is_whitespace()).count();
    let hash = line_hash(norm);
    Some(NormLine {
        line,
        norm: norm.to_owned(),
        chars,
        hash,
    })
}

fn extract_runs(sections: &[&str]) -> (Vec<Run>, Vec<Run>) {
    let mut rem_runs: Vec<Run> = Vec::new();
    let mut add_runs: Vec<Run> = Vec::new();
    let mut total_lines = 0usize;

    for (file, section) in sections.iter().enumerate() {
        if total_lines >= MAX_INDEXED_LINES {
            break;
        }
        let mut old_line = 0u32;
        let mut new_line = 0u32;
        let mut old_left = 0u32;
        let mut new_left = 0u32;
        let mut in_change = false;
        let mut change_id = 0usize;
        let mut cur_rem: Vec<NormLine> = Vec::new();
        let mut cur_add: Vec<NormLine> = Vec::new();

        let flush = |rem_runs: &mut Vec<Run>,
                     add_runs: &mut Vec<Run>,
                     cur_rem: &mut Vec<NormLine>,
                     cur_add: &mut Vec<NormLine>,
                     change_id: usize| {
            if !cur_rem.is_empty() {
                rem_runs.push(Run {
                    file,
                    change_id,
                    lines: std::mem::take(cur_rem),
                });
            }
            if !cur_add.is_empty() {
                add_runs.push(Run {
                    file,
                    change_id,
                    lines: std::mem::take(cur_add),
                });
            }
        };

        for raw in section.split('\n') {
            if total_lines >= MAX_INDEXED_LINES {
                break;
            }
            let line = raw.strip_suffix('\r').unwrap_or(raw);
            if old_left > 0 || new_left > 0 {
                match line.as_bytes().first() {
                    Some(b'-') if old_left > 0 => {
                        if !in_change {
                            in_change = true;
                            change_id += 1;
                        }
                        if total_lines < MAX_INDEXED_LINES
                            && let Some(norm) = make_norm_line(old_line, &line[1..])
                        {
                            cur_rem.push(norm);
                            total_lines += 1;
                        }
                        old_line = old_line.saturating_add(1);
                        old_left -= 1;
                    }
                    Some(b'+') if new_left > 0 => {
                        if !in_change {
                            in_change = true;
                            change_id += 1;
                        }
                        if total_lines < MAX_INDEXED_LINES
                            && let Some(norm) = make_norm_line(new_line, &line[1..])
                        {
                            cur_add.push(norm);
                            total_lines += 1;
                        }
                        new_line = new_line.saturating_add(1);
                        new_left -= 1;
                    }
                    Some(b'\\') => {}
                    Some(b' ') | None if old_left > 0 && new_left > 0 => {
                        if in_change {
                            flush(
                                &mut rem_runs,
                                &mut add_runs,
                                &mut cur_rem,
                                &mut cur_add,
                                change_id,
                            );
                            in_change = false;
                        }
                        old_line = old_line.saturating_add(1);
                        new_line = new_line.saturating_add(1);
                        old_left -= 1;
                        new_left -= 1;
                    }
                    _ => {
                        if in_change {
                            flush(
                                &mut rem_runs,
                                &mut add_runs,
                                &mut cur_rem,
                                &mut cur_add,
                                change_id,
                            );
                            in_change = false;
                        }
                        old_left = 0;
                        new_left = 0;
                    }
                }
                if old_left > 0 || new_left > 0 {
                    continue;
                }
                if line.starts_with(['+', '-', ' ', '\\']) || line.is_empty() {
                    if in_change {
                        flush(
                            &mut rem_runs,
                            &mut add_runs,
                            &mut cur_rem,
                            &mut cur_add,
                            change_id,
                        );
                        in_change = false;
                    }
                    continue;
                }
            }
            if in_change {
                flush(
                    &mut rem_runs,
                    &mut add_runs,
                    &mut cur_rem,
                    &mut cur_add,
                    change_id,
                );
                in_change = false;
            }
            if line.starts_with("@@ ")
                && let Some((old, new)) = parse_hunk_header(line)
            {
                (old_line, old_left) = old;
                (new_line, new_left) = new;
                if old_line == 0 {
                    old_line = 1;
                }
                if new_line == 0 {
                    new_line = 1;
                }
            }
        }
        if in_change {
            flush(
                &mut rem_runs,
                &mut add_runs,
                &mut cur_rem,
                &mut cur_add,
                change_id,
            );
        }
    }

    (rem_runs, add_runs)
}
