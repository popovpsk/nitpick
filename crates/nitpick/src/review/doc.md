# review

One review: a branch comparison, a merge request (a GitLab merge request or a GitHub pull
request, through `forge`) or the uncommitted changes of the work tree, loaded into a file
tree, a single-file or continuous all-files diff view, per-file "viewed" marks, an optional blame of the shown
file, for a merge request its discussions, a side panel with the review assistant, and the
review's last overview, which the tree can show as reading blocks.
`ReviewView` is the entity; the window creates one per opened review.

Not here: choosing what to review (`workspace/start.rs`), the git operations
(`git_repo`), the tree and viewed models (`review_core`), the hosts' APIs (`forge`, which
wraps `gitlab` and `github`; nothing here names those crates), running the assistant's agent
(`agent`; the panel's own logic is `agent/doc.md`).

## Files

- `mod.rs` — `ReviewView`: loading (`load_review`), installing results, viewed marks and their
  save, tree selection and collapse state, file navigation, pull, discussions and the comment
  composer, pre-indexed diff caches (`annotations`, `diff_decorations`, `gutter_cache`,
  `overview_cache` via `sync_overview_markers` and `build_overview_markers_scoped`);
  actions and key bindings.
- `model.rs` — `ReviewSource`, `LoadedReview`, `ReviewFile` (with both blob ids), `build` (the range's commits,
  optionally narrowed to one of them; changed files + full context patch, kept as text with
  each file's section (`review_core::file_spans`); line maps (plus the shown patch's map
  with "ignore whitespace"), fingerprints, tree), `LoadedReview::diff_file` (parses one
  file's section into a `DiffFile` with `review_core::language_override` applied),
  `ReviewFile::run_keys` (each run's content key),
  `MrContext` / `MrRefs`, `forge_remote` / `ForgeRemote`, `resolve_mr_refs`,
  `comparison_for_mr`.
- `model_grammars.rs` — `register_highlight_queries`: highlight queries registered into
  `LanguageRegistry::singleton()`: our own from `../../queries/` for Go, Python, JavaScript (also
  as `jsx`, for fenced code), TypeScript, TSX, proto and GraphQL; C#, Swift and CMake from their
  grammar crates; C++ as the C++ query before C's; CMake's, Zig's and SQL's Lua patterns rewritten
  as regexes, which is what the highlighter evaluates; CSS custom properties named as properties.
  `highlights-first.scm` goes before the grammar's own query for CMake, Elixir and Zig, which
  count on the last of several patterns to win where ours lets the first. Also the `vue` language
  (`tree-sitter-vue-next` with our own `../../queries/vue/` queries, since the crate's use
  `inherits` and `lua-match` predicates).
  `<script>` and template expressions (`{{ }}`, directive values) inject TypeScript; `<style>`
  injects CSS. `ui_components::diff::highlight` executes these injections natively.
- `model_tests.rs` — the whole pipeline on a throwaway repository; every enabled language and
  Vue SFC injection block produces syntax colors through `ui_components::diff::highlight`;
  `tokens_get_their_own_highlight` pins the capture names of typical tokens, and
  `code_blocks_get_the_colors_of_the_diff` compares gpui-component's highlighter with ours.
- `viewed.rs` — `SharedViewed`: one `ViewedStore` entity per repository for the whole app,
  filled from `app_db` in the background (`is_loaded` reports whether that load landed); each mark is written to the database at once.
- `tree_panel.rs` — the file tree panel (precomputed `TreeRow`s in a `uniform_list`, or in a
  `list` in block mode), the Files/Groups tab strip and its empty/status states, block
  headers and their menu, the view options popover, and keyboard handling.
- `overview.rs` — the review's overview (`ReviewOverview`, owned by `ReviewView`): the stored
  one read from `app_db` (`load_overview`), a new one saved on `AgentEvent::OverviewWritten`
  (`overview_written`), parse and layout on the background executor (`request_layout` →
  `install_layout`), the tree's block sections (`Section`, `SectionKey`, `rebuild_sections`,
  `BlockHeading`), the navigation entries and the current block, opening a block from the
  card (`open_block`), and the card's summary pushed to the panel (`overview_card`,
  `OverviewCard`, `StoredContext`).
- `diff_panel_tests.rs` — where the tree header drops the count and shrinks the bar, and
  `ProgressSummary` display, fill percentage and breakdown lines.
- `diff_panel.rs` — the review header (branch pickers with pull buttons, the MR, or the work
  tree; the commits button), the viewed progress widget the tree header shows
  (`render_viewed_progress`), the file toolbar (change and file navigation, the shown file's
  label as a cached `FileLabel`, open-file, expand-all / collapse-all files in all-files mode,
  diff view mode, viewed and layout controls) and the `Diff` element (passing
  `overview_changes` and cached `overview_markers`) with its
  movable split divider; the sliding, resizable tree panel; the assistant panel's place in
  the body; `Render for ReviewView`.
- `feed.rs` — continuous all-files diff mode (`FeedState`, `FeedEntry`, `PendingScroll`, `LineReveal`,
  `render_feed_header`, `render_sticky_header`): parses the active review's visible files (or
  the active block's files and runs in block mode) on GPUI's background executor into one
  multi-file `DiffState`, keeping the files it already parsed for this review, renders per-file
  headers flush inside `Diff`'s header row plus an
  opaque pinned sticky header overlay at the top of the `Diff` (inset on the right by
  `SCROLLBAR_TRACK_WIDTH`, the width `Diff` pins on its scrollbar, so it lines up with
  `render_file_header`) that slides
  upward when the next header meets it (where clicking a header folds or unfolds the file, with
  the active `Space` target emphasized via semibold path text and the shortcut badge), toggles
  `Viewed` (using precomputed label strings), measures visible header outer bounds into
  `review_core::FeedFocus` to keep the active file, sticky overlay, tree selection, toolbar and
  `Space` target in sync, and collapses/expands viewed files with scroll anchoring when
  `collapse_viewed_files` is on.
- `agent/` — the review assistant (`AgentPanel`, an entity `ReviewView` holds: the panel, the
  conversation and the harness session of the review); see `agent/doc.md`. `ReviewView` feeds it
  through `sync_agent`, which hands over a `ReviewContext` after an install, a discussions load,
  a viewed-marks change and a hidden-files change. A single-commit view is skipped, so the
  assistant always describes the whole review. The other direction lives in `mod.rs`:
  `open_diff_link` (the `OpenDiffLink` action a click on a `diff:` link dispatches),
  and `ask_agent` (`AskAgent` and the diff area's "Ask the assistant" menu item, which read
  `DiffState::selected_lines` or `DiffState::selected_source_range`).
- `branch_picker.rs` — `BranchPickers`: one fuzzy `Picker` per side of a branch review, the
  branch list loaded when one opens, and the pick → `ReviewEvent::Open`.
- `worktree_picker.rs` — `WorktreePicker`: the review header's fuzzy worktree switcher for
  uncommitted-changes reviews (shown only when the repository has more than one usable
  worktree; loads on init and refreshes on open), and the pick → `ReviewEvent::Open`.
- `commit_picker.rs` — `CommitPicker`: the header's commits button state (the chosen
  commit's label and tooltip) and its fuzzy `Picker`, entries built when it opens, and the
  pick → a reload of the same review at that commit; `show_all_changes` is the same reload
  without a commit, which a `diff:` link uses to leave a single-commit view.
- `avatars.rs` — the `Avatars` global (`init`): an in-memory map from avatar URL to the
  decoded picture (loading, ready or missing), filled by `request` (disk cache through
  `avatar_cache`, else a download on `net_runtime` with the matching forge's token, a stale
  entry when that fails); `render` draws the picture or, until it is there, initials on the
  author's tint (blame's `tint`, seeded by the username). Finished loads refresh the windows
  once per 100 ms batch. A picture that failed for a temporary reason is tried again the
  next time discussions load; any other failure (401 from a sign-in-only GitLab, not a
  picture) stays initials until the next launch, logged once.
- `comments.rs` — discussion cards and the composer as `Diff` annotations (also used on the sheet),
  plus the comment and moved-code gutter markers (`render_comment_marker`, `render_moved_marker`,
  `moved_hint_label`); `format_thread_for_copy` formats
  a discussion thread with its file, line, commit (flagging outdated heads) and notes for clipboard
  copy. Remote markdown (notes, the description) goes through `remote_markdown`: a text that
  is not `review_core::md_diff::is_shallow` is replaced by a short notice (gpui-base parses
  every text again on a 512 KiB thread, where deep nesting overflows the stack and ends the app;
  the check scans without allocating, and a static notice keeps render free of allocations;
  the overview card's and tooltips' model-written text goes through `shallow_or_code` when it
  is built) and shallow text passes through `review_core::md_diff::fill_empty_list_items` so
  empty list items (such as a single `+` reply) still draw their bullet; a link
  opens only for http, https or mailto (`opens_in_browser`; a `file:` or custom-scheme link
  in someone's comment could launch a program), and images go through `remote_images`
  (see below), so a `data:` image is never decoded (gpui-component would decode it inline
  with no size cap). A card's top-left chevron collapses it to one line (avatar, author, preview of the
  first note, reply count, resolved tag); resolved threads start collapsed, open ones
  expanded, and `thread_collapse` keeps the user's explicit choice per thread, so resolving
  or unresolving doesn't flip a card the user set. A card with its reply composer or a note
  editor open is never drawn collapsed, so the focused textarea stays on screen. Each note: avatar,
  name, meta (`@username · time`, the time converted from the host's RFC 3339 stamp to the
  system time zone by `note_time`; `username` and the raw `created_at` are kept as well, for
  the assistant's thread question), and for the user's own notes (`NoteView::own`, matched on the username from
  `current_user`) edit and delete buttons at the right end of the header, shown on hover of
  that note; editing swaps the body for a textarea with Cancel / Save (⌘/Ctrl-Enter). A long
  body (`NoteView::long`: over 10 lines counting a wrap every 90 chars) is cut to about ten
  lines with a fade and a Show more / Show less toggle (`expanded_notes`). Starting another
  edit replaces the open one; a reload that no longer has the edited note drops the editor.
- `comment_editor.rs` — `CommentEditor`: the entity the composer, a note edit and a draft
  edit draw in place of a bare textarea (they keep their `TextareaState` for reading and
  focus): Write / Preview tabs (Preview renders the text through `remote_markdown`), the
  formatting buttons (bold, italic, code, link, quote, bulleted and numbered list, which apply
  `review_core::markdown_edit` to the input's selection as one undoable edit and select the
  result), "Suggest a change" for a line comment, and their actions in the `CommentEditor`
  key context (`comment_editor::CONTEXT`).
- `comment_list.rs` — the comments sheet (titled Comments; its body is the `CommentsSheet`
  view, embedded `.cached()` and redrawn when the review notifies, since the sheet builder
  runs on every window frame; when focus is lost inside it (a posted reply's input removed,
  the sort menu closing without restoring focus) it refocuses the closest focusable ancestor
  still drawn, if that is inside the body, since the sheet's close button dispatches `Cancel`
  from the focused element and with nothing focused it does nothing; a dialog closing over
  the sheet is not inside the body, so its deliberate blur is left alone) with a Description tab first when
  the request has one (its markdown body, `ReviewView::description`) and two more: On code (every
  discussion with a file position, outdated ones included, as full cards: open threads first,
  then resolved, each section in the chosen order, the file named whenever it changes from
  the card before; above each card its
  `L<line>`, an outdated tag when its `head_sha` is not the review's head, and Go to code
  (Go to file when the thread is not drawn in the diff, since nothing to scroll to), which
  closes the sheet and `reveal_discussion` opens the file, at the line when the thread is
  drawn) and General (discussions without a file, with the new-comment
  composer). The order (`CommentSort` in the settings, a menu beside the tabs, hidden on
  Description): Newest first by each thread's last note (`DiscussionView::active`), so a
  new reply brings its thread up; Oldest first by its first note (`created`), as GitLab's
  default; By file, tree order then line, On code only (General has no files, so there it
  is Oldest first and the menu offers the two time orders; picking the order already shown
  there keeps a saved By file). `build_code_threads` and
  `general_threads` precompute the rows, again when the setting changes; it opens on General when there is no
  code thread, and on Description when there is no comment at all, until the user picks a tab
  (`comments_tab_chosen`); from then on it opens on that tab for this review.
- `review_tests.rs` — comment times in a fixed time zone, which file Viewed advances to,
  `format_thread_for_copy`, `moved_hint_label` and overview collapse carry-over.
- `comment_list_tests.rs` — previews and row order in each sort.
- `note_actions.rs` — `NoteEdit` and edit / delete (a danger confirm dialog) of the user's
  own notes, then a discussion reload; a resolve toggle is busy per thread (`resolving`) so a
  second click can't repeat it; `ApprovalView` (label, tooltip with who approved) and
  `toggle_approval` for the header's Approve button, reloaded with the discussions; the button
  stays busy until the reloaded approval arrives, so a second click can't repeat the call.
- `pending.rs` — the review in progress (`Drafts`): the host's pending review loaded with
  the discussions (`load_pending`), drafts indexed by file and by the thread they answer
  (`index_drafts`; a line draft whose head is not the loaded one is listed as outdated and
  not drawn), the draft card (`render_draft`, edit and delete), the review sheet (drafts as
  full cards grouped by file in tree order, then line, general ones first — `Drafts::sheet`,
  built with the index; each with its line, the thread it answers, go-to, edit and delete;
  the summary, the verdict tabs, Submit and Discard), and the
  composer's guards (`can_draft`, `submit_primary`, `has_unsent_comment`, `reveal_composer`,
  `request_cancel_composer`, `confirm_discard_comment`).
