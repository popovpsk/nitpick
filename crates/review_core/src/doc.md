# review_core

The review model the UI draws: the changed-file tree with folder compression and viewed
roll-up, the per-repository store of "viewed" marks, the map from a diff line to the
old/new line pair GitLab positions need, where blame chips go, the `diff:` links the review
assistant writes and the app follows, the fuzzy matcher every picker filters with, the syntax
language of paths the diff component does not recognise, the check an SVG passes before
the image preview renders it, the text edits behind the comment editor's formatting buttons,
the block diff of a Markdown file's rendered view, the anchor that keeps a local note on its
line, and the assistant overview's line grammar with its layout over the patch's runs of
changed lines. GPUI-free and git-free; only the store
does file I/O.

Not here: producing the file list or the patch (`git_repo`), talking to GitLab or GitHub (`forge`),
drawing the tree or deciding when to save (`nitpick/src/review/doc.md`), the picker UI
(`nitpick/src/picker.rs`).

## Files

- `tree.rs` — `FileTree::build` from `TreeFile`s (`build_with` leaves out files a filter
  rejects and keeps the others' indices; `build_shaped` with a `TreeShape` builds a flat
  list sorted by path or a tree without folder compression; `progress_tracked` counts only
  the files a filter tracks), `rows` / `rows_with` (the visible rows for a set of
  collapsed folder paths), `progress` (viewed/total per node), `file_order`, `ancestors`,
  `completed_folders` (the ancestor folders of some files whose progress is complete);
  `section_rows` (the tree's block mode: for several trees, each one's header then its rows,
  `SectionRow`) and `section_entries` (every (section, file) in display order).
- `viewed.rs` — `ViewedStore`, the in-memory viewed map (`from_marks`, `is_viewed`,
  `set_viewed`, `covering_marks`: the marks that make a file count as viewed,
  `is_run_viewed`: a run's mark; persistence is `app_db`'s), `fingerprint`,
  `fingerprint_blobs`, `run_fingerprint` (a run mark is a mark whose fingerprint is
  `run:<key>`; it has no `..`, so the blob chains never see it), `write_atomic` (owner-only on Unix from the first byte; the
  temp-file-and-rename write the JSON settings use).
- `line_map.rs` — `file_spans(patch)`: the byte range of each `diff --git` file section, in
  patch order; `line_maps(patch)`: one `LineMap` per `diff --git` file in patch order;
  `LineMap::locate(side, line)` → `LineKind` (context with both numbers, added, removed);
  `new_line_for_old(old)` → the new number of an unchanged old line (none for a removed one);
  `LineMap::run_keys()` → each run's content key (FNV-1a of its `-`/`+` lines without a
  trailing `\r`, so CRLF and LF versions share it, plus
  `-n`, the count of earlier runs with the same content, so repeats differ);
  `LineMap::changes()` → each run of changed lines (`Change`: its first line, an anchor
  up to two context lines above it within the hunk, else the first line, and its extent on
  each side as a `Span`: the removed and the added lines, a zero-length span being the point
  where the other side's lines go; `Span::touches` a line range, `Change::lines` counts both);
  `LineMap::rows()` → the patch's rows in display order (removed lines before the added
  lines of a change); `LineMap::shown_lines(side, context, min_folded)` → which lines of a
  side the diff shows with unchanged lines folded, and `shown_block_starts` → the first
  line of each such block; `near_change(line, context)` → whether a line would be inside a
  hunk of a diff with that many context lines (changed lines always are);
  `new_side_line(section, line)` → the text of a new-side line in one file's section (a
  context or added line; `None` for a line the section does not show); `side_lines(section, side)`
  → every line of one side the section shows, with its number.
- `note.rs` — `NoteAnchor` (`capture` a line with its neighbours, `locate` it in a later version
  of the file), `format_notes` (`CopiedNote`s as the text the user pastes to an agent).
- `note_tests.rs` — where a note goes after edits around and on its line, clipping, the copied
  text.
- `blame.rs` — `marker_lines` (the lines a blame chip goes on), `initials` of an author
  name, `tint_index` (a stable palette slot for a commit id).
