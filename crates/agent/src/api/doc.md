# agent::api

The assistant without an agent CLI: nitpick itself talks to an OpenAI-compatible Chat Completions
API (OpenAI, OpenRouter, a llama.cpp / vLLM / Ollama server) and runs the model's tool calls
with its own read-only tools. One session is a task on `net_runtime`, not a process; it speaks
the same `Command` / `Event` contract as the drivers and keeps its conversation in a JSON file,
so resume and history work as with a harness. GPUI-free.

Not here: the settings fields and the sealed key (`nitpick`), the instruction text
(`Launch.instructions` comes from the app), the generic session contract (`../doc.md`).

## Files

- `mod.rs` — `start_in` (the session task), `Limits`, `Http` (the client, `chat`, `models`),
  `resolve_key`, `base_url`, `system_text`, the turn loop (`Conversation`, `Inbox`).
- `wire.rs` — the request body, the stream `Decoder` (`Delta`, `Reply`, `Call`), `whole_reply`
  for servers that do not stream, error classification (`classify`, `classify_text`), the model
  list parser.
- `tools.rs` — the tool schemas and `Tools`: `read_file`, `list_dir`, `git`; the git allowlist
  and forbidden options (`check_git`, `git_args`), titles, the output cap.
- `store.rs` — `Stored` (format version, model, messages), `load` / `save` / `prune`, `history`.

## Spec

- `Launch.command` is the base URL up to `/v1` (empty: `DEFAULT_URL`); requests go to
  `<base>/chat/completions` and `<base>/models`. Only `http` and `https` with a host are
  accepted; anything else is a refused session whose one turn fails with the address in the
  message. The key is `Launch.api.key`, else `OPENAI_API_KEY` from the session environment but
  only for `https://api.openai.com` (an OpenAI key must not reach a local or third-party
  server the user pointed the address at), else none (a local server needs none); it is sent as
  a bearer token, only to the base URL's host (`same_host_redirects`). `ApiAccess`'s `Debug` never prints the key.
- HTTP: `http_client::builder` with connect 15 s and a read timeout of 600 s (`Limits.idle`, the
  stall detector: a local model can be silent for minutes while it reads a long context; the
  same bound as the ACP watchdog); a stalled read fails the turn with "The assistant is not
  responding.".
- Request: `{model, messages, tools, stream: true}`. The system message is the launch
  instructions plus `TOOLS_NOTE` (the shared instructions mention a terminal, which this mode
  lacks); it is written once, when the session is created, and kept on resume, as harnesses keep
  theirs. No token limit, temperature or reasoning setting is sent.
- Stream: SSE `data:` lines, `[DONE]` ends it, other lines are skipped; a line may span chunks.
  `delta.content` is `Text`, `delta.reasoning_content` or `delta.reasoning` is `Thinking`,
  `delta.tool_calls` fragments are joined by `index` (an id or name is taken from its first
  fragment, arguments are appended; an object instead of a string is taken whole). A call
  without an id gets `call_<index>`, one without a name is dropped. `reasoning_content` (not
  the other name) is kept and sent back on the assistant message that carries tool calls:
  DeepSeek and Kimi in thinking mode refuse the next request without it, and a server that never
  sends the field never gets it. An `error` object in the
  stream fails the turn. A non-stream JSON answer (`content-type` not `text/event-stream`) is
  read whole the same way.
- Turn: the user message is appended, then up to `Limits.rounds` (100) rounds of request →
  answer; an answer with tool calls appends the assistant message with its `tool_calls`, runs
  each call in order (`ToolStarted` with the tool's title, `ToolFinished`, event ids `tool-<n>`
  unique per session since models repeat call ids) and appends one `tool` message per call;
  an answer without calls ends the turn `Completed`. Text of a later round starts with `\n\n`
  when the turn already had text. Running out of rounds is a `Notice` and `Completed`.
- Failure: an HTTP error or a stream error fails the turn (classified) and drops the turn's
  messages, so a retry is not answered twice. Classification: context-length codes or words are
  `ContextTooLong`, 401 / 403 or a key error `NotLoggedIn`, `model_not_found` or a "model …
  does not exist / not found" message `ModelNotFound`, 429 or quota / rate codes `UsageLimit`,
  the rest `Other`; the message is cut at 400 characters and names the HTTP status.
