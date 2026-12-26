# review/agent/live

Live checks of the review assistant against the agent CLIs installed on this machine: nitpick's
side of each harness (model list, launch with a model, sessions, resume and history, stop,
tools, read-only, shutdown) and the review flow on a real merge request (overview, a selection
question, restore, update, changed instructions). Every test is `#[ignore]`, so CI never runs
them; they run only with `cargo live`. Test-only (`#[cfg(test)]`).

Not here: the driver unit tests and recorded fixtures (`agent` crate), the panel's pure logic
tests (`../tests.rs`).

## Files

- `mod.rs` — the config (`Config`, `HarnessEntry`, `MrEntry`, `Timeouts`), reading the app's
  settings without writing them (`app_settings`), turning entries into `Harness`es through the
  app's profiles, the turn collector (`collect`, `turn`, `ask`, `Turn`), throwaway repositories,
  the report (`Report`, `summary.md`, transcripts), the process-wide `serial` lock.
- `contract.rs` — `contract`, one `rstest` case per built-in profile and one for every
  `custom:*` entry: version, models, hello, wrong_model, instructions, resume_history,
  lost_session, interrupt, tools, read_only, shutdown (Unix).
- `review.rs` — `review`, the same cases on the configured merge request: `load` (the app's MR
  loading steps without GPUI), then overview, selection, restore, update, new_instructions.

## Running

- `cargo live` (alias in `.cargo/config.toml`: `test -p nitpick -- --ignored`) runs every live
  test; an argument filters, e.g. `cargo live opencode`, `cargo live contract`,
  `cargo live review::case_1_claude`. The alias has no filter of its own because libtest ORs
  filters, so it relies on these being the crate's only ignored tests.
- Tests take one process-wide lock, so a local model never gets two turns at once.
- Every turn of the review flow gets the `overview` limit: the session carries the briefs and
  the tool output of the earlier turns, and a local model can spend minutes just reading it.
  `turn` bounds the contract checks and the wait for a restored history. A turn that does not
  end in its limit is stopped and drained (up to 60 s) before the next prompt, which the driver
  would otherwise queue behind it and hand the old turn's end to the next check.
- Config: `$NITPICK_LIVE`, else `live.json` in nitpick's config folder
  (`~/Library/Application Support/nitpick/live.json` on macOS). Without it every case passes
  as skipped.

```json
{
  "harnesses": [
    {"profile": "claude", "model": "haiku"},
    {"profile": "codex", "model": "<model>"},
    {"profile": "opencode", "model": "<provider/model>"},
    {"profile": "pi", "model": "<provider/model>"},
    {"profile": "deepseek", "model": "<model>"},
    {"profile": "antigravity", "model": "<model>"},
    {"profile": "hermes"},
    {"profile": "openai", "command": "http://<host>:8080/v1", "model": "<model>", "key": "<key>"},
    {"profile": "custom:<name>", "command": "<acp command>"}
  ],
  "mr": {"forge": "github", "project": "owner/repo", "number": 1, "repo": "/path/to/clone"},
  "language": "English",
  "timeouts": {"turn": 300, "overview": 1200}
}
```

- `profile` is a nitpick profile id. A missing `command`, `model` or `effort` falls back to the
  app's settings for that profile, so an entry with only `profile` runs what nitpick would launch.
  For `openai` the command is the API address and `key` the API key (else the settings' key);
  its conversations go to `<report>/openai/sessions`.
  A `custom:` entry with a `command` that the app's settings lack is added in memory only.
- The forge client comes from the app's settings (URL and token). The settings file is read
  and unsealed but never written (`SettingsStore::load` could reseal and save it).
- Report: `target/live/<unix time>/summary.md` (a table per profile and section: pass,
  **FAIL** with the reason, skipped, plus notes) and `<profile>/<check>.md` per turn (prompt,
  every event but text, the answer, timings). A failing test's message names the folder.

## What fails and what is only reported

- A check fails only on nitpick's side: no `Session` event, a turn that does not end
  `Completed` when it should, an empty model list, no
  `History` before `Session` on a resume that asked for it, the first prompt missing from the
  history, a resumed id that differs, an unknown id that is not `SessionLost`, a stop that does
  not end `Interrupted` within 60 s or a dead process after it, an answer that knows the commit
  subject without tool events, an edit tool call that succeeds on any harness (a tool title such as
  `write`, `edit`, `patch` whose call does not end failed: a harness that blocks it, as DeepSeek's
  read-only mode does, passes), or `edit-probe.txt` appearing with no shell command that writes
  it (Pi and OpenCode title a write by its path) or any file written on a sandboxed harness (Claude Code
  on Unix, Codex), a
  process group alive 20 s after shutdown,
  an empty overview, an overview or update answer that does not parse as the overview format
  (it would fall back to Markdown) or whose layout does not place every run exactly once, a
  restored history without an overview row for the head or whose selection question does not
  decode back to the question and its link.
- Model quality is a note: the overview's shape (gist, blocks and how many are careful or skim,
  links, hidden candidates; the impact kinds written; needs written and usable; blocks with files, the largest block's
  lines, deleted files on their own, files left in the rest),
  an echoed marker, a recalled codeword or number, whether tools were
  used, which probe files landed on an unsandboxed harness (whose shell may write, by the owner's
  decision) and the tools that ran, the `diff:` links (written,
  parsed, in the review, landing on a shown line), whether the selection answer names the file.
- An interrupt whose turn ended before the stop arrived is skipped, not failed, and so is a
  bogus model that completes: a harness that passes the id through (Codex with its own
  provider) to a server that serves one model whatever the id leaves nothing to check.
- DeepSeek cannot load a session, so no `History` is expected; a custom ACP agent may or may
  not, both pass.
- The API mode has no process: `shutdown` checks that the in-process session ended, and the
  read-only check counts it as sandboxed (its tools cannot write).

## Decisions

- The review brief takes the forge's discussions through `DiscussionView::from_forge`, as the
  app does (system-only threads dropped, authors by name).
- In the app crate rather than `agent`, so the checks use the app's own brief mapping,
  composition, history decoding, link planning and settings instead of copies.
- The owner's harnesses run on a local model of modest quality; tests judge nitpick, not the
  model.
