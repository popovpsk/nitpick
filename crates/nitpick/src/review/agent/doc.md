# review/agent

The review assistant: `AgentPanel`, a separate entity that `ReviewView` holds. It is the
slide-out side panel (frame, resize edge, the pinned overview card, conversation, input), the
conversation of one window (held in memory, never written to `nitpick.db`; an earlier one is
read back from the harness), and the orchestration of the harness session behind it (lazy
start, overview, chat, resume, restore, recovery). The header button and the `ToggleAgent` action live in
`review/` and only read and drive this entity.

Not here: running the harness (`agent` crate), the profile table and settings
(`agent_profiles`, `settings_store`), the stored session pointer (`app_db`), the settings screen
(`settings_view`), the link grammar (`review_core::diff_link`) and the text of a question with
attachments (`agent::prompt`), the overview grammar and layout (`review_core::overview`), storing the
overview and laying it out over the review (`review/overview.rs`). Following a link moves the
diff, so that part is `ReviewView::open_diff_link` (`review/`); this module decides what a link
means and keeps the attachments (selections and comment threads) of the next question.

## Files

- `mod.rs` — `AgentPanel` (open / closing / width state, `Phase`, the unread flag, the CLI
  lookup, the model and reasoning-effort selectors and their cached labels/choices, the
  conversation, the session binding, the overview draft and the card's state),
  `Turn`, `Live`, `Bound`, `Activity`, `AgentEvent` (`OpenSettings`, `OverviewWritten`,
  `OpenBlock`), `apply_settings` / `apply_pending_settings`, `select_profile`, `select_effort`,
  `refresh_models`, `locate` / `locate_in`, `unread_after`.
- `run.rs` — the orchestration: `set_review`, reading the stored session pointer, `evaluate`
  (overview decision), `dispatch` / `launch` / `dispatched` / `send_now`, the restore
  (`maybe_restore`, `on_history`, `finish_restore`), the event pump and `apply_event`, session
  binding and its stored state, failure recovery, row bookkeeping, `init`, scratch folders,
  `retire`.
- `claims.rs` — the process-wide set of session ids held by a window (`Claim`, `is_held`, `is_held_by_other`,
  `next_owner`).
- `logic.rs` — the pure decisions: `OverviewState`, `overview_state`, `load_action`, `Request`,
  `OverviewCandidate`, `ReviewResolution`, `resolve_review`, `compose` / `compose_chat`, `no_blocks` (the threshold before a request), `written_blocks`
  (an answer's block decision after it), `goes_out_at_once`, `adopt`, `Resume`, `instructions_due`,
  `with_updated_instructions`, `Launching` / `only_model_or_effort_changed`, `classify` / `problem_text` / `exit_text`,
  `limit_text`, `coalesce`, `restored` / `Restored` (harness history to rows).
- `context.rs` — `ReviewContext` (key, head, the `Brief`, `overview_files`, the work-directory plan), `from_view`
  (reads `ReviewView`), the GPUI-free pieces it is built from (`request_kind`, `file_inputs`,
  `commit_inputs`, `discussion_input`, `thread_position`, `assemble`, `update_delta`), `review_key`,
  `local_head`, `resolve_workdir`, `language_name`. A thread's position is the new line when
  there is one, else the old line, each with its own side's path (a renamed file's old-side
  line names the old path, which exists in the base).
- `messages.rs` — `Role`, `Kind`, `Message` (with an optional one-line `marker` drawn instead
  of its markdown; a text that stops being `review_core::md_diff::is_shallow` while it streams
  (the whole text is checked on each batch: emphasis crosses lines) is shown as one code block
  from then on, since
  gpui-base's parser would overflow its thread's stack on it), `agent_markdown` and
  `guard_links` (the link hook and click handler), row rendering
  (`render_row`, the progress row).
- `card.rs` — the pinned overview card: `CardView` and its rows built from the review's
  `OverviewCard` (`from_card`, with sizes and progress) or from the streamed parse
  (`from_draft`), `overview_running` / `overview_checking`, `rebuild_card`, `render_card` (gist, accordion block rows with hover `ArrowUpRight` to open the group,
  hidden-file candidates).
- `links.rs` — everything about `diff:` links without a GPU: `classify`, `resolve_file`,
  `plan_link` (what a click does), the selection question (`selection_span`,
  `can_link_selection`, `patch_sides` / `locate_selection` for a mouse text selection,
  `PendingSelection`), the thread question (`PendingComment::new` from a `DiscussionView`),
  `Pending` (either kind, with its readable marker and the agent's form), `attach`,
  `numbered`, `compose_question`, `input_with_marker`; on `AgentPanel`: `ask`.
- `panel.rs` — `frame` (the animated, resizable frame `ReviewView` places in the body) and
  `Render for AgentPanel` (title with the compact agent switcher dropdown and the `RotateCcw`
  popover for "Rebuild the overview" and "Reset conversation", outdated-overview banner, the
  card, conversation or empty state, and the composer card with the 2-to-8-row auto-growing
  textarea, inline model `Picker` (`Anchor::BottomLeft`), conditional effort dropdown, and
  send/stop button).
- `live/` — local-only checks against the installed agent CLIs and a real merge request
  (`#[ignore]`, run with `cargo live`); see `live/doc.md`.
- `tests.rs` — everything without a GPU: the program lookup against a throwaway `PATH`, phases,
  review keys, head fingerprint, brief assembly, work-directory choice on throwaway
  repositories, the overview decision table (stored before window), the no-blocks threshold
  and an answer's block decision, failure texts, the changed-comments prefix,
  session claims and adoption, the chat-after-overview route, instruction delivery on resume,
  launch comparison, event coalescing, link resolution against a line map, the
  selection question and locating a text selection in a patch, a restored conversation built
  from composed prompts, restored overview answers as markers.

## Invariants and spec

### Frame

- Non-modal and per window: the frame is drawn in `ReviewView`'s body next to the diff, which
  keeps taking input. Order left to right is diff, panel, tree when the tree is on the right;
  with the tree on the left the panel is last. Open state is not persisted, the tree's visibility
  is not either; the width is saved to `agent.panel_width` 400 ms after the last move by a
  detached task keyed on a static generation, so closing the window right after a drag still
  saves it.
- The slide copies the tree panel's: the content keeps its full width inside an
  `overflow_hidden` box and a closing frame stays drawn until `SLIDE` ends, covered so it
  takes no clicks; the frame exists only after a toggle, so it always animates. The frame's
  left border lives on the inner `overflow_hidden` box so the 6 px resize handle (2 px centered
  `drag_border` hover line) paints over both adjacent borders cleanly. The drag listener
  sits on the frame itself, so the new width is the frame's right edge minus the pointer,
  whatever else shares the row.
- `ReviewView` observes the entity and re-renders on every `cx.notify()` of the panel; the panel
  forwards `AgentEvent::OpenSettings` and `ReviewView` re-emits it as `ReviewEvent::OpenAssistantSettings`,
  which opens the settings window on its Assistant page.
- The API profile has no CLI: its lookup is found at once, and the launch carries
  `Launch.api` with the settings' key and the conversation store `assistant-api/` in the data
  folder (`agent::api` keeps one JSON file per session there and prunes old ones); a changed key
  counts as a changed launch.
- The CLI lookup resolves the active profile's command with `agent::process::Invocation`, the
  same lookup a launch uses, on `net_runtime::unblock` (the first call captures the login
  shell's environment and may take seconds). A path with a separator counts as found only when
  the file exists. It runs when the panel opens and when the active profile, its command or its
  model changes, never in `render`; a result of an older run is dropped by `lookup_generation`.
  A launch that reports "not found" sets the lookup to missing as well, so a panel that was
  never opened learns it.
- `render` only reads fields: the labels (`profile_name`, `missing_hint`, `model_label`,
  `model_tooltip`, `effort_label`, `effort_choices`) are rebuilt when settings or `ModelCache`
  change, since a language change arrives as a settings change too. Rows are built by
  `render_row` for the visible items only; nothing is collected per frame.
- Inline selectors: the title's profile name is a compact dropdown (`Anchor::TopLeft`, capped at
  11 rem inside a flex spacer so it never stretches across the header) listing all
  profiles plus `Settings…`; the composer footer holds a searchable `Picker` (`Anchor::BottomLeft`,
  with a Refresh + `Settings…` footer) for the active profile's model and a conditional effort
  dropdown (`Anchor::BottomLeft`, shown only when `ModelCache::resolve_effort` yields a non-empty
  `EffortSupport::Known`; for OpenAI API `"Don't send"` is first and the default so servers that
  reject `reasoning_effort` never receive it). All three write directly to `settings.json`
  (`agent.active`, `agent.models`, `agent.efforts`) and are disabled while a turn is busy. The
  panel never spawns a CLI on open just to list models: the catalog loads lazily when the model
  picker is opened without a cached list or on Refresh, persists in `ModelCache`, and updates
  passively whenever a live session emits `Event::EffortOptions`.
- `enabled` turned off closes the panel (animated) and `open` refuses to open it; the header
  button is built from `settings.agent.enabled` in `ReviewView`. Turning it off does not end a
  running session, and with it off nothing starts one by itself.
- `ToggleAgent` follows the other review actions: it propagates while an input has focus.

### Review and conversation

- `ReviewView::sync_agent` calls `set_review` with a `ReviewContext` after an install, a
  discussions load, a viewed-marks change and a hidden-files change. A review is identified by
  `(repo root, key)`: `mr:<forge>:<project>:<number>`, `branches:<target>..<source>`, `worktree`
  (or `worktree:<path>` for a linked worktree).
  A new identity ends the process (a running turn keeps its partial text), clears the list and
  the window's session binding, reads the stored session pointer for the active profile and only
  then decides about the overview. The same identity
  only replaces the context; a changed `head` re-evaluates the overview, an unchanged one does
  nothing, so an install with the same content (the `unchanged` fast path, a refresh) costs
  nothing here. A single-commit view yields no context, so the last whole-review context stays.
- `head` is the id the messages are tagged with: the head sha for a merge request and a
  branch comparison; for local changes `local:` plus an FNV-1a 64 hash over every file's path and
  blob-pair fingerprint, in file order, so it changes whenever the patch does.
- The `Brief` is rebuilt in full on every sync from plain inputs (`BriefInputs`); threads are
  ordered unresolved-first (a stable sort) because `brief::render_threads` drops later threads
  when the size limit is reached. `disk_matches_head` is filled when a prompt is built, never in
  the context.
- The message list is a `MessageScroller` (gpui's virtualized `list` with tail following, a
  scrollbar and a jump-to-latest button). Its row count is `messages + progress row`; `rows`
  mirrors it and `sync_rows`, `push_message` and `remove_message` are the only code that changes
  it, so an index never refers to a row the list does not have. A streaming message and a
  re-parsed one are remeasured (`remeasure_items`): the markdown view parses in the background and
  its height changes after the row was measured, which `observe` on each message's
  `TextViewState` catches (`row_changed`).
- Each message owns an `Entity<TextViewState>`, created when its row is first drawn (a long
  history costs nothing until the panel is opened, and a closed panel creates none). Streaming
  appends with `push_str` and the view fades the new words in. Assistant, user and notice rows are
  different: notices are plain muted text, user messages sit in a tinted box under a "You" label.
- The window's messages are held in memory: messages and notices are never written to
  `nitpick.db` or read from it, and are dropped when the window closes or the review changes.
  The review's last overview is stored, but by `ReviewView` (`review/overview.rs`); the panel
  only reports it (`AgentEvent::OverviewWritten`) and draws what `ReviewContext` brings
  (`stored`: head and text; `card`: the laid-out summary).
  Text that is only whitespace is dropped and its row removed when its turn ends (completed,
  interrupted, failed or the process died). A stopped turn keeps its partial text and gets a
  notice. What survives is the harness's own session, which a stored pointer can continue and
  whose history the panel reads back (Restore, below).
- A window with no messages but a free stored session id for the active profile (after a
  restart, or on returning to the review) is resumable: no automatic overview starts
  (`load_action` with `resumable`), since it would spend a full overview on every app start.
  While it stays resumable (the panel is closed, the harness gave no history, or the restore
  was stopped) it shows "continue the earlier conversation" instead of the overview invitation,
  the input stays enabled, and "Request an overview" runs as a turn of that session.

### Restore

- `maybe_restore` runs when the panel is open, the window is resumable and has no messages, no
  process is live and none is starting: from `open`, from `install_stored` (the stored pointer
  arrived while the panel was open) and after a settings change. It is `launch` without a
  request: the same work directory, adoption and claim as a dispatch (so a second window on the
  review starts its own thread), `Launch.history` set, and no prompt. `dispatch` never asks for
  history: a window that has messages never reloads them. A closed panel starts nothing.
- The phase is `Starting` with `restoring` set; the progress row says "Loading the earlier
  conversation…" and sending waits, as for any start. `Event::History` arrives before
  `Event::Session`; it is applied only while restoring and with no messages, and ends the
  restore. A `Session` with no `History` before it (DeepSeek, which cannot load) ends it too,
  with nothing shown, so the window stays resumable.
- `logic::restored` turns entries into rows: a user entry is decoded with
  `agent::shown::shown` (the inverse of what `compose` and `with_updated_instructions` send), a
  chat becomes the user's message as shown when it was sent (a selection becomes the question
  and its link), an overview or update request shows nothing and makes the next answer
  `Kind::Overview`; such an answer that parses as an overview becomes a marker row ("Overview:
  N blocks", `Restored::blocks`), any other stays Markdown, which is what overviews written
  before the format look like; a `[nitpick:review]` request shows nothing, its `@ok` reply is
  skipped, and a revised overview reply updates the preceding overview marker row in place. The card never comes from history, only from the stored
  overview. A row's `head` is the head named by the latest brief so far (a non-local
  review's `Head commit`), else the bound session's `brief_head`, else the review's head, so the
  overview state and its banner work on restored rows. Rows are inserted in one splice.
- After a restore `evaluate` runs: an overview written for an older head shows the banner and,
  with auto on for a non-local review, runs the update, as a head change in an open window
  does. A restored conversation without an overview pins `auto_attempted` to the head, so
  opening the panel never starts an overview by itself.
- Failures: a lost session (`SessionLost` with no turn) clears the stored id quietly and goes
  back to the overview invitation, with no banner; a stored id another window took meanwhile
  ends the restore before anything starts (`restore_unavailable`); any other failure, or the
  process exiting, shows the usual banner. Stop, a review change and a settings change end a
  restore and leave the window resumable (Stop also ends a process that already started, so
  reopening the panel restores again; the claim stays with the window), and a settings change
  restores again under the new settings.

### Session

- Lazy: nothing starts until a prompt must be sent or an open panel restores an earlier
  conversation (Restore). `evaluate` starts the overview right after
  the conversation loads when `agent.auto_overview` and `agent.enabled` are on, even with the
  panel closed; otherwise the first button press or message does. `launch` is the only way in
  (`dispatch` with a request, `maybe_restore` without one): it resolves the work directory on the background executor (`context::resolve_workdir`), picks
  the session to resume (below), calls `Session::start` on
  `net_runtime::unblock` (the first call waits for the login-shell snapshot), and comes back to
  `dispatched`, which discards a result whose `operation` is no longer current (a stop, a review
  change or a settings change in between). `dispatched` starts a session itself
  (one more `launch`, which then has none to lose) when the request found a live session at
  dispatch time and that session ended while the work directory was being resolved. A chat message on a live session whose brief was
  delivered skips all of that and goes out at once.
- Work directory: local changes use the repository root. Branches and merge requests use the
  source branch's own checkout (`checkout_of`), else the root. `disk_matches_head` is whether
  that directory's `HEAD` equals the reviewed head, recomputed for every prompt that carries a
  brief against the live session's directory; it only reads (`git worktree list`, `rev-parse`).
  Local changes always count as matching.
- The brief goes with a prompt until it counts as delivered, and always with an overview or
  update. It is delivered when a turn that carried it ends `Completed` or `Interrupted`
  (`logic::brief_delivered`); a failed turn leaves it pending, so the next request carries it
  again even on the same live session. A resumed session counts as having it only when the
  stored `brief_delivered` flag of that session id says so and the head the brief was sent
  for (`brief_head`) is still the review's (`logic::resumed_brief`): the flag is set when a
  turn that carried the brief was answered, reset with a new id, deleted with the row; a stored
  id alone proves nothing, since harnesses report the id before any prompt, and the window may
  have no messages to judge by. When the head moved, the brief is due again and the first
  message carries it with a note that the review moved from the old head to the new one
  (`prompt::head_moved`), so the agent does not answer about the old state. A brief carried
  later by an update stores its head too. The flag is per profile because the row is. Once delivered, chat
  messages get the "new and changed comments" prefix for threads whose fingerprint differs from
  the ones in the last answered turn (`seen`, updated with the delivery, so a failed turn does
  not mark its threads as seen). `seen` is not persisted, so the first message after the app was
  restarted resends all threads once.
- One conversation, one session: the overview, an update and every later question are turns of
  the same harness session. A chat on a live process whose brief was delivered goes out at once
  (`logic::goes_out_at_once`); if the process is gone, the next request resumes the same session
  id. A window uses the id it is bound to (`Bound`, held in memory) and reads the stored
  pointer only when it has none.
- Session claims: a session id is used by at most one window at a time. A window holds a
  `claims::Claim` for the id it is bound to, taken when it adopts the stored id
  (`logic::adopt`, inside the dispatch task) or when `Event::Session` reports a new id, and
  released when the binding ends: another review, "Reset conversation", a lost session, another
  profile, or the window closing. An adopted claim is handed to the panel (`Bound`) before the
  process starts (`logic::hand_over`, only while that dispatch is still current), so a start
  cancelled by Stop or a settings change leaves the id with the window and the next request
  resumes it instead of starting a second session over the stored row. A claim survives the
  process: a session that ended or was restarted for new settings is resumed by the window that
  owns it, and no other window can pick its id up from the stored row in the meantime. `Claim`
  is reference counted and the live process holds a clone, moved into the retire task, so the
  id is released only after the process has finished shutting down. A window that would adopt
  an id another window holds starts a new session instead. The stored row is last-writer-wins
  (`set_agent_session`), and a window that loses its session clears the row only if it still
  names that id.
- The system prompt is not always applied on resume (Claude Code keeps the one the session was
  created with and ignores a new `--append-system-prompt-file`; ACP agents without
  `systemPrompt`, and possibly Pi, never take instructions on resume). So the stored row
  carries the fingerprint of the instructions the session last received
  (`prompt::instructions_fingerprint`); when a resumed session's fingerprint differs from the
  text built for this launch (the user's text, the language or the disk rule changed), the
  full text goes in front of the first message as an "instructions were updated" block
  (`prompt::updated_instructions`) and the fingerprint is stored once that turn is answered; a
  failed or cancelled turn leaves it due for the next message.
- Overview decision (`logic::load_action` over `overview_state(stored, window, head)`): the
  stored overview decides first (a just-written one, `written`, its head and text, stands for it
  until the context brings it, so an update evaluated right after the turn carries that text as
  the previous one), the window's latest overview message only when nothing is stored. No overview and
  auto on → overview (not when the window is resumable); one for the current head → nothing,
  even in a window that is not resumable, so reopening the app never spends an overview; for
  another head → the banner with "Update the overview", and with auto on and a non-local review
  the update, once per head, not while the window is resumable (the restore goes first, and its
  end evaluates again, so the earlier conversation is shown before the update) (its task carries the old and the new head and the previous text:
  the stored one, else the window's latest parsed overview). A changed stored overview
  re-evaluates like a changed head. Local changes are reloaded on every window activation, so their
  overview is only ever updated by the button. An action runs at most once per head
  (`auto_attempted`), and a head change during a turn is evaluated when the turn ends (`stale`).
- Events come through `flume::Receiver::recv_async` in a task owned by `Live`. After a text or
  thinking event the pump waits one frame (16 ms), drains the channel and merges adjacent text
  and thinking events (`logic::coalesce`), so the UI is updated at most once per frame during a
  burst. Every batch is checked against `generation`, which changes whenever a session is
  retired; a batch of a superseded session is dropped and its pump ends. Dropping `Live`
  cancels the pump.
- Event handling: `Session` binds the window to the id (claim, then the stored pointer per
  profile); `EffortOptions` updates `ModelCache::put_live_effort` so the panel's and settings
  screen's effort controls stay current; `Text` creates or extends the turn's
  assistant message; `ToolStarted` / `ToolFinished` / `Thinking` / `Notice` only change the
  progress row; `TurnFinished` ends the turn; `Exited` is last and retires the
  session. A turn that ends in `SessionLost` clears the binding and the stored id, retires the session, adds a
  notice and sends the same request again once (`Turn::retried`); the old session's `Exited` is
  never seen because the generation moved; a `SessionLost` with no turn running (a failed
  setup after a cancel) only clears the id and shows the failure, with no notice and no re-send.
  A turn that ends `Cancelled` (the prompt never reached the harness) shows nothing
  new and the phase returns to `Idle`: the user's question stays in the list, no stopped notice
  is added (nothing was answered, so "partial" would be false), the brief and the comments stay
  pending (`logic::answered` is false), and a cancelled overview or update pins `auto_attempted`
  to the turn's head, so with `auto_overview` on it does not restart until the head, the
  settings or an explicit request change; a Stop while the session is still starting goes
  through the same `auto_attempted_after` with the request that was starting, and then evaluates
  a head change seen meanwhile, so both stop paths end alike: a stopped overview or update is
  not retried for its head, a stopped question pins nothing, and a newer head is still handled. A cancelled question's attachments are already cleared at
  send, so a marker must be asked for again; the link stays in the message.
  Any other failure becomes `Phase::Failed` with a localized text; an `Exited` during a turn becomes a failure too and leaves the panel ready for
  a new session that resumes the window's session id.
- While a turn runs the send button is a stop button (`Session::interrupt`; while still starting
  it cancels the start) and Enter sends nothing: the input stays editable for a draft and a line
  under it says why. Enter sends, Shift+Enter inserts a newline (`submit_on_enter` on the
  textarea; the `PressEnter` of a Shift+Enter is ignored).
- A changed profile, command, model, effective effort or the user's instructions (compared
  trimmed, `logic::Launching`) ends the process and the next session uses the new settings; the
  conversation stays. If a turn is busy when a launch-affecting setting changes (for example from
  Settings or another window), `apply_settings` sets `settings_pending` instead of interrupting
  the active turn or swapping `profile`/`model` mid-flight, and applies the pending change as
  soon as the turn, restore, review switch or reset ends (`apply_pending_settings`). Session ids
  stay per profile: another profile ends the window's binding (and its claim), the same profile
  with another command, model, effort or instructions resumes its session, which gets changed
  instructions through the update block above. A notice is added only when something ran under
  the previous settings (a live or starting session, or a dispatch since the last change) and the
  conversation is not empty, and never right after another settings notice
  (`logic::settings_notice`), so saving a half-typed command several times leaves at most one;
  when only the model or effort changes while the previous settings notice is still the last
  message, that notice is updated in place (`replace_notice`) so picking a model then an effort
  reads as one compact line ("Model: … · High. Applies from the next message."). A change also
  makes the review's automatic overview eligible again at the next evaluation, without starting
  anything by itself.
- Closing the window, a review change and "Reset conversation" end the session too (and release
  the window's claim). Ending is `retire`: `Session::shutdown`, then the session's scratch folder is removed; `Live`
  retires on drop, and a started session is held in a `logic::Guard` from the moment it exists
  on the blocking thread, so a start whose dispatch was cancelled while `Session::start` ran is
  retired when the result is dropped, wherever that happens. The scratch folders of a killed
  app are swept at the next start when older than a day. A failed or refused start removes its
  own folder in the `agent` crate.
- With `auto_overview` on and a missing CLI, a review makes one start attempt per head and
  window (`auto_attempted`); a "not found" sets the lookup to missing, which blocks further
  automatic attempts until the settings change or the panel is opened (which re-checks).
- Title `RotateCcw` popover (shown while not busy when either an overview card can be rebuilt
  or a conversation can be reset) offers up to two sections separated by a divider: "Rebuild the
  overview" (re-reads the diff via a fresh `Request::Overview`, leaving the conversation intact)
  and "Reset conversation" (clears the window's messages and binding, leaving the overview card
  intact, and deletes every profile's stored session id for the review, except an id another
  window holds (`logic::clearable` with the window's owner: its own claim, still held while the
  old process retires, does not count), so that window's thread stays continuable after a restart;
  it does not start an overview by itself; it is also the way out of `ContextTooLong`).
- `agent::process::prewarm()`, the pruning of stale stored session ids (`prune_agent`, once at
  startup like the avatar cache's) and the scratch sweep run from `init`, called from `main`.

### Overview turns and the card

- An overview or update request carries the threshold: `logic::no_blocks` counts the `+`/`-`
  of the brief's files that are neither hidden nor wholly deleted, and
  under `review_core::overview::fits_one_block` the request is sent with `no-blocks`. Non-local
  updates also compute `context::update_delta` off the UI thread (`old_head..head`, filtered to
  the review's files and the previous overview's file links so rebase noise from the target branch is
  dropped). The turn remembers `no_blocks` (`Turn::no_blocks`).
- While an overview turn streams, its assistant message is a marker row ("Writing the
  overview…") and every text batch re-parses the message (`complete` false) into `draft`,
  which the card shows without sizes. When a multi-block (`!no_blocks`) overview or update turn
  completes with a parsed overview and the review's head has not moved, the panel runs one
  mandatory self-review turn (`Request::Review`, `[nitpick:review]`) on the same live session
  with `overview::audit` over `ReviewContext::overview_files`: the marker row switches to
  "Checking the overview…", the card keeps Turn 1's draft unless Turn 2 streams a revised
  overview, and Turn 2's text stays in `Turn::review_text` without adding a second chat row.
  When Turn 2 ends (`logic::resolve_review`), `@ok`, a stop, an exit or a failure keeps and
  commits Turn 1's valid overview (`SessionLost` during Turn 2 never retries in a fresh session),
  while a completed valid revision replaces it; the one marker row updates to "Overview: N
  blocks" and emits `OverviewWritten { head, text, blocks }`. A `no_blocks` overview or a turn
  whose head moved commits directly after Turn 1 (`blocks`: not `no_blocks` and two careful or
  skim blocks, `logic::written_blocks` with the panel's format); an unparseable answer falls
  back to Markdown, and an interrupted, failed or dropped Turn 1 keeps its parse as the draft
  without emitting `OverviewWritten`. Several overviews in one conversation and a restored
  history therefore never duplicate the card or marker row.
- The card (`card.rs`) sits above the conversation, outside the `MessageScroller`, at most half
  the panel high with its own scroll; with no messages it fills the panel instead of the
  empty-state invitation (the resume hint and a failure go under it). It shows the running
  turn's draft, else the stored summary, else a leftover draft; a draft stays until the stored
  overview it became is laid out, so the card does not blink empty in between. `CardView` is
  built when the context, the draft or the settings change, never in `render`; the opened
  reasons and full texts are keyed by row and forgotten when the stored overview changes or an
  overview turn starts. The gist (200
  characters, a click shows the rest; Markdown unless the card is folded to its one line) and the
  reasons are rendered as Markdown, as the model writes code spans in them. A chevron that folds the card to the gist, block rows
  (left disclosure chevron matching the tree, the number in a small badge, the title wrapped to at
  most two lines, under it the impact chips
  (`impact_chip`: the label's tag in its color, from the panel's `ImpactStyles`), the file count and the block's `+`/`−`,
  viewed progress or a check, and a hover `ArrowUpRight` button on the right to open the group; no
  tooltip on card rows to avoid duplicating the inline disclosure; a glance block's title is muted),
  clicking the row toggles its inline depth, reason (300 characters, a click shows the rest) and
  impact evidence (140 characters), "Deleted files" and "Everything else" with their file counts and progress,
  the whole change's impacts under the gist (an overview without blocks writes them there),
  and the hidden-file candidates folded under their count: path, evidence,
  pattern, and "Hide N files in this repository"
  (`add_hide_pattern(HideScope::Repository)`), "Hidden" once the path is hidden, or a muted row
  when `check_hidden` refuses it. Nothing from the model is applied without that click. A stored
  overview without blocks shows the gist, its impacts and the modules only. Clicking a stored block
  row's hover `ArrowUpRight` button emits `AgentEvent::OpenBlock`; "Rebuild the overview" in the title's `RotateCcw`
  popover (and in the Groups tree header) sends a
  fresh `Request::Overview` whenever a request can be sent, and is the way to get a module
  turned on after the overview was written. "Reset conversation" and another profile leave the
  stored overview and its card alone.
- The overview format (`AgentSettings::overview_format`: the enabled modules and labels with
  the custom labels' ids and hints; `prompted`, so a dormant id typed into an unfinished row
  does not count) is part of `Launching`: a toggle or a saved hint edit ends
  the process like a changed model, and the next session's instructions differ. A label's tag
  or color is not: it only rebuilds the card.

### Links

- `guard_links` is the one place where model-written markdown gets its link handling:
  `agent_markdown` (messages), the card's gist and reasons, and `impact_evidence` go through it.
  gpui-base hands the link target to `TextView::on_link_click` exactly as written (the parser
  keeps `diff:` destinations and percent escapes untouched), and without a handler it would call
  `App::open_url` for any scheme, so the handler is always set. `diff:` links are dispatched as
  `OpenDiffLink { url }` with `window.dispatch_action` (the callback must be `Send + Sync`, and
  the action is dispatched on the focused element and travels up to `ReviewView`'s root element,
  which is why the handler does not check for a focused input: a click is not typing). The `link` hook draws every link that is neither `diff:` nor
  http, https or mailto as plain, unclickable text; the check is a prefix test, since the hook
  runs on every draw. Only a plain left click follows a `diff:` link; a middle click still opens
  web links.
- A `diff:` URL is model output, so it can only select a file of the open review and scroll:
  `diff_link::parse` rejects anything that is not the grammar, the path is looked up among the
  review's files and never touched on disk, and nothing is handed to the OS opener.
- `plan_link` is the whole decision of a click: file found (current path, then `old_path`, the
  current name winning over another file's old name) or not in the review; the scroll target is
  the first line of the range that the file's shown line map has, on the side the link names
  (`L` links scroll the old side); no such line keeps the view on the file. `ReviewView` applies
  it: see `review/doc.md` for the single-commit view and a partial view.

### Question about a selection

- `AskAgent` opens the panel, puts the marker (`[path R10-12](diff:…)`, the very link
  `prompt::selection_link` writes) into the input and focuses it. It is reached by the key
  and by "Ask the assistant" in the context menu of the diff area (shown only while
  `agent.enabled`; the diff had no context menu before, and the file name's menu is another
  one). With no selection it only opens the panel and focuses the input.
- The selection is captured when the menu opens, not when the item is clicked
  (`ReviewView::capture_selection`: the gutter range, the selected text, the hovered line, the
  shown file). Clicking a menu item is a left press in the window, and the window's text
  selection layer clears the selection on every left press that is not on a region marked to
  keep it, so by the time the click handler ran, the selected text was already empty. That
  emptiness was the cause of "Ask the assistant" inserting nothing after a mouse selection;
  the key has no click and was never affected.
- Where the selection comes from: a gutter (line number) gesture gives a line range directly
  (`DiffState::selected_lines`). An ordinary mouse text selection clears that range and the
  diff exposes only its text (`selected_text`), so file, side and lines are found by locating
  that text in the file's patch section (`patch_sides` splits it into an old and a new side with
  line numbers, `locate_selection` finds the text as a substring across line breaks, counting
  lines once as it scans). The search runs on the background executor over a copy of the
  section and its result is applied only if no newer ask was made (`ask_generation`). The file
  is the hovered line's, else the shown one. `plan_ask` is the whole decision: no selected text
  only opens the panel; a single-commit view refuses with a notification (its line numbers are
  another version's); a text that is not
  found in the patch still asks, with a link to the file alone (`diff:path`, which a click
  follows by opening the file) and the selected text in the question exactly as for a located
  one. Every branch logs its reason at debug level ("ask the assistant: ..."). Several matches
  (a repeated `}`) are resolved by the hovered line captured with the selection: same side
  first, then the nearest line; with no hover the first match wins, new side before old.
  Limits: the text is matched, not the pointer, so a repeated text can link another
  occurrence (the agent still gets the selected text in full); a selection that crosses from
  one side to the other in the unified view has no text from the diff, so only the panel
  opens. The input is focused after the menu has closed (the menu restores the previous focus
  when it dismisses).
- `ask` closes an open sheet first, and only when one is open, since closing also clears the
  window's text selection, a diff selection included (the comments sheet's Ask, the key while
  a sheet is open):
  a sheet covers the panel, and its close button dispatches `Cancel` from the focused element,
  so it must not stay open with the focus in the assistant's input behind it. Closing restores
  the sheet's previous focus synchronously, before `ask` focuses the input.
- Attachments (`pending`, a list of `Pending`: a selection with its path, optional side and
  range and text clipped to 20 000 characters, or a thread) live in the panel until the next
  send; one question may carry several (two threads to compare, a thread and the code it is
  about). "Reset conversation" and another review keep them: each is self-contained, and a
  marker left in the input without its attachment would go out as readable text. `attach`
  adds one: asking again for the same source (a thread by id, a selection by path, range and
  text) takes the newer content and adds no marker, or puts the old one back when the user
  deleted it; a marker equal to another attachment's (two general threads of one author, two
  different texts on one range) gets a number inside its label, `[comment @ann #2]`
  (`numbered`, before the first unescaped `]`, in both forms), so every attachment is found by
  its own text. At send time `compose_question` reads the typed text once from left to right,
  taking the longest marker that starts at each position (so a marker that equals another
  one's agent form or sits inside a longer one is never replaced twice): `shown` is the text
  as typed (markers render in the conversation), and the prompt keeps each marker where it was
  typed, in the agent's form (paths and names percent-encoded), followed by one block per
  attachment in the order of first appearance, headed by that same marker
  (`prompt::question_with`), so "do [A] and [B] agree?" stays readable for the agent. An
  attachment whose marker was deleted or edited sends nothing; with none left the message goes
  out as typed.
- A selection that spans both sides of a unified view cannot be one `diff:` range, so the link
  covers the line the selection ended on, like adding a comment does; the agent still gets the
  whole selected text. The selection is not linked in the single-commit view, whose line numbers
  are another version's; the panel just opens then. A partial view (a block's part, "Since last
  view") keeps the review's line numbers, so its selections link as usual.
- A disabled assistant (`agent.enabled` off) makes `AskAgent` do nothing.

### Question about a comment thread

- "Ask" (sparkles icon) on an expanded discussion card, in the diff and in the comments panel,
  shown only while `agent.enabled`, calls `ReviewView::ask_about_thread` (nothing until the
  review is loaded): the whole
  thread (`PendingComment`: id, resolved, the position from `thread_position` as the brief has
  it, every note's name, username, `created_at` and body) goes to `AgentPanel::ask` as the
  pending attachment and its short marker goes into the input, exactly as a selection's does.
  It bumps `ask_generation` like any ask, so a selection search still running cannot drop
  in after it. Threads and selections share the attachment list above. The single-commit
  view does not refuse it, since a thread's position is the forge's, not a line number of the
  shown version.

### The user's instructions

- `agent.instructions` (settings) is appended by `agent::prompt::instructions` after the
  built-in text under "Additional instructions from the user (the rules above still apply)",
  for every profile; trimmed, cut at `MAX_USER_INSTRUCTIONS` (20 000 characters), nothing added
  when blank. It is the user's own text and is not fenced as untrusted. It cannot turn off the
  read-only setup: that is enforced by the launch flags and the sandbox of each driver, not by
  the prompt, which a user text can only repeat or contradict.
- It is part of `Launching`, so a change ends the running session like a changed model; delivery
  on a resumed session is described under Session.

## Seams

- `AgentPanel::send_chat(shown, prompt, cx)` is the programmatic submit: `shown` is what the
  conversation gets, `prompt` what the agent gets (before the brief or comments
  prefix). The input is the `input: Entity<TextareaState>` field.
- `Message` keeps `text` (the markdown source) for every message.
- `ReviewContext::brief.files` lists the review's files.

## Decisions

- The panel is a non-modal frame like the file tree, not a sheet like the comments, so a link
  can move the diff while the panel stays open.
- Open state is per window and never saved; only the width is a setting.
- The overview button stays visible but disabled until a session can start, rather than being
  absent: the empty state would otherwise invite something with no way to do it.
- Default key for `ToggleAgent` is ⌘/Ctrl-Shift-A (free, "assistant"). `AskAgent` is
  ⌘/Ctrl-Shift-K, both avoiding bracket keys, which sit on letters in the Russian layout. Both
  propagate while an input has focus, like the other review actions; `OpenDiffLink` is a click
  and is not in `COMMANDS` or bindable.
- The owner removed the walk through an overview's links (a counter with previous and next
  buttons and two keys): the links in the text are the navigation, and a click on one is all
  that follows a `diff:` link.
- A `diff:` click follows the link even when the model's numbers are wrong: a line that is not
  in the patch leaves the view on the file instead of reporting an error.
- A message typed during a running turn is not queued: sending is disabled and the panel says so.
  A queue would need a second, invisible turn state that could not be stopped or reordered.
- The list uses `MessageScroller` (top alignment, tail following) instead of a bare `list` with
  bottom alignment: it is gpui-component's own chat widget with the follow-the-tail and
  scrolled-away behaviour already decided.
- The context is pushed by `ReviewView` instead of pulled by the panel; see `review/doc.md`.
- A stopped turn keeps its partial text and a notice says so, rather than marking the text
  itself, so the answer is only what the agent wrote.
- The request for an overview or an update has no user message in the conversation (its text is
  the whole brief); the answer is a marker row, the overview itself is the card.
- One card per panel, pinned above the conversation, shows the review's stored overview; the
  conversation keeps one marker row per overview turn. There is no step-by-step walk through
  the overview.
- Profile notices are messages of the window and failures are shown as a banner; a failure is
  not kept, since it describes the moment and the next action replaces it.
- A conversation belongs to its window and to the harness, not to nitpick's database: each
  window has an independent thread and threads never intersect. Nitpick stores only the id
  (and two flags) to continue a harness session from, and the review's last overview as an
  artifact of the review. The earlier conversation a window shows
  after a restart is read back from the harness's own session (`Launch.history`); nitpick keeps
  no copy of it.
- The restore starts the harness when the panel opens, not when the review opens: no process
  is spawned for a window whose panel stays closed.
- An earlier conversation is resumed on the first message, not at startup: an automatic
  overview would spend a full overview on every app start.
- Changed instructions on a resumed session travel as a message block, for every harness,
  rather than relying on each driver's handling of its system-prompt flag on resume.