- `blame_tests.rs` — marker placement, initials, tint stability.
- `diff_link.rs` — `DiffLink { path, range: Option<(Side, first, last)> }` and the `diff:`
  link format the review assistant writes: `parse`, `format`, `extract` (every `diff:`
  link target of a markdown text, in order, repeats kept), `DiffLink::locate(&LineMap)`
  (the first line of the range the patch shows).
- `diff_link_tests.rs` — every form, percent-coding and round trips, refusals, extraction
  from markdown, line checks.
- `feed.rs` — continuous all-files diff focus state machine (`FeedFocus`, `FeedItem`,
  `HeaderRect`, `FeedViewport`, `CollapseAnchor`, `StickyHeader`): reading-line selection,
  collapsed-file skip, pinned selection with directional scroll release, boundary hysteresis,
  zero-header hover fallback, collapse scroll anchoring, and top sticky header placement with
  next-header push-up.
- `feed_tests.rs` — top reading-probe scaling, bottom-entry non-stealing while scrolling
  down, preceding tall-file reconstruction, collapsed-file skipping and all-collapsed
  fallback, boundary hysteresis, programmatic jump-target handoff and scroll-delta release,
  collapse anchor decisions, and sticky header pinning/push-up transitions.
- `fuzzy.rs` — `fuzzy_match(query, text)` → score and matched byte offsets; `rank` over
  `(label, optional detail)` items; `highlight_ranges` (offsets → byte ranges of whole chars).
- `language.rs` — `language_override(path)`: the highlighter language for a path by file
  name, extension, or a `Makefile.*` / `GNUmakefile.*` prefix (unless the extension names
  another language, as in cargo-make's `Makefile.toml`).
- `tests.rs` — tree shape and order, collapse, roll-up, section rows, store round trip and
  expiry, run marks beside file marks, line-map cases including a removed line that looks like
  a `---` header, run extents and content keys, cut patches (context, neighbouring runs, the
  no-newline marker, short-context hunks), language cases.
- `fuzzy_tests.rs` — match positions, ranking order, highlight ranges.
- `hidden.rs` — `HideRules`: gitignore-style patterns (the `ignore` crate's matcher, rooted
  at the repository, global then repository lines so a repository `!pattern` re-shows a
  file); `matching_rule` names the pattern that hid a path; the pattern suggestions the tree
  menu offers (`file_pattern`, `dir_pattern`, `dir_name_pattern`, `family_pattern`), which
  `escape` glob characters and a leading `!`/`#` so `[slug]/` means that folder only;
  `merge_patterns` (an edit applied as a diff against the list it started from);
  `matched_ranges` (the byte ranges of a path that a pattern's literal characters matched,
  for highlighting: wildcards and classes are not highlighted; `{a,b}` alternatives are
  expanded, and failed sub-matches are memoized so `*` runs never backtrack exponentially); a rooted
  path (a drive-like first component on Windows) never matches instead of panicking.
- `hidden_tests.rs` — gitignore cases, re-include, bad patterns, suggestions.
- `svg.rs` — `check_svg(data, max_len, max_pixels)`: the SVG text the image preview may hand
  to gpui's renderer (svgz unpacked), or the `SvgError` that refuses it; `svg_canvas`: the
  root's declared size in px from `width` / `height` (a bare number, `px`, or `in`, `cm`, `mm`,
  `pt`, `pc`, `em`, `ex`; `%` of the `viewBox` side, else missing; another unit counts as
  missing) and `viewBox`, `None` when it declares none (usvg then sizes it by its content). It
  is an estimate, not usvg's own rules (a missing side, `font-size`, CSS, rejected values);
  a caller that bounds memory checks usvg's `Tree::size` and uses this only to refuse an SVG
  that declares no size.
- `svg_tests.rs` — accepted and refused references, entity tricks, svgz limits, embedded
  picture sizes, canvas sizes.
- `timestamp.rs` — `parse_timestamp`: an RFC 3339 / ISO 8601 date-time (`Z` or a `±HH:MM`
  offset, fractional seconds ignored) to Unix seconds, for "updated 3 h ago".
- `timestamp_tests.rs` — the formats GitLab and GitHub send, offsets, leap day, refusals.
- `markdown_edit.rs` — the comment editor's edits as `TextEdit` (the range to replace, its
  text, the selection after it): `toggle_inline` (bold `**`, italic `_`, code `` ` ``,
  strikethrough `~~`; code over several lines becomes `code_block`), `link`,
  `toggle_line_prefix` (quote, bullet, numbered, task), `suggestion` (a ```` ```suggestion ````
  block around the commented line's text, its fence longer than any backtick run in it, so a
  line that is itself a fence does not close it).