- `pending_tests.rs` — Enter in the discard dialog, in gpui's test window: it goes to the
  focused button, which is Cancel when the dialog opens, so it never discards by itself.
- `local_notes.rs` — notes on a review without a host (`LocalNotes`, `takes_notes`): loading and
  writing them through `app_db`, placing them on lines (`index_notes`), the notes sheet
  (`render_notes_sheet`: copy all, delete all) and the copied text (`notes_text`).
- `fixture.rs` — for tests: a real `ReviewView` on a throwaway repository and an in-memory
  database, drawn in gpui's test window by the frames it asks for (`run_frames`).
- `feed_tests.rs` — all-files mode on that fixture: the pinned header after a jump to a change,
  its height at several interface scales, one press per change on the way back.
- `local_notes_tests.rs` — notes on the same fixture: a saved and an unsaved note through edits
  of the file, reopening the review, editing, deleting.
- `outgoing.rs` — `Outbox`: comments and drafts on their way to the host. `queue_outgoing`
  (what a submit hands over instead of waiting), the one-at-a-time sender (`pump_outgoing`),
  `finish_outgoing`, Retry / Edit / Discard of one that failed, `render_outgoing` (the card
  drawn where the composer was), and `prune` when a reload brings the real one.
- `remote_images.rs` — `ImageBase` (the request's forge, base URL and project; empty outside a
  request) and `source`, the image resolver of every `remote_markdown`: an address goes
  through `forge::image_url` and loads as the `RemoteImage` asset (`avatar_cache::Downloader`
  on `net_runtime`, then decoded on the background executor); anything else fails as an
  image. `init` makes the downloader global.
- `push_watch.rs` — `PushWatch`: whether the request got new commits since it was loaded,
  and the banner offering Refresh.
- `blame.rs` — `ToggleBlame`, `BlameState` (the cache, the shown marks, the fetch), the
  toolbar toggle (`render_blame_toggle`) and the chips drawn in the `Diff`'s marker lane
  (`BlameMarks::render_chip`).
- `file_search.rs` — `FileSearch`: the Files header's sliding filter field, its ranked rows
  and their rendering in place of the tree.
- `find_bar.rs` — `FindBar`: find in the review (the shown file's text and every file's text
  read off the UI thread, the per-file counts for the tree, coalesced line hits as `Diff`
  decorations and per-line `DiffOverviewMarker` entries, the overlay bar), `FindSource`.
- `find_match.rs` — the pure part of find: `TextSource`, `FindText` (lines as written and
  lowercased), `Hit`, `find_hits`, `hit_lines`, `seed_query`, `query_for`, `start_hit`,
  `is_blob`.
- `find_match_tests.rs` — which selections seed the query, which hit comes first, several-line
  hits in each reading, case.
- `scope.rs` — what part of a file is viewed and shown: the per-run viewed state
  (`viewed_state` / `files_viewed`, `ViewedState`, `scope_state`, `entry_viewed`), marking a
  file or some of its runs (`mark`, `plan_marks`, `toggle_scope_viewed`,
  `toggle_current_viewed`), what the user unmarked by hand (`kept_keys`, `is_kept_unviewed`),
  which runs the diff shows (`wanted_runs`, `build_file_scope`, `diff_scope_for`,
  `install_content`, `sync_scope`, `shown_changes`), the "Whole file" and "Unviewed" toggles,
  widening the view for an out-of-scope change (`widen_for`, `reveal_line`) and the tree's partly
  viewed dot.
- `scope_tests.rs` — marking blocks and files and what stays viewed after a new version,
  run states, the runs a view shows.
- `file_actions.rs` — `CopyPath`, `OpenInEditor` (a target outside the checkout, through a
  symlink, is refused; with no editor command a `launchable` file — a script, binary, app
  bundle or shortcut — is revealed in the file manager, `reveal_invocation`, instead of being
  handed to the OS, which would run it; on Windows every file is, since file associations
  there run interpreters for many types, `reveal_instead`): the file items of the tree row menu and the
  toolbar path menu (copy path, open in editor, open in GitLab / on GitHub; the items carry
  their action only so the menu shows its key — gpui-component runs an item's own click
  handler instead of the action, so the row menu still acts on the row), the editor
  launch, the project's web address (`WebLink`), and their pure parts (`editor_invocation`,
  `substitute_shell`, `find_program`, `project_web_from_mr`, `project_web_from_remotes`,
  `blob_url`, `change_line`, `pick_line`).
- `file_actions_tests.rs` — the pure parts, the `PATHEXT` lookup on a `TempDir`, and real
  `/bin/sh` runs (`HOME` in the temp dir) that get an awkward file name through every
  quoting context unmangled.
- `md_view.rs` — `MarkdownView`: the rendered view of a Markdown file shown in place of the
  `Diff` (`is_markdown`: `.md`, `.markdown`, `.mdown`, `.mkd`, `.mkdn`), `ToggleRenderedMarkdown`
  and its toolbar button, both versions read and diffed off the UI thread
  (`review_core::md_diff`), the rows with unchanged runs folded, their rendering in two
  columns or one, and stepping between changes.
- `image_preview.rs` — `ImagePreview`: the before/after panes shown in place of the `Diff`
  for a binary image, their off-thread loading and decoding, and their rendering. A GIF or
  WebP is shown as its first frame (`first_frame_png`): gpui keeps every frame as a
  full-size buffer, so a small file of many frames would otherwise exhaust memory.
  `read_regular_file` (also used by `find_match.rs`) reads a work-tree file only when it
  resolves to a regular file, and at most the caller's limit plus one byte: a symlink to
  `/dev/zero` or a FIFO in the work tree would otherwise never finish or never return.
- `image_preview_tests.rs` — `load` on a throwaway repository with gpui's real (CPU)
  `SvgRenderer`: a plain SVG still renders, one naming a local file is refused, a work-tree
  folder is never read.

## Spec