- Stop: `Interrupt` during a request, the stream or a tool drops that future and ends the turn
  `Interrupted`; streamed text so far is kept as an assistant message (a turn stopped before
  any text or call drops its user message, so two user messages never follow each other, which
  strict chat templates refuse), and every call of an
  answer that did not finish gets a `tool` message saying it was stopped (the API rejects an
  assistant message whose calls have no results). `Interrupt` with no turn cancels the oldest
  queued prompt (`Cancelled`); prompts during a turn are queued; `Shutdown` saves what the turn
  has and returns. Commands are polled while any request, stream read or tool runs.
- Model: `Launch.model`, else the stored one, else the server's list when it holds exactly one
  model (a local server); otherwise every queued prompt fails `ModelNotFound` and the session
  ends.
- Session: a new one gets a UUID v4 and is saved before `Event::Session`; it is saved again
  after every turn, whatever its outcome. A resume loads `<store>/<id>.json`; a missing,
  unreadable or other-version file fails the queued prompts `SessionLost`, so the app drops the
  stored id and starts anew (no `Session`
  event) and the session ends. With `history` the file's conversation is sent as
  `Event::History` first: each user message, then the non-empty text of the assistant messages
  up to the next one joined by a blank line.
- Store: one JSON file per session in `Launch.api.store` (folder created 0700), written through
  a temporary file and a rename; ids are only ASCII letters, digits, `-` and `_` (at most 64), so
  an id is never a path. Files older than 60 days are removed when a session starts.
- Tools, relative to `Launch.cwd`: path checks compare against its canonical form, git runs in
  the folder as given (a Windows verbatim `\\?\` path is never handed to git):
  - `read_file {path, offset?, limit?}`: lines numbered `<n>\t<text>`, 400 by default, at most
    2000, a note with the next offset when more follow; up to 8 MiB is read; a NUL in the first
    8 KiB is a binary file.
  - `list_dir {path?}`: files, then folders with `/`, sorted, at most 1000, `.git` left out.
  - Both resolve the path (symlinks included) and refuse anything outside the repository or
    inside its `.git` folder: no file of the user's elsewhere reaches the model, and a link in
    the answer cannot carry one out.
  - `git {args}` (an array, or a line split like a command): the first word must be one of
    `GIT_COMMANDS` (reading commands only: no branch, tag, config, fetch, checkout, …); before a
    `--`, no argument may be a prefix of `--output`, `--no-index`, `--contents`, `--ext-diff`,
    `--open-files-in-pager`, `--ignore-revs-file`, `--orderfile`, `--exclude-from`,
    `--pathspec-from-file`, `--file` (git accepts abbreviated long options), and no short
    option bundle may hold `O` (a pager program, an order file), `S` for blame / annotate (a
    revs file; `log -S` stays), `f` for grep (a pattern file) or `X` for ls-files (an exclude
    file): each runs a program or reads a file whose text comes back in an error. Every other
    word (before and after `--`) without a `:` (a `rev:path` or a pathspec) is taken as a path
    and must stay inside the repository and out of `.git`, lexically and, when it exists,
    resolved: `git diff` with a path outside the work tree switches to `--no-index` by itself
    and prints any file. Run as `git --no-pager -c
    core.fsmonitor=false <args>` in the repository with `GIT_PAGER=cat`, `PAGER=cat`,
    `GIT_TERMINAL_PROMPT=0`, `GIT_OPTIONAL_LOCKS=0`, stdin closed, through `Process` (process
    group, killed on drop), 60 s limit (`Limits.tool`), 4 MiB of stdout read (output that fills
    it counts as a success, though git dies on the closed pipe); a failure returns the exit code
    and the stderr tail.
  - Output is cut at 40 000 characters with a note; invalid JSON arguments, an unknown tool and a
    refused command are answered to the model as a failed result, never as a turn failure.
- `catalog::api_models(url, key)` asks `GET <base>/models` (10 s) and reads `data[].id` (or
  `models[].name`), deduplicated, `owned_by` as the description; the app's check button uses
  its count.

## Decisions

- No shell: there is no sandbox to run one in on every platform, so the tools are read-only by
  construction rather than by confirmation. The owner otherwise wants the agent to have a
  terminal; this mode trades it for running without any agent CLI.
- File reads stay inside the repository; `git show <rev>:<path>` covers other versions.
- Chat Completions rather than the Responses API: every compatible server speaks it.