- `markdown_edit_tests.rs` — wrap and unwrap, whitespace at the selection's ends, empty
  selections, line prefixes on and off, where the cursor lands.
- `md_diff.rs` — the rendered Markdown diff: `Document::parse` (markdown-rs with GFM and
  front matter) into `Block`s with their byte and line ranges, `render_text` (a block as
  Markdown that renders alone, word marks injected), `diff` (blocks of both versions aligned
  into `Row`s: `Same`, `Changed` with word marks on each side, `Added`, `Removed`),
  `inject_marks`.
- `md_diff_tests.rs` — block splitting, definitions and front matter, hostile documents, alignment, list
  renumbering, where word marks may go.
- `moved.rs` — cross-file and within-file moved-code detection (`detect(sections)` →
  `Vec<MovedBlock>` of `MovedSpan { file, start, end }` pairs and `edited` flag): language-agnostic
  matching of non-empty trimmed lines across removed/added runs.
- `moved_tests.rs` — exact cross-file move with re-indentation, edited moves, same-file moves
  across hunks, in-place re-indentation ignored, small/trivial and repetitive boilerplate ignored,
  split moves, unrelated edge lines not absorbed.
- `overview.rs` — the assistant's overview: `Module` (the switchable parts: `id` for settings,
  `tag` for a module with entries of its own, `enabled` from the disabled list), `Depth`,
  `ImpactKind` (the built-in labels), `CustomLabel`, `Format` (the enabled modules, built-in
  labels and custom labels the prompt asks for and `parse` reads, the `dormant` ids of custom
  labels that are configured but off, and `prompted` without them), `label_id_valid` /
  `label_id_reserved`, `Impact`, `Need` (a block this one builds on, by its number, and what it
  uses), `has_needs` (whether a stored text has a needs line the parser would read), `Overview::links` / `links_among` (the usable needs as `rail::Links`, over all blocks or
  only the shown ones), `Link::format`, `is_ok` (`@ok` confirmation check), `parse` (text → `Overview`: `gist`, the whole change's
  `impacts`, `Block`s with their impacts and `Link`s, `HiddenCandidate`s), `resolve` and `audit` (an
  `Overview` over `FileInput`s → `Layout` / `Audit`: `PlacedBlock`s, the deleted files no block claims,
  the rest as `Placement`s, omitted empty blocks, unmatched links and dropped needs), `match_files` (the path rule `diff:` links and blocks share),
  `fits_one_block` (the no-blocks threshold), `check_hidden` (whether a candidate's pattern
  may be offered), `clip`, the block size hint and the threshold.