- Diff content: `install_content` is the one place a file's diff goes into the `DiffState`:
  always the review's full `DiffFile` (`diff_file`, cached on `LoadedReview`), paired with an
  optional `DiffFileScope` (`diff_scope_for`, passed through `set_files_with_scopes`) when the
  view is scoped (`shown_runs`): to the current block's runs in block mode unless "Whole file"
  is on, and to the runs not viewed yet when "Unviewed" is on; both intersect, and a scope that
  holds every run is unscoped (`None`). The scope names runs by their index in
  `ReviewFile::changes`, so a file whose `DiffFile::change_run_count` differs is shown whole
  (`shown_runs` unset, the feed entry's `runs` dropped) rather than with the wrong runs lit.
  Scoped files fold around in-scope runs with 3 lines of
  context and let the user expand folds step-wise in place, rendering any revealed out-of-scope
  run muted with its source group or viewed reason in a tooltip while keeping full-file syntax
  highlighting (including Vue `<script>`). The diff toolbar offers a "Collapse expanded context"
  button whenever `has_expanded_folds` is true. Because `DiffState` holds the full file,
  threads, drafts, the composer, blame, links and find share the review's coordinates;
  `is_line_in_scope` distinguishes out-of-scope change runs (so revealing one via a thread,
  draft, composer, `diff:` link or find hit widens "Unviewed" first and then "Whole file" via
  `widen_for`, while unchanged lines simply unfold in place, and moved-code markers stay
  in-scope). Change navigation walks the shown runs (`shown_changes`).
  The scope is computed when a file or block is opened, when a toggle changes and when the
  blocks themselves change (the switch, a new layout or stored overview: `sync_scope` after
  each), never when marks change, so marking what is shown never makes it disappear, and what
  the Viewed button marks is always what is shown. Find counts hits in the whole file; stepping
  to a hit on an out-of-scope change widens it. A blame chip shows only on blocks the full diff
  would start.
- Viewed runs: besides the file marks (`path` + blob pair, below), each run of a file can be
  marked on its own, keyed by its content (`ReviewFile::run_keys`, `run_fingerprint`). A file
  is viewed when its file mark covers it or every run is marked; partly viewed when some runs
  are; marking a whole file writes its file mark and every run, so after a push the runs the
  push did not touch stay viewed and the file comes back partly viewed, with only the new or
  changed runs left (`plan_marks`). A key is the run's content and its ordinal among identical
  runs of the file, so an identical run added above an old one takes over its mark; keys come
  from the shown patch, so toggling "ignore whitespace" can lose the partial marks of runs whose
  boundaries change (file marks still hold). Marking the last unviewed runs writes the file mark too;
  unmarking some runs of a file its file mark covers removes that mark (and the chain covering
  it) and marks the other runs instead. A partly viewed file gets a blue dot in the tree, in the
  column where a viewed file has its check (a dot reads as "something new here" and is not
  another counter, a clock or a spinner at 12 px), and the Viewed button shows a minus box. Unmarking a file by hand keeps it from
  auto-mark as before.
- "Unviewed" (`unviewed_only`, view state, off by default) shows only the runs not viewed
  yet; its toggle is in the toolbar while the shown file is partly viewed, the mode is on, or
  (in all-files mode) at least one file is viewed, and a view with nothing left says so. It works
  the same with and without an overview, for every review kind.
- Files filter: the search button in the Files header (`FindFile`, ⌘/Ctrl-P) slides out a
  field under the title; with text it replaces the tree with files visible in the tree,
  ranked by `review_core::rank` over (name, path) and drawn with the matched characters
  highlighted in the name and the folder. Up/Down move and show the file, Enter shows it
  and focuses the diff, Escape closes the field; with an empty field Up/Down move in the
  tree. Rows are ranked when the text or the tree changes, never in render. The field sits
  outside the `ReviewTree` key context, so letters typed there never reach the tree's
  single-letter bindings; the tree's focus, context and mouse-down focus live on the list
  below it.
- Find (`FindInFile`, ⌘/Ctrl-F, or the magnifier that starts the toolbar's right group, which also closes it): an
  overlay bar at the top right of the diff. The text of both sides of the shown content
  (blobs, or the file on disk for the work tree's new side; up to 16 MB) is read off the UI
  thread when the bar opens and when the shown content changes; matching is over
  `LineMap::rows()` (a context line counts once), case-insensitive unless "Aa" is on
  (`find_case`, kept by the window while the bar is closed; `FindText` holds the lines as
  written and lowercased), every hit line is tinted with a `DiffDecoration` (both sides of a
  context line, ranges merged) and the current one more strongly, since the `Diff` has no
  inline search highlight. A one-line query hits every row that contains it. A query of
  several lines (`find_hits`) hits consecutive lines whose first ends with its first line,
  whose middle ones equal its middle lines and whose last starts with its last line, read
  three ways so a selection from either view is found: the rows in shown order (as the
  unified view and `selected_text` read them; tinted by row kind) and each side's own lines
  (as a split column reads them; tinted on that side). Hits that start on the same row count
  once. The field is a `TextareaState` (one to six rows) so such a query fits: Enter steps
  forward (`submit_on_enter`), Shift-Enter steps back: the bar takes the input's
  `Enter { shift }` action in the capture phase (gpui runs bound actions before any key
  listener, so a key listener would come after the newline), so a line break comes only from a
  selection or a paste. Typing jumps to the first hit; Enter /
  Shift-Enter step with wrap-around; a jump scrolls to the hit with up to three
  shown rows above it (`LineMap::shown_lines`) so a folded line is never unfolded just for
  the lead. Escape or the close button closes it and focuses the diff. The bar stays open
  across file switches and recounts.
- Every file of the review is searched too. When the bar opens, and after an install
  (`install_generation`), the text of every non-binary file of the request's diff is read
  once into the bar's index on the background executor (the request's sides; up to 256 MB
  counted twice for the two cases, the files past the
  limit are left out and logged). A changed query or case scans the index 120 ms later on the
  background executor; a result for an older query is dropped. The per-file counts tint the
  tree: a file with a hit, and a collapsed folder holding one, get a faint yellow background
  (`TreeRow::found`, before the viewed tint; the selection still wins); closing the bar clears
  it. Stepping (Enter, Shift-Enter, the arrows) stays inside the shown file in single-file mode;
  in all-files mode (`DiffViewMode::AllFiles`), Find searches across every file in the active
  feed on the background executor (`FindBar::feed_groups`), highlights matches across all
  matching files at once, counts total hits across the feed, and steps across files in feed
  order (expanding collapsed files or widening `unviewed_only`/`whole_file` on jump via
  `feed_reveal_line`). "No results" is about the shown file or feed and turns red only when no
  file matches.
- `FindInFile` with a mouse text selection in the diff puts that text into the field (all
  selected), whether the bar was closed or open, and searches at once; otherwise the field
  keeps its last text. Any selection that is not blank seeds it, several lines included (one
  trailing line break is dropped); a gutter range does not, since it picks lines for a
  comment. The first hit is the one at or after the line under the
  pointer (`hovered_line`, kept as the bar's one-shot `anchor`; with the text still loading
  it waits for the load), so the view stays on the selection instead of jumping to the file's
  first occurrence; with no hover it is the first hit.
- Whole files (`show_whole_file`): the `DiffState` gets `context_lines(None)` instead of
  3, so nothing is folded; blame chips are recomputed for it. Opening a file then lands on
  its first change (the change cursor is on it, so Next goes to the second), as IntelliJ
  does, instead of the top of the file. Wrapping (`wrap_lines`): split
  view only (the default, as before), always, or never; with no wrapping in split view each
  column clips and both scroll together.
- Progress (`ProgressSummary`, `render_viewed_progress`): shows viewed/total tracked files on the
  Files tab and completed/total tracked sections on the Blocks tab, with the bar filling smoothly
  by viewed runs (`changes_progress`) so partial progress inside a block or file moves the bar and
  all views reach 100% together. The tooltip and the dropdown menu (above "Reset viewed progress…")
  list blocks (when a block layout exists), files and changes (when runs differ from file count);
  after confirmation reset unmarks every viewed tracked file and forgets it as "kept unviewed",
  so auto-mark works on them again.
- Moved-code highlights (`show_moved_code`, default on): when enabled, `LoadedReview::moved` is
  computed off the UI thread by `review_core::moved::detect` over non-binary sections of the
  displayed patch; when disabled, detection is skipped (`None`) and turning the setting back on
  computes it on demand via `model::detect_moved` without reloading the review. Each moved span is
  tinted in place with a `DiffDecoration` (painted before Find decorations so search hits stay on
  top) and gets a clickable `DiffGutterMarker` on its first line (`MOVED_FROM_MARKER` on `Original`
  at `from.start`, `MOVED_TO_MARKER` on `Modified` at `to.start`) so the code never splits
  vertically. Hovering a moved-code marker brightens both sides of the pair when visible;
  clicking a marker jumps straight to the counterpart via `jump_to_moved` → `open_target`
  (widening a scoped view when needed and staying inside a single-commit view).
- What a branch review shows is `git_repo::Repo::compare`: the merge base of the source with
  the target and the target's upstream, so commits the target gained since never show up.
  A merge request shows the host's diff refs: GitLab reports the merge base (`base_sha`), so
  the review is `base_sha`..`head_sha`; GitHub reports only the target tip (`start_sha`) and
  `head_sha`, so `resolve_mr_refs` takes `git merge-base` of the two locally (`MrRefs`), which
  is the three-dot diff GitHub shows. When a needed commit (`forge::DiffRefs::needed_commits`:
  head and the merge base, or head and the target tip) is missing, `Request::refspecs` are
  fetched (GitLab: `refs/merge-requests/<n>/head` into `refs/nitpick/mr/<n>`; GitHub:
  `refs/pull/<n>/head` and the target branch into `refs/nitpick/pr/<n>/{head,base}`, hidden
  from branch lists) from the remote whose URL path is the project, else `upstream` on the
  same host as `origin`, else `origin`, else any
  remote on the host (`forge_remote` with just that host).
- Comments go through `forge::Client` with the request's own number and `MrRefs`. A card
  offers Reply only when `can_reply` (GitHub conversation comments take none) and
  Resolve/Unresolve only with a `resolve_id` (GitHub: a review thread the viewer may toggle,
  from GraphQL; none when GraphQL failed), so no button is shown that cannot work; "Ask" (the
  assistant, only while it is enabled) puts the thread into the assistant's input (see
  `agent/doc.md`, "Question about a comment thread"); "Copy" (`copy_thread`, always available on an
  expanded card) copies the whole thread with file, line, commit (and current head if outdated),
  review reference/status and all replies to the clipboard. GitHub
  accepts a line comment only inside its own diff hunks, so for it a line farther than
  `ForgeKind::comment_context` from a change (`LineMap::near_change`) opens no composer and
  says the line cannot be commented on. The UI names a request by `Request::reference` (`!5` / `#5`).
- The work-tree review (`ReviewSource::WorkingTree { worktree }`) diffs `HEAD` (the empty tree
  in an unborn repository) against the files on disk of the chosen checkout (the window's own
  `repo` when `None`, or the linked worktree path when `Some`): staged, unstaged and untracked
  (`git_repo::Repo::working_tree_*`). Blame, in-file find, image/markdown disk reads,
  open-in-editor and the assistant's working directory all target that checkout. It has no
  commits, no pull and no comments. It reloads when its window becomes active, so edits made
  in an editor show up on return. When the repository has multiple usable worktrees, the
  header shows a worktree switcher chip (`worktree_picker.rs`).
- The patch is requested with full-file context so the diff can expand folded lines; over
  48 MB it is recomputed with 3 lines and the header says so.
- Single-file mode (`DiffViewMode::SingleFile`, default) puts one file in `DiffState` at a time
  with `header_visible(false)` and bounds highlighting work on huge reviews. All-files mode
  (`DiffViewMode::AllFiles`, toggled from the toolbar or `ToggleAllFiles`; the settings page has no switch for it, the
  toolbar's is the one place) parses all
  files in tree order (or the current block's files in block mode) off the UI thread into one
  multi-file `DiffState` with `header_visible(true)`, custom per-file headers
  (`feed::render_feed_header`), and a pinned top sticky header (`feed::render_sticky_header`);
  the toolbar tracks the active file, annotations load for every file in the feed, and `Space`
  marks the active file viewed, optionally collapsing it (`collapse_viewed_files`, on by
  default) and anchoring scroll via `review_core::FeedFocus`. Manual chevron/header collapse
  toggles folding without triggering `auto_mark_viewed`, and passive scroll avoids
  auto-collapsing viewed files. A feed rebuilt for the same review (a toggle, another block)
  takes the files it already parsed from the `DiffState` instead of parsing them again, so
  their highlighting survives (`set_files_with_scopes` matches them by identity), and with
  nothing left to parse it lands in the same call, without the loading spinner.
  `FeedState::files_generation` names the review (`install_generation`) those files belong
  to: set when a feed lands and cleared with the feed, because right after a reload the
  `DiffState` still holds the previous review's files under the same paths.
- Diff highlighting: `ui_components::diff` highlights every language (Vue injections
  included) via `ui_components::diff::highlight` against `LanguageRegistry::singleton()` with
  globally cached queries, and resolves styles dynamically from `cx.theme().highlight_theme`
  at paint time without re-parsing on theme or syntax-palette switches. The patch has full
  context, so a file side is one hunk and `<script>` reaches its tag; in the 3-line fallback
  for huge reviews a hunk inside `<script>` is parsed as template text.
- The file toolbar, left to right: tree toggle (at the right end instead when the tree is on
  the right, so it sits next to the panel it opens), previous/next change, previous/next file
  (`PreviousFile`/`NextFile`, disabled without a visible neighbour), `n / m` in tree order,
  then the file: status icon in the tree's colors, the path with the directory muted and the
  name in the foreground color, ellipsized from the start so the name stays, `+a`/`−d` when
  non-zero, and a "new file" / "deleted" / "renamed" tag (the renamed tag's tooltip names the
  old path), then Open file right after them, as part of what names the file (a menu: open in
  editor and copy path with their keys, open in GitLab / on GitHub); the cross-file hint
  follows. On the right: find, rendered Markdown (a Markdown file only, in single-file mode), blame,
  expand-all / collapse-all files (visible when `AllFiles` is non-empty, disabled when all files
  are already expanded or collapsed), the single-file / all-files view switcher (`ToggleAllFiles`), the
  split / unified layout (the only place to change it), and last the Viewed split button (a
  checkbox-style toggle, green once viewed, with `ToggleViewed`'s key in its tooltip; its caret
  holds the marking behaviours as checkable items — mark on leave (`auto_mark_viewed`),
  go to the next file (`advance_on_viewed`), and in all-files mode `collapse_viewed_files` plus
  collapse-all / expand-all files; its menu opens from its
  right edge): it is mostly pressed with Space, so it closes the row rather than sitting
  between the buttons used with the mouse. Every button whose action has a key
  shows it in its tooltip (`tooltip_with_action`).
  The whole path has one font weight and the name stands out by color only: GPUI measures
  truncation with the base font, so a bolder run would be clipped and a lighter one would
  leave a gap before the counts.
- `FileLabel` holds the toolbar's strings (path, counts, position, neighbours). It is rebuilt
  at the start of the toolbar render only when the review `Rc`, the tree `Arc`, the shown
  file, the current block or `nav_generation` (bumped by a tree or section rebuild) changed, so
  a steady frame formats nothing; in block mode the neighbours are the block entries' (the
  arrows walk them), the position stays on unique files; it keeps no translated text, so a
  language switch needs no rebuild.
- Added and deleted files (one column) are drawn without the change background
  (`change_background(false)`) and with `DiffChangeIndicator::Bars`, a thin line beside the
  code: the tag already says the whole file is new or gone, and a solid fill would drown the
  syntax colors. Modified and renamed files keep the fill, with `DiffChangeIndicator::Edge` in
  two columns and the `+`/`−` signs in one.
- `LoadedReview::files` is in patch order; the tree's `file_order` is the navigation order.
  `line_maps` and `file_spans` are index-aligned; if the counts ever differ the review
  still loads but diff comments are disabled (`comments_aligned`). Only the text and per-file
  metadata are kept, since a parsed `DiffFile` is many times larger than its patch text: the
  review parses every section once at load for its counts and paths, drops it, and parses the
  shown file again on demand, keeping that one parse (`parsed`) so reinstalling the same file
  costs nothing. That parse runs on the UI thread, a pass the `DiffState` makes over the file
  there anyway: off-thread it would leave the state empty and every line jump pending. A
  section that does not parse to exactly one file fails the load, so
  `diff_file` failing later is only logged. With "ignore whitespace" the exact patch's maps
  are matched by path in order, since a type change (file ↔ symlink) gives two sections with
  the same path.
- Hidden files: the patterns from settings (all repositories, then this repository) mark
  matching files untracked (`hidden_mask`): they are out of the progress, change and file
  navigation (`nav_order`), auto-mark and the "first unviewed" pick. They are left out of
  the tree unless "Show hidden files" is on, in which case they appear muted and italic and
  a folder holding only hidden files is muted too. The Files header's eye button opens the
  view options: tree or flat list (`TreeMode`; the list sorts by path and shows each file's
  folder beside it, and navigation follows it), compact single-child folders, show hidden
  files, and, while hidden files are not in the tree, a scrolling list of them with the
  part of each path its pattern matched highlighted; a click shows that file. "Edit hidden
  files…" there or in the row menu emits `ReviewEvent::EditHiddenFiles`, which opens
  Settings on its Hidden files page. A hidden file shown in the tree shows its own viewed
  state; from a hidden file navigation continues with the nearest tracked file in the
  order on screen (the flat list's path order in List mode). The review's own `tree` is rebuilt from
  `LoadedReview::tree` (reused when the shape is the default and nothing is left out)
  whenever the patterns or the view options change; if the shown file becomes hidden the
  next unviewed tracked file opens, and when files reappear after everything was hidden
  one opens again. Tree selection survives a rebuild by node path. The row menu adds a
  pattern (this file or folder in this repository, the file's family such as `*_mock.go`
  here or everywhere, a folder name everywhere).
- Viewed marks key on `path` + `old_blob..new_blob`. Every review of a repository, in any
  window, shares one store entity and observes it, so marks made in one window show in the
  others and no window overwrites another's marks with a stale copy. The entity starts empty
  and fills when the database answers (the review's observer re-reads it); marks made before
  that are written at once and replayed onto the loaded map, so none is lost. Each change is
  one queued database write; quitting awaits `db::barrier`. Marking the current file viewed jumps to the next unviewed
  file in tree order when `advance_on_viewed` is set, or, with none below, to the nearest
  unviewed one above (`next_unviewed_after`), never back to the top: a reader going upward
  stays where they are; a folder toggles all files under it.
  With `collapse_viewed_folders`, a mark that completes a folder (hidden files not counted)
  collapses it and every completed folder above it; the selection moves to the row that now
  shows the selected file. Unmarking never expands anything.
- A discussion is placed on a line only when its position's `head_sha` is the review's head;
  others are listed as outdated on the sheet's On code tab. A new line
  comment sends `old_line`/`new_line` from `LineMap::locate`: both for a context line, one
  for an added or removed line.
- Tree rows are rebuilt when data changes (load, viewed, collapse, discussions), never in
  `render`; the list closure only reads them.
- The overview (`overview.rs`) belongs to the review, not to the panel: laying it out needs
  every file's runs, which only `ReviewView` has, and the panel never reads its parent. The
  stored overview is read when the view is created; until the database answers no
  `ReviewContext` is pushed, so the panel never decides about an automatic overview without
  it. A new one arrives as `AgentEvent::OverviewWritten` (a completed turn whose text parsed),
  is upserted into `app_db` and replaces the stored one; every later install reads the stored
  row again and takes it when its `created_at` is newer than the one held, so another window on
  the review sees it at its next load. The text is parsed with the settings' `overview_format`
  (enabled modules and labels) and laid out
  (`review_core::overview::resolve`) on the background executor over owned copies of each
  file's path, old path, `changes`, `+`/`-`, hidden flag and whether it is deleted; a result whose generation or
  install is not the current one is dropped. It is laid out again on install (a new head, a
  whitespace change, the work tree's reload), on a hidden-files change, on a new stored
  overview and when the format or the label styles change (`sync_overview_format`: a module
  or label toggle, a custom label's id, hint, tag or color), so the chips always show the
  current tags and colors (the single-commit view records them too, so it is not asked
  again); never in the single-commit view, whose file
  indices are another diff's (its layout is dropped). Until the new layout lands, an install
  carries the old one over to the new review's file indices by path (`remap_layout`; runs past
  a file's new count are dropped), so the tree stays in block mode and never points at another
  review's files. The card summary (`overview_card`:
  the whole change's impacts, blocks with impacts, sizes and viewed counts, the deleted files,
  the rest, hidden candidates) is built
  in `from_view`, so viewed changes reach it through `sync_agent`; the candidates' `check_hidden`
  results are computed with the layout off the UI thread (`hidden_checks`), since each compiles
  a matcher and walks every file, and a hidden-files change lays it out again; nothing of it is
  stored.
- Block mode: `settings.blocks_enabled()` (`agent.enabled && tree_blocks`;
  a full-width two-tab strip below the tree header's border while `blocks_tab_visible()` — both
  tabs sit on `sidebar`, the active tab has no bottom border and the inactive tab has muted text,
  a bottom border and a vertical divider, keeping the header border flush with the diff toolbar —
  plus `ToggleBlocks` with no default key; the "Show Groups tab" switch (default on) in the view
  options popover controls the tab strip while `agent.enabled` without clearing `tree_blocks`, and
  when off it reveals a `Files` / `Groups` `ButtonGroup` below it in the popover; while the tab or
  block mode is on, "Show links between groups" (`tree_links`, default on) follows, disabled when
  the `needs` module is off, since no overview has links then; turning
  `agent.enabled` off clears `tree_blocks`, and open windows leave block mode immediately; global
  like `tree_mode` and orthogonal to tree/list) shows the tree as sections
  when the stored overview has blocks (`blocks` stored with it), its layout has a block, and no
  single commit is shown. The Groups tab shows an inline spinner beside its label while an
  overview is running or laying out; when selected with an overview (`Yes` or `OneBlock`) that
  is not showing the outdated-overview banner, the tree header adds a `RotateCcw` "Rebuild the
  overview" button opening a confirmation popover; when selected without an overview it shows an in-place
  "Request an overview" button (or progress with Stop, the agent's failure, or the
  missing-command hint with Open settings, running `ensure_lookup` on selection), and when an
  overview is outdated, fits in one block, or is hidden by a single-commit view it shows a slim
  banner above the tree (with an inline update or "All changes" action). Sections are the
  laid-out blocks in
  the overview's order, then "Deleted files" (the wholly deleted files no block claims), then
  "Everything else" (the rest; with "Show hidden files" also the hidden files, muted); each has its own `FileTree` built with the current shape, over the
  tracked files it got atoms of, so a file split by ranges appears in every block that got a run
  of it. Rows come from `review_core::section_rows`: a header (`TreeRow::heading`: the number
  in a small badge, the title wrapped to at most two lines, under it the impact chips (each
  label's tag in its color, from the `ImpactStyles` the layout was made with), the file
  count, the block's `+`/`−` in the success and danger colors and `← 1, 2`, the numbers of the
  blocks it needs, wrapping when the panel is
  narrow; the depth, title, reason, needs with what is used and impacts with their evidence in the header's tooltip
  (`block_tooltip`: at most `TIP_WIDTH_REMS` wide and wrapped, the
  title, reason and impact evidence passed through `shallow_or_code` and rendered as Markdown,
  since the model writes code spans; impacts are separated from the reason by a top border with
  each tag chip stacked above its evidence); a glance
  block, the deleted files and the rest have a muted title; viewed progress at the right; a border above every
  header but the first), then the section's rows indented one level. A header's height
  depends on its title, so in block mode the tree is a `list` (`tree_list`, a `ListState`)
  instead of the `uniform_list` (`tree_scroll`) the plain tree keeps: `rebuild_rows` splices
  only the changed middle of the rows into it (common prefix and suffix compared by section,
  node and path), so a fold or a mark never resets the scroll, and marks the spliced rows for
  measuring (`remeasure_items`; a spliced row has no height until measured); a section
  rebuild remeasures it. `reveal_tree_row` scrolls whichever is shown; in block mode it
  scrolls again two frames later (`on_next_frame` inside `on_next_frame`: next-frame callbacks
  run before that frame's draw), once the spliced rows have heights; `TreeRow::section` says which section's tree `node`
  belongs to, and every consumer of a node goes through `section_tree` (`toggle_dir`,
  `toggle_row_viewed`, `visible_row_of`, `tree_node` and the row menu). Section collapse is
  `ReviewOverview::collapsed` and folders `folded`, both keyed by `SectionKey` (the overview's
  block index, the deleted files or the rest) and path, held by the window. When the stored text
  changes, `initial_collapsed` carries over manual collapse state for blocks whose normalized
  title matches the previous layout (waking up a previously completed block that gained unviewed
  changes), starts new glance blocks and the deleted files collapsed, and when
  `collapse_viewed_folders` is on also collapses already-completed blocks and folders (deferring
  that fold to `sync_viewed` if `SharedViewed` has not finished loading yet); reloads with the
  same text keep collapse state as-is. Expanding a block
  (its header, or opening a file in it) unfolds every folder inside it (`expand_section`): a
  block holds a few files, and its folders were folded only as it was finished or by a click,
  so reopening it should not need clicking through them. A header toggles
  on click, Enter, h / l; space / v and its hover check/undo button mark its runs (matching
  folder rows, shown when the section has tracked files); its menu marks the block viewed or
  unviewed and collapses or expands everything; collapse all / expand all fold the sections
  too (collapse all folds only the blocks themselves). Inside a block a file row is viewed when the block's runs of that file are
  (`entry_viewed`, `section_viewed`), so a split file shows its own progress in each block, and a
  folder's progress counts those rows.
- Rail (`tree_panel.rs`: `rail_header`, `rail_pass`; the geometry is `review_core::rail`): one
  line in the left gutter joins a block with the blocks it needs, above it, and the blocks that
  need it, below it. The block is `rail_focus`: the one under the pointer, else the current one.
  `ReviewOverview::links` is indexed by section and built with the sections, so drawing a row
  only looks positions up; the gutter is there whenever the overview has a link, so moving the
  pointer never shifts the rows. With `tree_links` off (`TreeView::links`) they are not built, so
  the tree shows no line, gutter, `← 1, 2` or needs in the tooltip; the assistant card still does.
  The switch keeps the rows, so it does not scroll to the selected one as the other tree switches do. The needs side, the block's dot and those number badges are
  blue, the users side is muted. `hovered` is a row, not a section: moving down
  enters the next row before it leaves the old one, so only the row that is still hovered may clear it;
  the tree body clears it too, since a row scrolled away never reports the pointer leaving, and so
  does closing the tree (`toggle_tree`). A
  header's separator is a child under the rail with a transparent border keeping its pixel,
  because GPUI paints an element's own border over its children and would cut the line; and the row of the current file takes its left border off the line's offset,
  because GPUI places an absolute child inside the border.
- Current block (`ReviewOverview::current`): a file opened from a block row, the card or
  navigation sets it; a file opened any other way (`diff:` link, ⌘P, the hidden list, a
  thread) keeps the current block when it holds the file, else takes the first block that does
  (`section_for`); a rebuild of the sections (the switch turned on, a new layout) keeps it when
  it holds the shown file, else takes the first block that does. `install` clears
  `current_file` before the tree is rebuilt, since the old index may name another file of the
  new review. Only the row (current block, file) is highlighted as current; with the current
  block collapsed the tree selection stays where it was (else on that block's header) rather
  than moving to another block's row of the same file. A load that opens the first unviewed
  file in block mode opens the first unviewed entry, on its block. Navigation in
  block mode walks the (section, file) entries in display order, tracked files only
  (`overview.entries`): next/previous file, the cross-file step (landing on the first or last
  change the view shows) and "next unviewed", which skips entries already viewed; a split file
  is visited once per block;
  from a file that is not an entry (a hidden one) the step goes to the entry of its neighbour in
  tree order. `progress()` and the toolbar's `n / m` stay on unique files.
  Opening an entry shows only the block's runs of that file (Diff content, above) with the
  change cursor on the first one; with "Whole file" on it shows the file and scrolls to the
  block's first run, unless the rendered Markdown is shown. The Viewed button, space in the
  diff and auto-mark act on the entry: the block's runs of the file, or the whole file with
  "Whole file" on or outside block mode; auto-mark marks the entry being left (another file
  or another block of the same file) after the dwell time, so block 1 never marks the runs
  block 2 still has to show. `collapse_viewed_folders` folds finished folders inside a block
  and the block whose entries are all viewed. An outdated overview (written for another head) keeps the mode and
  puts a quiet "overview for an older head" in the Files header.
- A card click (`AgentEvent::OpenBlock`) closes file search if open, shows the tree sidebar if
  hidden, switches to Groups mode when `agent.enabled` (rebuilding sections
  synchronously), expands the block, opens its first unviewed file (in the block's tree order;
  the first when all are viewed) on its first run, scrolls the block header to the top, and
  makes the block current. From the single-commit view it parks the block
  (`ReviewOverview::pending`), returns to all changes like a `diff:` link and opens it once the
  layout is in.
- Default keys live in `keymap.rs` and can be changed in Settings; the contexts below are
  what the registry binds. Key bindings in the tree (context `ReviewTree`) are single letters (`j/k/h/l`, `space`/`v`,
  `n/p` for the next/previous file); anywhere in the review (context `Review`) they are
  `space` (viewed) and modifier or function keys (`alt-up/down` and `f7`/`shift-f7` for the
  next/previous change, `alt-left/right` for the previous/next file, `cmd-b`, `cmd-r`,
  `cmd-1/2`, `cmd-f` find in file, `cmd-p` filter files, `cmd-shift-c` copy path, `f4` open in editor). `space` and the `alt-` arrows pass through (`cx.propagate`) while an input has
  focus, so typing a comment never marks, switches files or eats a word jump. No
  `alt-<letter>` binding: on macOS bindings match before text input, so it would eat the
  character the layout types. Toolbar tooltips name their key through `tooltip_with_action`,
  so they follow the bindings.
- Change navigation (the toolbar arrows, `step_change`) follows IntelliJ's next/previous
  difference with a change cursor in place of the caret. The changes are
  `ReviewFile::changes`, runs of changed lines from the displayed patch (so with "ignore
  whitespace" a whitespace-only edit is not a stop). A jump scrolls to the change's anchor,
  up to two context lines above it, never to a folded line, since `scroll_to_line` would
  unfold it. Next goes to the change after the cursor, so from a freshly opened file it is
  the first one. Previous goes to the one before it; after a manual scroll (wheel, scrollbar
  or a click inside the diff, or the diff's own scroll keys) it first returns to the cursor's
  change. Past the last (or before the first) change, one press shows a hint for 3 s and a
  second press opens the neighbouring file in tree order, at its first (or last) change; a
  manual scroll or another jump disarms it. No wrap-around after the last file. Opening a
  file any other way resets the cursor. The viewport position itself is private to
  `ui_components::diff::DiffState`, hence the cursor and the scroll detection.
- Auto-mark (`auto_mark_viewed`): leaving a file for another marks it viewed if it was shown
  for at least `AUTO_MARK_DWELL` (0.5 s); each decision is logged at debug level, so running through the tree with j/k marks nothing,
  and unless the user unmarked it by hand (`kept_unviewed`, keyed by path + run fingerprint,
  or file fingerprint for a file without runs, so unmarking one block's part leaves another
  block's part to auto-mark, and it survives reloads of this review). Reloads and the first file of a load never mark anything.
- A reload that finds the same files with the same fingerprints (and the same whitespace and
  context setting) changes nothing, and a reload that keeps the shown file's fingerprint
  keeps its `DiffState`, so the work-tree reload on window activation does not reset the
  scroll, the expanded context or the selection. A merge request always reinstalls.
- The tree panel is drawn here rather than with `h_resizable`, so it can slide: toggling
  animates its width over `TREE_SLIDE` (ease-out, as in pawse) while the content keeps its
  full width inside an `overflow_hidden` box, and a closing panel stays rendered until the
  slide ends, covered so it takes no clicks. The first render of a review does not animate.
  Hiding the tree while it has focus moves focus to the diff first; otherwise the focused
  element vanishes and the `Review` key bindings (⌘B included) stop reaching the review. The drag handle on its inner
  edge (a 6 px hit target with a centered 2 px `drag_border` hover line, attached to the diff's
  left edge when the tree is on the left and to the tree panel's left edge with the border on
  its inner box when on the right, so neither sibling nor border paints over the highlight)
  resizes it within `TREE_WIDTH_RANGE`; the width is saved to settings 400 ms after the
  last move by a detached task, so closing the review right after a drag still saves it.
- The comment composer survives file switches and reloads; Cancel or a submit closes it.
  Cancel asks first when it holds text, and so do the
  workspace's review switch, window close and Quit — those also count an edited draft, a
  typed review summary and a comment not yet sent or failed (`has_unsent_comment`). While the composer holds text another line
  or Reply does not open a second one: `reveal_composer` scrolls to it (a reply to a thread
  not drawn in the diff opens the comments sheet on its tab), focuses it and says why.
- Sending (`outgoing.rs`): a submit closes the composer at once and puts its text where the
  composer was, as a card tagged "Sending…" (a line comment in the diff, a reply under its
  thread, a general one on the sheet's General tab), so nothing waits for the host's answer
  and the reload after it. Sends go one at a time in submit order: GitHub keeps one pending
  review per user, and two first drafts sent together would both try to start one; the next
  draft may still carry no review handle (the reload that brings it has not landed), and
  `forge`'s `add_draft` then looks the pending review up itself, so it joins the one the draft
  before started. A sent card says "Sent" (no spinner) until a successful reload of its kind
  (drafts: the pending review; comments: the discussions) that started after the send
  finished, counted by `pending_loads` / `discussion_loads` (the state is set before that
  reload starts, and a request that is no longer open prunes at once), then the real card
  replaces it; a failed reload keeps it. A reply whose resolve fails after the reply went
  through counts as sent, with a resolve error notice, so Retry never posts it twice. A failed
  send shows "Not sent" with the error, Retry (back in the queue), Edit (the text and the
  resolve choice back into a composer for the same target, unless the composer already holds
  text, which it reveals) and Discard (asks first); neither acts once the request is no longer
  open. The error notification is shown too. While a draft is queued, sending or sent but not
  yet reloaded, the review sheet's Submit is busy: the host would submit the review without it.
  Closing the window or quitting while a send is in flight asks as for unsent text, though the
  send itself is not cancelled and may still arrive.
- Comment images (`remote_images.rs`): gpui has no HTTP client here, so a markdown image
  address is turned into an `ImageSource::Custom` that loads it as an asset: the request's
  `ImageBase` resolves it (`forge::image_url`: a GitLab `/uploads/…`, a project web URL to an
  upload or `/-/project/<id>/uploads/…` become the uploads API, `/api/v4/projects/<project>/uploads/<secret>/<file>`, which takes the token
  where the web path takes only a browser session, from GitLab 17.4; a root-relative path joins
  the forge's base; `data:`, `file:` and bare relative paths are refused). The forge token goes
  only to the forge's own origin and only to upload paths (`forge::image_token_allowed`:
  GitLab's uploads API, GitHub's `/user-attachments/assets/<id>` and
  `/<owner>/<repo>/assets/<number>/<id>`), and only on the first request: every redirect
  leaves without it (GitHub sends attachments on to signed S3 or
  `private-user-images.githubusercontent.com` URLs). Every hop must be the forge's own origin
  or a public host (`forge::image_host_allowed`: no loopback, private, link-local, CGNAT or
  multicast address, no single-label, `.local`, `.internal`, `.lan` or `.home.arpa` name), so a
  comment cannot make the app call into the reviewer's machine or network; a name that
  resolves to a private address is not caught. Any other http(s) image loads without a token.
  A body is capped at 20 MB; a raster at 16384 px a side and 40 Mpx before decoding, and
  anything over 2048 px a side, a GIF or a WebP is decoded once and stored as a PNG within
  2048 px (its first frame); an SVG goes through `review_core::check_svg` and is refused when
  usvg's size for it (`usvg::Tree::size`, the version gpui draws with) is over 4096 px a side
  or 4 Mpx, or it declares no width, height or viewBox (`svg_canvas`; usvg would size it by
  its content, text included, which needs the fonts gpui has). Decoded images count against a
  256 MB budget per session, after which no more load: each image reserves its size before it
  is decoded (a raster's full pixels, an SVG's canvas drawn at 2×; refunded on a failure) and
  settles to the decoded frames after, so the images of one comment, loading together, cannot
  pass the budget between them. Results, failures included, stay in
  gpui's asset cache for the session; the asset load notifies the view that drew it. gpui-base
  calls the resolver on every render of an image, so `source` keeps the made `ImageSource` per
  base and address (thread-local, as an `ImageSource::Custom` is not `Send`) and a frame
  allocates nothing.
  The rendered Markdown view uses an empty `ImageBase`, so only absolute http(s) pictures show
  there.
- A merged or closed request is read-only (`request_open`): the header tags its state, and
  no composer, reply, resolve, own-note edit, draft or new-push check is offered; its
  discussions still show.
- Review drafts (`pending.rs`): where the host takes a draft for the target (`can_draft`:
  any line; a reply to a thread that takes replies; a general comment only on GitLab), the
  composer's primary button and ⌘/Ctrl-Enter add it to the review ("Start a review" before
  the first, "Add to review" after) and "Comment now" posts at once; elsewhere the primary
  button posts. While a GitHub review is pending, GitHub takes no single line comment, reply
  or approval outside it, so "Comment now" is hidden there (`direct_blocked`) and Approve
  opens the review sheet with Approve chosen. The resolve checkbox (GitLab, an open
  resolvable thread) resolves the thread on submit for a draft, or right after the reply
  for "Comment now". Drafts show as cards in the diff (line drafts) or under the
  thread they answer, tagged Draft; the header's "Review · N" button (shown while a review
  is pending) opens the sheet. The verdicts offered are the host's, Approve and Request
  changes only when the user may approve; Submit needs a draft, a summary or a verdict other
  than Comment (on GitHub, Request changes needs a summary). A submit, success or not,
  reloads the discussions (a GitLab submit is several calls and may stop halfway). Drafts load
  with every discussion reload; a failed first load (an old GitLab without the draft notes
  API) leaves `pending` empty and the composer posts directly, and a failed later load keeps
  the drafts already shown. A line draft GitLab stored without its line (`forge`'s
  `DraftLineIgnored`) fails its outgoing card with a message pointing at "Comment now"; its
  Edit brings the text back into the composer, where that button is. The verdicts are fixed when the sheet opens (`ReviewForm`), and
  the header label and the composer's key hints are built when their data changes, not per
  frame. The composer's footer wraps: in a narrow card (the sheet) the key hint keeps one line
  and the buttons move below it instead of squeezing it to a letter-wide column.
- Local notes (`local_notes.rs`): a branch comparison and the uncommitted changes have no host, so
  the composer there (`takes_notes`) saves a note to `app_db` instead of sending a comment; a merge
  request never takes notes, open or not. A note is a `DraftView`: the drafts' card, sheet row,
  edit, delete, go-to, file index and overview marker serve both, and only the write side and the
  labels differ (`index_drafts`, `save_draft_edit`, `delete_draft` and `submit_composer` branch on
  `takes_notes`). `drafts.list[i]` is `local_notes.stored[i]`. A context line is noted by its new
  number, whichever side was clicked, so the copied line number is one the agent can open. Every
  install places the notes again by their text (`review_core::NoteAnchor`); one whose line changed
  is outdated: listed with its old line and code, not drawn. In commit mode nothing is placed, and
  nothing is outdated either. `comments_aligned` does not matter here: notes use the shown patch.
  A note still being written holds the anchor of the line it was opened on (`Composer::note`) and
  is saved with it, whatever the diff shows by then; an install moves the composer after its line
  (`follow_open_note`), leaves it at the old number when that line was rewritten, and when the
  diff no longer has the place, saves the text as an outdated note with a notice, since a composer
  that is not drawn can be neither saved nor cancelled.
  Each write reads the list back in the same task, and the composer closes only once the write
  succeeded, so a failed write keeps the text; `drafts.busy` keeps writes one at a time. Another
  window on the same review shows a new note at its next load. The header's "Notes · N" button
  shows only while there are notes.
- New pushes (`push_watch.rs`): while a merge request's window is active, at most every
  5 minutes (a 30 s tick checks the time, and window activation checks at once) one request
  fetch compares the head with the loaded one; nothing is fetched in an inactive window. A
  new head shows a banner under the header until a reload installs it; the diff is never
  replaced on its own, so the text does not move under the reader. Posting a comment checks
  at once, whatever the time since the last check: GitLab moves a line comment made against
  an older version onto the request's latest diff, so its head no longer matches the loaded
  one and it is listed (as outdated) but not drawn in the code until a reload; the banner
  offers that reload. A submitted review checks at once too, for its line drafts.
- Starting a line comment (`can_comment_lines`): no `on_add_annotation` button (it trails
  the pointer over the code and is lost when a press clears the selection it hangs on).
  Instead the hovered line gets one gutter marker (`comment_marker`, set by
  `set_hovered_line` only when the hovered `comment_marker` position changes, which then
  redraws): a faint comment icon in the marker lane, right of the line number (the lane is the
  only slot the component offers), no fill; a click opens the composer. The icon shows only
  while the pointer is on the row's left padding, line numbers or lane, not over the code:
  the row's left padding, line numbers or lane, not over the code: the marker spans that
  strip with a transparent group element (`comment_hot_zone` repeats the component's gutter
  geometry, sized for at least `GUTTER_DIGITS` digits since the file's widest number is not exposed; it takes no input, so line-number
  presses still reach the gutter) and the icon is drawn on that group's hover. The marker
  itself stays on the hovered line, so the lane is never empty when the icon is wanted.
  `sync_gutter_markers` rebuilds the pre-indexed `DiffGutterMarkers` only when blame marks,
  split/unified mode, moved markers, hovered `comment_marker`, or `comment_lane` change (never
  per frame); `annotations` (`DiffAnnotations`) and `diff_decorations` (`DiffDecorations`,
  moved-code before Find hits via `rebuild_diff_decorations`) are likewise pre-indexed when
  their inputs or the theme change so `render_diff` passes O(1) `Rc` clones. A `COMMENT_LANE`
  marker at line 0 (no such row) keeps the lane while nothing is hovered, so the code does not
  shift under the pointer. Gutter markers order as blame, then moved-code jump markers, then
  the hover comment icon, then the lane spacer, so blame chips win when enabled and moved
  markers stay clickable on each block's first line. Lines GitHub
  would reject (`line_commentable`) get no icon, and a click on their number explains the
  3-line rule in an info notice.
  A line-number gesture opens the composer when the mouse is released: `SelectionStarted`
  sets `gutter_gesture` and the next `SelectionEnded` takes it, so a Shift-arrow selection,
  which ends without starting, opens nothing. `AddComment` (C) comments the selection, else
  the line under the pointer (`hovered_line`, from `on_line_hover`). Leaving one line reports
  after entering the next (handlers run in reverse paint order), so a line's `None` within
  `HOVER_SWAP_WINDOW` of an enter is ignored; a later one (the pointer moved onto a card, a
  hunk header or below the code) clears the line and its icon, as does leaving the diff area
  or installing a review). Opening the composer clears the selection. The On code tab's
  empty state names both ways.
- Notifications go to the review's own window (`window_handle`) through `cx.defer`, never to
  whichever window happens to be active, and never inside that window's own update.
- The review observes the settings: a new diff layout applies at once, a change of "ignore
  whitespace" reloads.
- The `DiffState` mode is decided per file in `SingleFile` mode (`diff_mode`): an added or deleted file is always
  unified (one column, whatever the layout setting), anything else follows the setting; in `AllFiles` mode
  `DiffState` uses the saved layout across all files in the feed. The
  toolbar keeps showing the saved layout. `sync_diff_mode` applies it before a new file or feed
  goes in (`show_file`, `finish_feed`) and when the layout changes (`apply_settings`, `set_layout`),
  never from `render`.
- With the Split setting the `Diff` soft-wraps, whole-file views included: the component
  splits its content width at the split ratio and wrapping pins that width to the viewport,
  so the two columns always share exactly the viewport. With Unified, long lines scroll
  horizontally, whole files too. Wrapping follows the setting rather than the mode shown, so
  a file looks the same as its neighbours under one setting.
- The split divider: the app draws the handle and passes `Diff::split_ratio`. The boundary
  is the original column's right border, at `viewport · ratio` from the body's left edge;
  the `Diff` fills `diff-area` without a frame, so with `W` = area width the line covers
  `[W·ratio − 1, W·ratio)` in `diff-area` coordinates and the handle is centred there.
  `W` comes from a `canvas` in `diff-area` that stores its width
  (`split_width`) after layout, the same one-frame lag as the component's own viewport. It asks
  for the next frame itself, and so does the pinned header after `feed_sync_frame`: GPUI drops
  a `notify` made while drawing, and both would stay stale until the next mouse move. The
  handle shows only when the file is in two columns (mode Split, text with changes) and `W`
  fits two `SPLIT_MIN_COLUMN`s (160 px). The ratio shown is `fit_split_ratio`: each column at
  least 160 px and within the component's 0.1–0.9, 50/50 when narrower; the saved
  preference is not rewritten by that fit. The ratio goes to the `Diff` only in Split mode:
  it is part of the component's layout key, and without soft wrap every change re-measures
  the whole file, which a width-dependent fit would trigger on every frame of a resize. A
  drag is relative to its start: mouse down stores the start x and the ratio shown
  (`split_drag`), each move sets `(W·start + dx) / W`, so the boundary never jumps under the
  cursor; mouse up anywhere clears it through `diff-area`, which outlives a handle that
  disappears mid-drag. The handle blocks
  mouse input to the code under it (not scrolling), shows a `drag_border` line on hover and
  while dragging, and a double-click resets to 0.5. `resize_split` saves the ratio 400 ms
  after the last move, detached, like the tree width.
- Blame (`settings.show_blame`, the toolbar toggle and `ToggleBlame`, no default key; the
  setting is global, so every window follows it): the shown file is blamed off the UI thread
  on both sides in one task — the new side at the review's head commit (the work tree for
  the uncommitted-changes review), the old side at `base_sha` under the old path — skipping
  the side an added or deleted file lacks. One side failing still shows the other; only both
  failing counts as a failed blame. A fetch starts `BLAME_DELAY` (120 ms) after the
  file is shown, so running through files with j/k starts no `git blame` (a started one runs
  to its end: the blocking child is not killed when its task is dropped). Results are cached
  by both sides' (rev, path) for the installed review; a reload that installs a new review drops the
  cache and refetches, and an unchanged reload keeps it like everything else but retries
  failed blames. Chips are shown only for the file and content they were computed for: the
  same key with the same fingerprint keeps its chips until the refetch lands (a work-tree
  reload does not blink); anything else shows an empty lane until its result arrives, and a
  result that lands after the file changed is cached but not shown. A failed blame leaves
  the lane empty and shows one notification until the next reload or toggle.
- Blame chips use the `Diff`'s marker lane (between the line numbers and the code, one row
  high and one row wide, in each column in split mode, once in unified): no extra row. In
  split mode each column gets its own side's chips, so the lane the component opens on the
  left is never empty; unified mode shows the new side only (the old side for a deleted
  file), since a context row would otherwise carry two chips (`BlameMarks::markers`). A
  chip sits on the first line of each run from one commit and on the first line of each
  block the default folding shows (`review_core::LineMap::shown_block_starts`). It is the author's initials on a tint picked from the commit id
  (`review_core::blame::tint_index`) over six theme hues at two strengths with the theme's
  foreground, so it reads in light and dark themes; uncommitted lines get a muted "you". The
  tooltip shows author, relative date (computed when it opens), short id and summary. While
  blame is on, the lane stays even before results arrive or when there are none (a
  placeholder marker on no line), so the code does not shift sideways on every file switch.
  Markers and chip data are built when a result lands; `sync_gutter_markers` merges them into
  `DiffGutterMarkers` only when inputs change, so `render_diff` clones the cached container in
  O(1) and looks a chip up by binary search.
- With "ignore whitespace", line maps come from a second patch without `-w`, matched by path,
  so comment positions follow the host's real diff rather than the whitespace-blind one;
  `ReviewFile::display_map` keeps the shown patch's map (`shown_map`), from which `changes`
  and blame's block starts are taken.
- A discussion whose position has no line (file or image comments) is listed on the On code
  tab without a line; one with no file at all on General. Tree rows show comment counts (a
  collapsed folder: the sum of the files under it) unless `tree_comments` is off, a switch in
  the tree's view options (the eye). A viewed file is tinted green with a check; striking its
  name through is another switch there (`strike_viewed`, off by default).
- Header buttons on the right, in order: refresh, comments (merge requests only), assistant
  (`Icons::Sparkles`, every review kind, while `agent.enabled`; `ToggleAgent`).
  The assistant button stays clickable while a turn runs (no loading spinner, since `Button::loading`
  blocks clicks) and is highlighted while a finished overview
  waits unread behind the closed panel. The panel sits at the right edge of the body, after the
  diff and before a right-hand tree, and never covers the diff.
- `diff:` links of the assistant go through `open_diff_link`, modeled on `reveal_discussion`:
  the file is found by path, then by the `old_path` of a renamed file (`agent::plan_link`); a file
  not in the diff shows a warning notification and nothing else; the file is shown even when the
  hide rules hide it (it then has no tree row); a line the file's shown line map does not have
  keeps the view on the file; otherwise the diff is focused and scrolled to the first line of the
  range that exists, on the old side for `L` links. In the single-commit view the link is parked
  in `pending_link`, the review returns to the whole comparison (`show_all_changes`, the same
  reload the commits picker's "All changes" does) and `install` resumes it once the new review is
  in (dropped when the load fails or a commit is still shown), or, with Blocks on and the
  layout still resolving (`ReviewOverview::resolving`), once it lands, since the layout narrows
  the file to a block's part; a second click meanwhile replaces
  the parked link instead of starting another return. A line on an out-of-scope change (or in a
  skipped multi-hunk section) widens the view first (`widen_for`), while an unchanged line inside
  an in-scope file unfolds in place. Jumps to a thread, a draft, the composer, a link or moved
  code go through
  `DiffState::jump_to_line`, which keeps the line on screen if it already is, else places it a
  third of the way down, and flashes it; in all-files mode the feed carries that choice in
  `PendingScroll::Line`'s `LineReveal::Jump`. Change navigation and find keep
  `scroll_to_line` (`LineReveal::Scroll`): their targets are already highlighted. Both keep the
  target clear of the pinned header, whose height goes to the `Diff` as `jump_inset`. It is
  measured on the real file headers (`feed_sync_frame`) and kept in rems, because after a change
  of the interface scale in the middle of a file only the pinned one is on screen. A jump within
  one file leaves the pinned header up, else it would blink. `feed_sync_frame` tells a manual
  scroll by headers that moved between two frames, so a jump that settles over several frames
  counts as one and "previous" would first return to the same change; `scroll_to_line` is in
  place in its first frame.
  `AskAgent` puts a link to the selection into the assistant's input; the selection is not
  linked in the single-commit view (`agent/doc.md`). The
  diff area has a context menu with that one item while the assistant is enabled (the selection
  is captured when it opens, because a click on the item clears the text selection); the hover
  callback tracks the hovered line for comments, Find anchor and all-files hover fallback, and
  only asks for a re-render when it moves the comment marker.
- Approve button (left of the refresh button): "Approve" (with the count when others
  approved), "Approved" in the success style once the user approved (a click withdraws on
  GitLab), or just the count when the user can't approve (their own request); hidden when
  none applies.
- Comment editor: the formatting keys (⌘/Ctrl B, I, E, K; ⌘/Ctrl-G for a suggestion,
  ⌘/Ctrl-Shift-P for the preview) are bound in the `CommentEditor` context, which sits inside
  `Review`, so while typing ⌘B is bold rather than the tree toggle; quote and the lists have no
  default key. A key needs a modifier there (`keymap::needs_modifier`), since a bare letter
  would eat typing. A button keeps working while the input lost focus to it: the input's
  selection survives, the edit applies to it, and the input is focused again. Preview moves
  focus to the editor itself, so the shortcuts still reach it; ⌘/Ctrl-Enter (an input event)
  submits only from Write. While the editor holds focus without its input (Preview, or a
  click between its buttons) it swallows the review's plain-key actions (Viewed, add comment,
  change and file steps, open in editor), which the review would otherwise run, since they
  check only for a focused input. The preview text is taken when Preview opens, not per frame.
  The input (and the review summary on the sheet) is drawn with `appearance(false)` inside the
  app's own input-colored border, as the find bar's is: the component's focus ring, a thick
  outline around a field inside an already outlined card, is left out. "Suggest a change" is offered for a line composer on a line the
  new side has (a context or added line), with that line's text from the shown patch
  (`review_core::new_side_line`; with "ignore whitespace" git prints context lines as the new
  side has them); both hosts apply a ```` ```suggestion ```` block to the commented line.
- Rendered Markdown (`settings.markdown_rendered`, the toolbar's book button on a Markdown
  file, `ToggleRenderedMarkdown` with no default key; global like blame): the file's old and
  new text (blobs, the work tree's new side from disk; each up to 2 MB, else "too large") is
  read and diffed on the background executor when the file is shown, keyed by path +
  fingerprint and a generation as the image preview is, so an unchanged reload keeps it and a
  late result for a file the user left is dropped. Each row is one block per side, each side a
  `remote_markdown` view of `render_text` (links open only for http, https and mailto; images
  are URIs, so a relative picture in the repository does not show). In two columns (the
  `DiffState` mode is Split: an added or deleted file is one column, as in the diff) the left
  column is `ratio` of the width and the right one starts with a 1 px border; like the `Diff`,
  the view has no frame, so the split divider sits on that border and drags both. A changed side
  has a thick bar (danger on the old side, success on the new) and a faint tint; changed words
  are `<mark>`s in the theme's colors at 30 %, written as `#rrggbbaa` when the rows are built,
  and rebuilt on a `Theme` change. One column shows a changed block's old version above the
  new one, faded. Runs of unchanged blocks keep 2 blocks next to a change and fold the rest
  when that hides at least 3 (`build_items`, which also writes each fold's label); a fold
  expands in place (`ListState::splice`), so the scroll stays. Rows go in a virtualized `list`;
  built when the diff lands, never in render. A file without a rendered change shows every
  block and says so. Next / previous change keep a cursor over the starts of changed runs
  (an ordinal, so expanding a fold keeps it), as the code diff does, rather than reading the
  list's scroll top: a list shorter than the viewport snaps its top back, which would repeat
  one change forever. Past the last (or before the first) change, or when the view shows
  "too large" or "failed", the step goes to the neighbouring file as in the diff. Find works
  here too: the bar's hits stay lines of the file (`FindBar::found_lines`), and the blocks
  holding them are tinted with the code view's find colors on their side
  (`sync_markdown_find`, per row, rebuilt when the hits or the rows change); stepping
  scrolls to the block of the current hit's first line, expanding the fold that hides it
  (`reveal_markdown_find`). Threads,
  drafts, blame and the composer live in the code view only: the view's header
  counts the file's threads and drafts and offers "Show code", and anything that reveals a
  line (a thread, a draft, the composer, a `diff:` link with a line) shows the code too. That
  is `code_for`, the current file only, not the setting: opening another file renders again,
  and the toolbar button (selected while the view shows) renders this file again. `AddComment`
  does nothing while the view shows, since the hidden diff's selection is not what the user
  sees. The block's part and "Unviewed" do not apply: the view always renders the
  whole file.
- Image preview: a binary file (`ReviewFile::binary`) whose existing sides all have an image
  extension (png, jpg/jpeg, gif, webp, bmp, svg, ico, tif/tiff: what gpui's `ImageFormat`
  decodes) shows "Before" and "After" panes instead of the `Diff`; an added file only After,
  a deleted one only Before. Each side's format comes from its own path, so a rename that
  changes the extension decodes both. Other binaries keep the `Diff`. An SVG git diffs as
  text stays a text diff. The panes sit side by side and stack when the diff area is
  narrower than `STACK_BELOW`; each image is scaled down to fit its pane, never up
  (`ObjectFit::ScaleDown`, one image pixel per logical pixel), with its pixel size and byte
  size under it. A side is read with `Repo::blob` (the work-tree review reads its new side
  from disk, since `hash-object` there writes no object); over `MAX_PREVIEW_BYTES` (20 MB,
  checked with `blob_size` or the file's metadata before reading) it says too large, and a
  read or decode failure says so in the pane and logs a warning. An SVG goes through
  `review_core::check_svg` before gpui renders it: gpui's renderer uses usvg's default
  options, which read any file path an `<image>` or `<feImage>` names (`/dev/zero`, a UNC
  share on Windows) and unpack svgz without a limit, so an SVG in someone's merge request
  could hang the app or leak the user's Windows credentials. The same check caps pictures
  embedded in the SVG at `MAX_PREVIEW_PIXELS`, as for a raster file; refused, it shows the
  failure text. Reading and decoding run
  on the background executor, one task per side; the state is built when `show_file` puts a
  new file in and when a side lands, keyed by path + fingerprint (an unchanged reload keeps
  it) and a generation, so a result for a file the user has left is dropped. Only the shown
  file's images are kept; replaced ones are removed from the sprite atlas (`drop_image`,
  deferred so every window is free), as are the last ones when the review is released.
- Header branch chips: the name opens a fuzzy branch picker for that side only (the branch
  list is read with `git for-each-ref` each time a picker opens, off the UI thread);
  picking emits `ReviewEvent::Open` with that side replaced and the other kept, and the
  window opens it as a new review exactly like the start screen does, recording it as the
  repository's last review. Picking the other side's branch, or the current one, does
  nothing.
- One commit: branch and merge request reviews have a ghost commits button in the header
  (after the branch chips, or after the MR's "source → target · author"; none for the work
  tree or an empty range). It reads "N commits" (tooltip: the merge base and the count for
  a branch review), or the chosen commit's short id and subject cut to 48 characters
  (tooltip: subject and author). Its picker lists "All changes", then the range's commits
  newest first (subject; short id · author · relative time, searchable), the current one
  checked; entries are built when it opens, so times and language are current. A choice is
  `ReviewView::commit`, view state only: not saved, gone with the view. `build` then diffs
  the commit's first parent (the empty tree for a root commit,
  `Repo::first_parent_or_empty_tree`) against the commit, so `base_sha`/`head_sha` are that
  pair and blame runs at the commit; `commits` stays the whole range and `merge_base_sha`
  the range's base. A load whose range no longer holds the commit falls back to all changes,
  and `commit` follows what was installed (a failed load restores the installed one).
  `install` treats a different commit as a new review: no "unchanged" fast path, the shown
  file is not kept and the first unviewed file opens. In commit mode no discussion is placed
  on a line (all go to the sheet), the diff offers no line comment and a pending line draft
  is neither drawn nor sent, since comment positions refer to the request's diff. Viewed marks key
  on the commit's blob pairs; the full diff of a file counts as viewed once viewed pairs chain
  from its old blob to its new one (`ViewedStore::is_viewed`), e.g. every commit that changed
  it, a rename included, and unmarking it there removes those pairs (`covering_marks`). A pick during a pull or a post loads without taking `busy`, so it
  never clears theirs. The unchanged-reload check also compares the commit list and the
  merge base, since in commit mode a grown range keeps the same pair and files.
- Viewed progress leads the tree header (`viewed/total` and a thin bar, the count in the
  tooltip), read from `progress()`: it belongs with the files it counts, and the review
  header is left to the request (approvals, comments). The header has no "Files" title —
  the list says what it is. Its menu opens from its left edge. With the tree hidden it is
  not shown. As the tree narrows (`ProgressFit::for_width`, in rems so it follows the
  interface size, the count's width from its digits) the count goes first (the tooltip
  still has it), then the bar shrinks to a small floor; the progress box clips rather than
  overlap the header buttons. The header's button row is `TOOLBAR_HEIGHT_REMS` tall with its
  border, like the file toolbar beside it, so the two bottom borders line up at every
  interface size (in rems, as the buttons in them are); the filter
  field slides out below that row.
  The tree's view options popover opens toward the diff (from the button's left edge when
  the tree is on the left), so the files stay visible while the options change.
- File actions: the tree row menu starts with Copy path, Open in editor, Open in GitLab (or
  on GitHub), then a separator and the hide items; a folder gets only Copy path. Right-click
  on the toolbar's path opens the same items for the shown file, with their keys. Copy path
  writes the repository-relative path (the new one; the old one of a deleted file) and says
  nothing. Open in editor is not offered for a deleted file; the file is
  `root/new_path` in the work tree, checked on the background executor, and a missing one
  is an error notification, not a launch. Its line: for the shown file the change cursor's
  change, or the end of the diff's selection on the new side when the user scrolled or
  clicked since the jump (or there is no cursor), then the first change, then 1; any other
  file its first change. A change's line is its first added line, or for a pure removal the
  new line in its place (`anchor.new` plus the context lines between them), never the
  anchor itself, which sits up to two lines above the change.
- Editor launch (`settings.editor_command`): empty runs the OS opener (`open`, `xdg-open`,
  `explorer.exe`, whose exit code is ignored since it is 1 on success), which cannot jump to
  a line. Otherwise on macOS/Linux the template runs as `$SHELL -lc` (a login shell, so the
  PATH from the profile files, not the interactive rc files, reaches a GUI app; `/bin/sh`
  when `$SHELL` is not an sh-family shell or fish). `{root}` (the worktree that has the
  review's source branch checked out, found by `git_repo::worktree_for` when the editor
  opens, else the repository's work tree; the file is taken from the same checkout, so its
  lines may differ from the reviewed head),
  `{file}` and `{line}` become references to `NITPICK_ROOT`/`NITPICK_FILE`/`NITPICK_LINE`,
  passed in the environment, so the path never goes
  through quoting; the reference depends on the quoting around the placeholder
  (`substitute_shell`): `"$VAR"` outside quotes, `$VAR` inside `"…"`, `'"$VAR"'` inside
  `'…'`, so `{file}`, `"{file}:{line}"` and `'{file}'` all pass the path as one word. A
  template without `{file}` gets the file appended. On Windows the template is split on
  whitespace (double quotes group a word, so a quoted `Program Files` path works) and the
  values substituted per word; nothing goes through `cmd`, which would re-parse `&` or `|`
  in a file name: a bare program name is looked up on `PATH` with `PATHEXT`, so a
  `code.cmd` shim is spawned directly and Rust escapes its arguments. Spawned with null
  stdio on the background executor; the app never waits for the editor: it polls the child
  for `FAILURE_WINDOW` (5 s), reports a spawn error or a non-zero exit in that time as an
  error notification naming the command, then only reaps it. stderr is not captured, since
  a pipe dropped while the editor lives on would break its writes.
- Editor presets (`editor_presets`, the settings field's Presets menu fills the template):
  VS Code / Cursor `code {root} -g {file}:{line}`, Zed `zed {root} {file}:{line}`, JetBrains
  IDEs `<script> {root} --line {line} {file}`, on macOS `open -na "<App>.app" --args …`
  instead, which needs no command-line launcher. Each passes the repository first, so the
  editor opens (or reuses) it as a project and the file inside it, with its language
  servers, rather than as a lone file (JetBrains' LightEdit).
- Open in browser: the file at the review's head commit, `{project}/-/blob/{sha}/{path}#L{line}`
  (GitLab, and any host other than github.com) or `{project}/blob/{sha}/{path}#L{line}`
  (github.com, or a pull request's host), the path percent-encoded,
  the line as for the editor; a deleted file links its old path at `base_sha`, without a
  line. The project address is `WebLink`, set in `install` (never in render): an MR's
  `web_url` without `/-/merge_requests/<iid>` (GitLab) or `/pull/<n>` (GitHub); for a branch review the `origin` remote, else
  the first one, through `git_repo::parse_remote_url` (`https_base/path`, read off the UI
  thread). None for the uncommitted-changes review or when nothing parses, and then the item
  is not offered. The MR header's own open-in-browser button stays.
- Highlight queries are registered once, by the first `parse`, through gpui-component's
  `LanguageRegistry::register` (same grammar, new query); every highlighter is built after
  that, since files reach the `DiffState` only from a parsed review. Queries of our own are
  written against their grammar's node types; capture names must be gpui-component highlight
  names (a dotted name falls back to its prefix). A node type the grammar lacks fails the whole
  query, and the language is then drawn without colors with only a warning in the log: that is
  why `queries/ecmascript/highlights.scm` keeps to what the plain TypeScript grammar has and the
  JSX nodes are in `highlights-jsx.scm`, joined only for TSX and JavaScript.
- JavaScript is parsed with the TSX grammar, because the JavaScript one breaks off at Flow type
  annotations and loses the colors and the folds' function names around them; on plain JavaScript
  the two do equally well.
- Go, Python and JavaScript/TypeScript name the same things alike: fields, object keys and
  keyword arguments are `property`; names in capitals (two characters and more) `constant`, in
  Go only names declared or known as constants; capitalized names `type`, in Go only real types,
  because a capital there means exported; `self`, `cls`, `this` and JavaScript's `super`
  `variable.special`. Packages, parameters and local variables keep the text color, so that color
  still marks something.
- The assistant's code blocks read the same queries through gpui-component's own highlighter,
  which has no notion of a more specific pattern: the first match reported for a node names it.
  Specific patterns therefore stand before general ones in our files, although the diff does not
  need that order, and `set_highlights` drops the language's `locals` query, whose captures would
  come first and have no color.
- Scrollbar overview ruler (`sync_overview_markers`, `build_overview_markers_scoped`): markers are
  rebuilt only when `overview_cache` is marked dirty or the mode, the feed's loading state or, in
  single-file mode only, the shown file changes; in all-files mode the shown file follows the
  scroll, so keying on it would rebuild on every header crossed. Every input that changes markers
  must call `invalidate_overview_markers`, or the ruler shows stale marks. Thread, draft, outbox
  and composer markers are left out for lines outside the diff's scope (`is_line_in_scope`, read
  when the markers are built), so a scope change is such an input (`rebuild_annotations` runs
  after every install); find markers stay for the whole file, like the hit count. Find emits one marker
  per hit line while its decorations stay coalesced ranges, because a range marker would also
  cover the other side's removed lines between two hit lines. When markers share a pixel the more
  urgent one wins: the active find hit, failed sends, the open composer, pending drafts and sends,
  find hits, unresolved threads, resolved threads. Outbox and composer markers are left out in a
  single-commit view, where line numbers belong to the commit rather than the merge request. The
  change ruler is on only for modified files in single-file mode with `show_whole_file`, where
  changes are spread through the whole file; all-files mode shows each file's viewed state and
  the file boundaries instead.

## Decisions

- Batched review as GitLab does it, drafts kept on the host, on both GitLab and GitHub; no
  multi-line comments for now.
- Notes exist only where there is no host (owner): a merge request already has private drafts, and
  a third choice in its composer would make the reviewer decide each time where a text goes. They
  are meant to be copied in one go to the agent that wrote the code; the app itself sends them
  nowhere.
- New pushes are polled, at most every 5 minutes and only in an active window; a banner,
  not an automatic reload.
- Comments sheet order is the user's choice (newest first, oldest first, by file),
  remembered app-wide; newest first is the default, since the new-comment button sits on
  top.
- Switchable diff view mode: single-file mode holds one parsed file at a time (without an inline
  header row, keeping the file identity in the toolbar), while all-files mode renders the
  continuous scrolling feed with per-file collapsible headers and a pinned sticky header.
- Viewed progress is local; neither GitLab nor GitHub has an API for its "viewed" checkboxes.
- The uncommitted-changes review compares with `HEAD`, not with a target branch.
- Pull is fast-forward only and only from the branch chips of a branch review.
- In single-file mode, added and deleted files show as one whole file, never as a split with an
  empty side, and as plain highlighted code: no change fill, a thin colored bar instead. In
  all-files mode the feed shares one layout and standard change fills across all files.
- In single-file mode there is no inline file header row above the code (the toolbar carries the
  file, as in IntelliJ's diff viewer); all-files mode turns on inline headers and pins a sticky
  header above the code for the file at the top edge.
- The split divider is movable; its ratio is one app-wide setting, not per file or
  repository.
- In single-file mode, "Viewed" lives in the toolbar; in all-files mode, each inline file header
  and the sticky header also carry a per-file "Viewed" control alongside the toolbar button.
- One commit is a view of the same review (the header's commits button), not a separate
  review kind; it is never persisted and disables line comments.
- Find in file tints whole lines via `DiffDecoration`, pre-indexed after moved-code highlights
  in `diff_decorations`. The tints (`FindHitStyle`) are weaker in dark themes, where a strong one
  brings the line close to the brightness of its code; in light themes a weak one would hardly
  tell the current hit from the others.
- "Unviewed" is a toggle the reviewer turns on, not the default view of a changed
  file, and it never marks anything. It filters the review's own diff to the runs not viewed
  yet rather than diffing two versions of the file, so it shares the review's line numbers,
  comments and navigation, and is the same machinery as a block's part.
- Viewed marks are per run as well as per file (owner's call): a block of a split file is
  marked on its own, and a push leaves the untouched runs viewed. Old file marks keep counting
  for every run of their version; the run marks live in the same table.
- Blame is compact: one initials chip per run of a commit in the marker lane, details in the
  tooltip; not Zed's per-line author and date column.
- Copy path, open in editor and open in browser live in context menus and key bindings, not
  in toolbar buttons.
- The assistant is fed by push (`sync_agent`) rather than by reading `ReviewView` from the
  panel: the panel is updated from inside `ReviewView`'s own updates, and reading the parent
  back there would panic.
- The overview is owned by `ReviewView`, not by the panel; the panel only reports a written
  overview and draws the summary it is given.
- Block mode is its own setting (`tree_blocks`), not a third `TreeMode`: an older binary
  reading `"tree_mode": "blocks"` would fail to parse the settings and fall back to defaults,
  token included. Opening a group from the overview card switches to Groups mode whenever the
  assistant is enabled, even with the Groups tab hidden.
- Opening a file from a block shows only the block's runs, with "Whole file" one click away
  (owner's call); the toggle is a window-wide view state like "Unviewed".
- The links between groups are one line for one group at a time, not a graph of all of them
  (owner): it has to stay quiet, and a second map next to the list would be one more thing to
  hold in mind.
- Block mode in the MVP: a split file's comment count and find tint are the file's in every
  block.
- A `diff:` link never edits what the user sees beyond the file and the scroll position: it
  does not toggle the viewed mark, hide rules or settings. Leaving the single-commit view and
  widening a partial view to the whole file are the exception, because a link's line numbers only mean something in the whole
  comparison; showing a rendered Markdown file as code for a link with a line is the same kind
  of step, and it leaves the setting alone.
- Binary images show as before/after panes (GitLab's "2-up"), not swipe or onion skin.
- A Markdown file can be read rendered, as a diff of blocks aligned side by side (or stacked)
  with changed words marked, in place of the code; comments stay in the code view.
- The comment editor writes Markdown text with buttons and keys (GitHub's own keys), with a
  preview; no WYSIWYG editing, emoji picker or image attachments yet.
- A submitted comment shows at once as a "Sending…" card and is replaced by the host's own
  after the reload; nothing is inserted from the host's answer directly.
- Comment images load, with the token only for the forge's upload paths; external images
  load too (the address is the comment author's choice, as in the host's web page).
- `ui_components::diff` runs tree-sitter injections for all languages that ship
  `injections.scm` queries, not only Vue.
