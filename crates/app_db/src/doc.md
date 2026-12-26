# app_db

The app's SQLite database (`nitpick.db` in the data folder) and the only crate that touches
it: viewed marks per repository, the review assistant's resumable session ids, the last
overview of each review, the notes on local reviews, and the avatar cache. One thread owns the connection; every call queues a job on it and returns a
future for the answer, so callers on any thread never block and jobs run in the order they
were called. GPUI-free.

Not here: settings and the recent list (JSON, `nitpick`'s `settings_store.rs` /
`recent.rs`), the in-memory viewed map (`review_core::ViewedStore`), when marks are loaded or
written (`nitpick` `review/viewed.rs`), the assistant's conversation logic
(`nitpick` `review/agent/`; the conversation itself is never stored here), parsing an overview
(`review_core::overview`), fetching avatars (`avatar_cache`).

## Files

- `lib.rs` — `Db` (`open`, `open_in_memory`; `load_viewed`, `set_viewed`, `agent_session`,
  `set_agent_session`, `update_agent_session`, `clear_agent_session`, `prune_agent`,
  `put_overview`, `overview`, `prune_overviews`, `add_note`, `notes`, `edit_note`,
  `delete_notes`, `avatar`, `put_avatar`, `prune_avatars`,
  `barrier`), `ViewedMark`, `AgentSession`, `StoredOverview`, `Note`, `StoredNote`, `Error`, the
  migrations.
- `tests.rs` — marks per repository, call order, expiry, avatars, reopening, a newer schema,
  two openers creating the file at once, the upgrade from schema 1 and from schema 2 (messages
  dropped, sessions kept), session replacement, updates naming the session, key-scoped and
  id-scoped clears, assistant pruning, the upgrade from schema 4 (overviews added, marks and
  sessions kept), one overview per review, overview pruning, deleting every overview
  leaving the marks, notes per review, note ids, and the upgrade from schema 5.

## Spec

- A call sends its job when it is made, not when its future is first polled: the order of
  calls is the order of execution, so a mark followed by an unmark always ends unmarked
  even if nobody awaits the first. `barrier` resolves once every earlier job ran; the app
  awaits it at quit.
- The thread lives while any `Db` clone does; a dropped clone does not stop it. A job that
  panics is caught and logged, so one bad job never stops the queue.
- WAL, `synchronous = NORMAL` (no fsync per commit), a 5 s busy timeout so a second app
  process waits instead of failing; the timeout is set before switching to WAL, and the
  switch is retried while busy (it doesn't use the busy handler), so two processes creating
  the file at once both open it. A multi-mark write is one transaction.
- Schema: `MIGRATIONS[i]` takes `user_version` from `i` to `i + 1`, each in an immediate
  transaction that re-reads the version inside it, so a racing process never applies a step
  twice;
  a database newer than the binary is refused (`TooNew`) and the app falls back to an
  in-memory one for the session. Change the schema only by appending a migration.
- `viewed` (repo, path, fingerprint → viewed_at): a fingerprint is a blob pair (`old..new`,
  a whole file) or `run:<key>` (one run of changed lines, `review_core::run_fingerprint`); the
  table does not tell them apart. `load_viewed` first deletes that
  repository's marks older than `VIEWED_RETENTION_SECS` (180 days). `avatars` (url → png,
  fetched_at): `prune_avatars` drops entries older than `AVATAR_RETENTION_SECS` (90 days).
- `agent_sessions` (repo, review, agent → session_id, updated_at, brief_delivered,
  brief_head, instructions): the pointer to one resumable harness session per review and agent profile,
  and nothing of its text; the harness keeps the conversation. `review` is the caller's key
  for the review. `brief_delivered` says the harness already holds the review brief (set when
  a turn that carried it was answered) and `brief_head` the review head that brief was for (empty
  for a row written before the column existed, which counts as not matching), `instructions` is
  the fingerprint of the instructions the session last received; both belong to the session id, so `set_agent_session` (a new id,
  last writer wins) resets them and `update_agent_session` changes them only while the stored
  id is the one named. `clear_agent_session` deletes exactly one key's row, and only when the
  stored id equals `only` if one is given, so a window that lost its session never deletes the
  pointer another window wrote since. `prune_agent` deletes sessions by `updated_at` older
  than `AGENT_RETENTION_SECS` (180 days); unlike `load_viewed` it is global and the caller
  runs it once at startup, as it does `prune_avatars`.
- `overviews` (repo, review → head, created_at, blocks, text): the last overview of a review,
  replaced by `put_overview` (upsert, one row per review; nothing reads older ones). `review` is
  the same key as `agent_sessions`'. `text` is the model's answer as written, parsed when it is
  read, so the grammar can change without a migration; `blocks` is the block-mode decision
  made when it was written, so the mode does not flip at the threshold. It is a layer over
  `viewed` that nothing in `viewed` refers to: deleting every overview loses only the block
  mode. `prune_overviews` drops rows older than `OVERVIEW_RETENTION_SECS` (180 days) by
  `created_at`, once at startup like `prune_agent`.
- `notes` (id, repo, review → path, old_side, line, above, code, below, body): the user's notes on
  a review without a host. `review` is the same key as `overviews`'. `above`, `code` and `below`
  are the anchor (`review_core::NoteAnchor`; neighbours joined with `\n`). Ids are
  `AUTOINCREMENT`, so a window still showing a deleted note never edits a newer one; its `edit_note` writes the
  whole row, so the text saved there brings the note back instead of being lost.

## Decisions

- Data in SQLite, settings in JSON, as in pawse: viewed marks grow with every review, and
  rewriting one JSON per repository on each mark doesn't scale to tens of repositories with
  merge requests of hundreds of files.
- One owning thread instead of a shared connection behind a mutex: writes are serialized by
  construction and the UI never waits on a lock.
- The old `reviews/*.json` files are not imported; marks start empty with this database.
- The assistant's conversation is not stored: a thread belongs to its window and to the
  harness, which keeps its own history (the panel reads it back from there); the database holds
  the id to continue it from and the review's last overview, an artifact of the review rather
  than of a thread.
  The earlier `agent_messages` table is dropped by a migration, its rows are not carried over.
- Notes are never pruned by age: unlike the rest of the database they are the user's own text and
  exist nowhere else.