- `rail.rs` — the line that joins a block with the blocks it needs and the blocks that need it:
  `Links` (by position in the shown list: `needs`, `users`, a block's `role` for a focus),
  `header` (a block header's `Segment`: the line above and below its node, and the node) and
  `under` (the line past the rows of a block).
- `rail_tests.rs` — the segments around a focus, a focus at either end or alone, no gap between
  neighbouring blocks, needs sorted, unique and pointing back.
- `overview_tests.rs` — the example, introductions and fences, lenient headers, `diff:`,
  `impact:` and `needs:` lines, custom and disabled labels, label ids, streaming, Russian text, clipping,
  modules, the markdown fallback;
  precedence, touching runs from both sides, old paths, folders, hidden and deleted files,
  sizes, every run placed once on several patches, the threshold, hidden-pattern checks.

## Spec

- Tree: folders before files, each level sorted case-insensitively; a folder whose only
  child is one folder is merged into it (`a/b/c`), as GitLab and Zed show them. Node indices
  are pre-order, so a child's index is always greater than its parent's — `progress` relies
  on it to fold in one reverse pass. Collapse state is a set of folder paths kept by the
  caller, so it survives a rebuild of the tree for a refreshed diff.
- `file_order` is the files in tree order; the diff panel lists files in this order so
  scrolling the diff and walking the tree agree.
- Viewed marks are keyed by file path and `fingerprint(old_blob, new_blob)`, not by review:
  a file counts as viewed while both sides stay byte-identical, so any new push that touches
  it un-views it (GitLab behaves the same), and the same change seen through a branch
  comparison or the GitLab MR shares one mark. Marks are stored per repository (its full
  path) in `app_db`.
- A file without its own mark still counts as viewed when marks chain from its old blob to
  its new one in two or more steps (`old → a → new`), of any path: the per-commit diffs of
  every commit that changed it cover the whole change, renames included. The one-step edge
  `old → new` of another path is left out, so an identical change in another file never
  vouches for this one. The search runs backward from the new blob (`into`), since the null
  blob has every added file as a successor. Unmarking such a file must remove the chain too
  (`covering_marks`), or it would stay viewed; it takes only steps between the two blobs,
  never one entering the old blob or leaving the new one, so a loop through the null blob
  (another file's deletion `x → 0`) is kept.
- `line_maps` walks hunks by their declared counts, so a removed line `--- x` or an added
  `+++ y` is never taken for a file header. `file_spans` cuts at every line starting with
  `diff --git `, which needs no hunk counts: a hunk body line always starts with a space,
  `+`, `-` or `\`. Both yield one entry per `diff --git` header, as
  `ui_components::diff::DiffFile::parse` yields one file; the caller checks that the
  `line_maps` and `file_spans` counts match and that each section parses to one file.
- A note's line is found by its text, not its number (`NoteAnchor::locate`): among the lines equal
  to it (trimmed, cut to 400 chars so a minified line is not stored whole) the one sharing the
  most neighbours wins, then the nearest to the old number. Up to 3 lines each side are
  neighbours, compared as a set so an inserted line does not break them, and only those with a
  letter or digit count, since a `}` is next to everything. Unless more than half of them are
  still there the note has no line: repeated blocks (`if err != nil`) share a neighbour or two,
  and a wrong line would put the note on code it was not about.
- `shown_block_starts` mirrors `ui_components::diff`'s default folding (`visible_pairs` in
  `ui_components/src/diff/state.rs`, private): a change shows `context` unchanged lines on each side, a
  removal on the other side counts as a change between two lines of this side, folds
  shorter than `min_folded` stay open, and lines the patch lacks (between short-context
  hunks) never show. Folds the user opens are not known here.
- Blame chips (`marker_lines`): one on the first line of each run of lines from the same
  commit, plus one on every `shown_block_starts` line, so each block the diff shows starts
  with a chip even when its run began inside a fold. `initials`: the first letters of the
  first and last word (split at spaces, `.`, `_`, `-`; the local part of a bare e-mail),
  upper-cased, `?` when there is none. `tint_index` is FNV-1a of the id, so a commit keeps
  its color across files and launches.
- `language_override` answers only for paths `ui_components::diff::detected_language` misses
  (it already knows `Makefile`, `.proto`, `.cs`, `.java`, …), so the two never disagree;
  `None` keeps `ui_components::diff`'s detection. Names are `LanguageRegistry` highlighter names; a
  language whose grammar is not compiled in renders as plain text. File names are matched
  case-insensitively on the last path component, `/` or `\` separated.
- `diff:<path>[#R120[-R135]]`, `L` for the old side, `R` for the new. `parse` normalizes a
  reversed range, takes `#R120-135` (second letter omitted) as the same side, and refuses
  everything else: line 0, mixed sides, a sign or other characters in a number, an empty
  path, a stray `%`, a path that is not UTF-8 once decoded. `format` writes a one-line range
  as `#R120` and encodes every byte of the path except ASCII letters, digits, `-._~` and
  `/`, so a path never breaks a markdown link target; `parse(format(x)) == x` for any path
  and any normalized range. `parse` also takes a raw (unencoded) path, for models that skip
  the encoding.
- `extract` follows CommonMark far enough not to invent links: it reads only the
  destination of an inline link whose `[` is not escaped (plain with balanced parentheses and
  backslash escapes, or `<…>`, which may hold spaces), skips fenced code blocks and inline code
  spans (a line at a time), ignores bare `diff:` text, autolinks and link labels, and drops
  `diff:` targets that do not parse. Repeats are kept because the order of mentions is the
  author's order. `locate` scans at most 4096 lines of a range, so a model's huge
  range cannot stall the UI thread; the file check (does the review contain the path) is the
  caller's.
- Markdown blocks (`md_diff`): every top-level node is a block, except that a list is split
  into its items (a changed item should not mark the whole list) and a run of link
  reference definitions is one block shown as code. Each block's Markdown is rendered on its
  own, so `render_text` appends the definitions whose labels the block names in brackets
  (case and whitespace folded; they render nothing) and `[x][1]` still resolves; appending
  every definition to every block would grow with blocks × definitions. A document whose
  `is_shallow` refuses, or whose parse panics (markdown-rs has inputs that do), is one block
  shown as code (`code_block`), never handed to a Markdown renderer again: the parse runs on a
  background thread, where a panic or the recursive drop of a deep tree overflowing the stack
  would end the app, and gpui-base's renderer parses with the same crate on a 512 KiB thread
  (texts of any size: a short one is parsed again there after the synchronous pass).
  `is_shallow` scans once, without allocating, lines split at `\n` and at a bare `\r` (as
  markdown-rs splits): per line the container depth (`>` quotes, list markers with or without
  text, footnote definitions `[^x]:`, the indent before a marker) is at most `MAX_NESTING`
  (32); per paragraph (reset at a blank line and at a list item, which emphasis cannot cross)
  the `*` and `_` delimiters (not an intraword `_`, not inside a code span matched on the same
  line, not escaped) are at most `MAX_EMPHASIS` (96, so at most 48 levels; gpui-base dies near
  100) and `[` nesting at most `MAX_NESTING`. The lines of a fence opened at column 0 are
  skipped (such a fence is top level, so only its closing fence or the end ends it; an indented
  fence may close with its list item and is scanned), which keeps code in comments from
  counting and lets a refused document shown as code pass. `is_shallow`, `shallow_or_code`,
  `code_block` and `fill_empty_list_items` are public for the other places that render untrusted
  Markdown (`fill_empty_list_items` inserts a space and `\u{00a0}` after the marker of any empty
  GFM `ListItem`, replacing trailing spaces/tabs so five spaces never open an indented code block,
  because gpui-base skips rendering a `ListItem` whose child list is empty; lines without a bare
  list marker outside a top-level fence return `Cow::Borrowed` without parsing). Labels over 999 characters (CommonMark's limit) are not
  looked up, and a document without definitions skips the lookup. Front matter and HTML comments are shown as fenced code, with a
  fence longer than any backtick run inside; an unchanged comment is left out of the rows.
  Blocks are compared by their source with trailing whitespace dropped and an ordered list
  item's number read as 1 (only an item of an ordered list: a paragraph such as "2.0 is out"
  is compared as written), so renumbering a list is not a change. Block line ranges come from
  the parser's positions, so parsing stays linear. Alignment is a patience
  diff over those keys; inside a replaced run an old block pairs with the next new block of
  the same kind whose word similarity is at least 0.5 (in order, skipped new blocks are
  additions), else it is a removal; above 256 candidate pairs it pairs in order without
  scoring. The whole diff has a 1.5 s budget (each pair's similarity 20 ms, each word diff
  50 ms, `similar`'s deadlines, which approximate rather than stop): past it, pairing goes in
  order and no more word marks are made, so a 2 MB file still finishes. Word marks come from a
  word diff of a pair and are kept only inside plain text
  directly under a paragraph or heading, never in code, links, emphasis or HTML (the marks
  are inline HTML, which would break those), never cutting a backslash escape, and never over
  or inside an entity (`&amp;`); whitespace between marks merges them.
- Comment edits (`markdown_edit`) take and return UTF-8 byte offsets, the input's own; a
  selection is clamped to char boundaries. Inline styles wrap the selection without the
  whitespace at its ends (a double-clicked word with its space) and unwrap when the markers
  are just outside or just inside it. Line prefixes apply to every line the selection
  touches (a selection ending at a line start leaves that line alone); they come off when
  every counted line has them (blank lines count only for quotes, which keep the quote
  contiguous with a bare `>`).
- Fuzzy matching: the query's characters (whitespace dropped, case folded per char) must
  appear in order. An fzf-style DP picks the best-scoring alignment, not the greedy first
  one (approximately: the carried run bonus is not part of its state, as in fzf): each matched char scores, a char after `/` or `\` or at the start gets
  the biggest bonus, then after other separators (`-_.` and spaces), then camelCase humps
  and letter→digit; the first query char's bonus counts double; a run of consecutive
  matches carries its first char's bonus; gaps cost a start penalty plus one per skipped
  char. Positions are byte offsets so the UI can highlight with them directly.
- `rank`: an item matches on its label, or on its detail when it has one; a label match
  gets a fixed bonus so a name beats a path, and the better of the two is kept. Ties go to
  the shorter label, then to the given order, so an empty query keeps the caller's order.

- `check_svg` mirrors what usvg 0.46 (gpui's renderer, default options) would open, so
  nothing it lets through can make usvg read a file. svgz (gzip magic) is unpacked here,
  capped at `max_len`, and passed on unpacked, so usvg never unpacks it; a second gzip
  layer is not UTF-8 and is refused. The text is parsed with roxmltree 0.21 and
  `allow_dtd`, as usvg parses it, so hrefs and elements built by entities are seen. Every
  `href` (any namespace) of an `image` or `feImage` must be a data URL, parsed with usvg's
  `data-url` crate, whose type is neither `image/svg+xml` nor `text/plain` (both parse as
  a nested SVG, whose svgz usvg unpacks without a limit). An `feImage` `#id` is refused
  too: when usvg does not keep the target (a `<title>`, a foreign element) it reads `#id`
  as a file path relative to the working directory. usvg reads files through those two
  elements only: re-check that when gpui moves to another usvg.
- An embedded PNG, JPEG, GIF or WebP (the types usvg hands to resvg's decoders) whose
  header gives more than `max_pixels` is refused: resvg decodes it at full size whatever
  size it is drawn at, and zune-jpeg alone allows 16384² pixels. The size is read with
  imagesize 0.14, as usvg reads it; a picture whose size it cannot read usvg skips before
  decoding, so it passes.

- Overview grammar (`parse`): an entry starts at a line whose first word is `@gist`,
  `@block` or a module tag (`@hidden`), after optional `#`, `*`, `>` or `-` decoration and with
  the tag case-folded; every tag the parser knows closes the entry before it, an enabled
  module's or not, so a disabled module's lines never leak into a block. Any other `@word`
  (`@Override`) is text. Text before the first tag, fence lines and a block's non-`diff:` lines
  after its first `diff:` line are dropped. A `diff:` line loses list markers and backticks;
  it is the first Markdown link to `diff:` (through `diff_link::extract`) or else the first
  token starting with `diff:` (surrounding brackets and trailing punctuation cut; a bare
  `diff:` takes the next token, only as the line's first token, so "the diff: it adds…" in a
  reason stays text), parsed by
  `diff_link::parse`; a line whose link does not parse is text. A path ending in `/` is a
  folder and drops its range. A block's first header word is its depth when it is one
  (bracketed, bold or capitalised forms too), else the depth is `skim` and the whole header is
  the title; an empty title is `None` (the UI writes "Block N"). The first non-empty `@gist`
  wins; a gist continues on the next lines up to a blank line. A `@hidden` entry takes its
  header's Markdown link target, else its first token, as the path (a `diff:` token is decoded),
  its first other line as the evidence (later ones, such as a closing remark, are dropped), a
  `pattern:` line as the pattern, else `hidden::file_pattern` of the path. A disabled module's
  entries are dropped at parse, so a stored overview needs no regeneration. An `impact:` line
  (list markers, `*`, `` ` `` and `_` around the keyword and the kind allowed, `@impact <kind>`
  too; "Impact on…" is text) is read anywhere in a block, also after its links; its first word
  (ASCII letters and digits, case-folded) is a known kind: an `ImpactKind` keyword (`config`
  and `removal` are accepted too), the id of a custom label in the `Format` or a dormant one
  (known so its lines are dropped, never kept, like a built-in label turned off; only a deleted
  label's lines are unknown again). `Impact::kind`
  is that id as a string, so the app styles built-in and custom labels alike. The rest, cut of
  the separators before it (spaces, dashes, colons, `|`, `·`, `,`) but not of code marks, is the
  evidence. The lines after it up to a blank or `diff:` line continue that evidence (a wrapped
  line), or are dropped when the impact was not kept. A kind is kept only when the `Format`
  enables it, so a built-in label turned off is dropped like any line of a disabled part.
  A block keeps at most `MAX_IMPACTS`, one per kind, the first one winning. The impact part is
  on when its module is on and at least one label is enabled (`Format::impacts`). With it on, a
  line with an unknown kind is dropped rather than read as the reason; with it off, known kinds
  are dropped (a stored overview never leaks them into a reason) and unknown ones stay text.
  A custom label id is `[a-z][a-z0-9]*`, at most `LABEL_ID_CHARS`, and never a built-in keyword
  or alias (`label_id_reserved`), so a custom id cannot shadow a built-in one. Lines before the first block,
  outside a `@hidden` entry, are the whole change's (`Overview::impacts`, for an overview
  without blocks); later ones outside a block are dropped. A glance block with an impact line
  of a known kind becomes skim whether the module is on or not, so a block with consequences
  never starts folded and `has_blocks` does not depend on the module. A `needs:` line (read as
  leniently as an `impact:` one, anywhere in a block) starts with a block number, or several
  joined by a comma, `&` or "and" that share the reason; the number counts the answer's
  `@block` entries from 1. A number glued to a word ("3-way", "2.5") is not one. The
  first line for a number wins, unless it has no reason, and the lines after it continue the
  reason; after a bare number they are the block's reason when it has none yet. With the module on, a `needs:` line without a number ("needs: none") is dropped but
  the lines after it are kept, since they may be the block's reason; with it off, only lines with a number are, so a reason that starts with "Needs:" stays text. Every
  number is kept at parse, since a streaming answer does not have its later blocks yet. While
  streaming
  (`complete` false) the text after the last line break is not read. No `@gist` and no
  `@block` means the answer is Markdown (`None`). Nothing is clipped here: `clip` (chars, `…`)
  is for the renderer, with `GIST_CHARS`, `TITLE_CHARS`, `WHY_CHARS`.
- Overview layout (`resolve`): the atoms are the runs of `FileInput::runs` (the displayed
  patch's `changes`), or the whole file when it has none. A link finds files by
  `match_files` (current path, else old path; every entry of a repeated path); a folder link,
  or a path that matches no file, takes the files under it by current or old path, leaving out
  deleted files unless the folder holds nothing else (a folder of a cleanup keeps its
  deletions out of the block; a block that is the deletion of a folder still gets it). A range
  claims the runs whose side's `Span` it touches (a zero-length span is touched from `[a, b+1]`)
  and a whole-file atom as a file link would; a file link claims every run, a folder every run
  below it. Each atom goes to the most precise claim (range, then file, then folder), ties to
  the earlier block; atoms of a deleted file (`FileInput::deleted`) nobody claims are
  `Layout::deleted`, other atoms nobody claims are the rest; hidden files are not laid out
  (listed in `Layout::hidden`). `audit` returns the same `Layout` together with `empty_blocks`
  (blocks that received no atoms) and deduplicated `unmatched_links` (links whose targets or
  ranges matched no tracked atom) and `dropped_needs` of the laid-out blocks (not an earlier
  block, an empty one, or no reason), which are exactly the ones `links_among` the laid-out
  blocks leaves out; `is_ok` matches a single non-empty, non-fence `@ok` line. A block keeps only files it got atoms of, a block without atoms
  is left out, so every run of every tracked file is in exactly one block, the deleted list or
  the rest. A `PlacedBlock`'s `added` and `removed` count its atoms' lines (a run's added and
  removed lines; a whole-file atom: the file's `+`/`-`). There is no size limit on a block:
  grouping by meaning comes first, and `BLOCK_LINES` / `BLOCK_FILES` are only the hint the
  prompt gives.
- Rail: a need always points to an earlier block, so what a block needs lies above it and what
  uses it below, and one vertical line shows any graph without crossings: the needs side runs
  from the first need to the focus, the users side from the focus to the last user. Blocks in
  between without a link are passed by. A block without needs and users has no line at all.
- `fits_one_block`: at most `BLOCK_FILES_LIMIT` files and `BLOCK_LINES_LIMIT` changed lines
  (the size hint plus 25%); `Overview::has_blocks` needs two careful or skim blocks.
- `check_hidden` refuses a pattern that starts with `!` or holds a `{` (an alternation could add
  unrelated sets the button's count, taken over this review only, does not show), does not parse, does not hide its
  own path, names a path outside the review, or would hide every tracked file; a path already
  hidden reports `Hidden`; otherwise it counts the tracked files the pattern would hide.
- Continuous diff focus (`feed::FeedFocus`): the reading probe sits at `clamp(height * 0.10, 40, 64)`
  below the viewport top so scrolling down keeps the active file in focus until it leaves the
  top reading edge instead of letting a file newly appearing below steal `Space`. Visible file
  intervals are reconstructed from rendered header bounds (including the file immediately
  preceding the topmost visible header when that header starts below `0`), and frame-to-frame
  scroll delta is measured directly from shared visible headers so trackpad, wheel (even where
  `ScrollBounce` stops propagation) and scrollbar drags behave consistently. Scroll-driven
  selection skips collapsed files unless every visible file is collapsed and keeps the current
  file within a `±16 px` boundary hysteresis band. Programmatic jumps (`pin` from tree
  click, file step, or `Space` advance) hold a short-lived jump target that hands off to
  normal scroll tracking once the target reaches `probe + 16 px` or after `24 px` of user
  scroll; there is no manual click-to-select pin. When a frame transitions from visible headers
  to an empty viewport with a known scroll direction, `sync_frame` advances to the last
  expanded file below the previous headers or retreats to the nearest expanded file before the
  first previous header; viewport resizes and `suppress_next_scroll` ignore single-frame header
  shifts so layout reflows are not treated as user scroll. `plan_collapse` keeps scroll stationary when
  the collapsed file's header has room for the following file, anchors the collapsed header at
  the top when scrolled past or near the bottom edge, and scrolls directly to non-adjacent
  targets. `sticky_header` pins the expanded file whose content touches the top edge of the
  diff body (`last_headers[0].top < -0.5`, `last_headers[0].top > 0.5` selecting `index - 1`,
  or the active expanded file when zero headers are visible, skipping collapsed files) and
  shifts it upward smoothly by `next_header.top - sticky_height` as the following file header
  meets it.
- Moved-code detection (`moved::detect`): extracts non-empty whitespace-trimmed lines from removed
  and added runs of every file section using `line_map::parse_hunk_header` (capped at
  `MAX_INDEXED_LINES` = 50 000 lines, saturating line increments on malformed headers), first
  cancels exact matches within the same `(file, change_id)` so identical blocks re-indented in
  place cannot criss-cross match, indexes 3-line windows on remaining added runs (skipping seeds
  with over 8 occurrences so repetitive boilerplate stays linear and quiet), claims maximal exact
  matches longest-first (breaking ties by total candidate lines for the run pair), merges monotonic
  adjacent matches within the same run pair (gap ≤ 4) and bridges small local edits while keeping
  ≥ 70% matched lines, steps outward up to 2 adjacent lines per side with symmetric multiset token
  similarity (`lines_similar`, capped at 128 tokens per line), and reports blocks with at least 4
  matched lines and 60 non-whitespace characters.

## Decisions

- Viewed state is local only: GitLab keeps its "viewed" checkboxes in the browser and has
  no API for them.
- The overview is a line grammar, not JSON or Markdown: a model writes it reliably, a partial
  answer parses line by line while it streams, and a broken line costs one line.
- The block size hint and the threshold are constants (180 lines and 6 files; the threshold
  25% over): an MVP choice, from the research on review size.
- Grouping beats size (owner): an idea cut into several blocks to fit a size breaks the
  reviewer's trust, a block that is too big does not, so a block has no limit and no
  "too big" mark.
- Impact kinds (owner): changes to what others already use, data formats, removed checks and
  infrastructure, because those trigger incidents, and new contracts, because they have to be
  maintained; dependencies are not a kind. They are labels with evidence, not a 1–5 score.
- Labels are configurable (owner): each built-in label can be turned off, and a user adds
  labels of their own with an id, a color, a tag and a hint for the prompt.
- A need carries its reason, and one without a reason is not shown: the model claims the link and
  a line looks like a fact, so the reviewer must be able to check it. Needs are shown as written,
  without a transitive reduction, since each has a reason of its own.
- Wholly deleted files nobody puts in a block go to a list of their own (owner): reviewers
  rarely read them.
