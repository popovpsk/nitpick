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
- `tools/mod.rs` — the tool schemas (`Bash`, `Read`), `Tools` and the name and argument aliases
  (`tool_of`, `command_of`), `Place` (the repository bound), `Read`, the unoffered `Grep` and
  `Glob`, titles, the output cap.
- `tools/shell.rs` — the read-only shell: `parse` (words, quotes, `|`, `&&`, `||`, `;`, the
  allowed redirections) and `execute` (pipelines over the built-ins and git, `cd`, globs).
- `tools/commands.rs` — the built-in commands (`BUILTINS`) and their option parser.
- `tools/search.rs` — patterns (`PatternSpec`, `Dialect`, `basic_to_rust`), file walking with
  `.gitignore` (`walk`, `Filter`, file types), matching and the rg / grep output shape.
- `tools/git.rs` — the git allowlist and forbidden options (`check_git`, `path_escape`,
  `prepare`) and running git.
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
- Request: `{model, messages, tools, stream: true}` plus `"reasoning_effort": <effort>` only when
  `Launch.effort` is non-empty (omitted by default so servers that reject unknown or unsupported
  reasoning fields stay unaffected). The system message is the launch
  instructions plus `TOOLS_NOTE` (the shared instructions mention a terminal, which this mode
  lacks); it is written once, when the session is created, and kept on resume, as harnesses keep
  theirs. No token limit or temperature is sent.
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
- Tools offered: `Bash {command, timeout?, description?}` and `Read {file_path, offset?,
  limit?}`, with Claude Code's names, parameters and output shapes (models are trained on them,
  and their training beats any tool description). The descriptions and `TOOLS_NOTE` send search
  to `rg` (`-n` for lines, `-l` for files, `--files -g` to list) before a ranged `Read`. `Grep
  {pattern, path?, glob?, type?, output_mode?, -A/-B/-C/context?, -n?, -i?, -o?, head_limit?,
  offset?, multiline?}` and `Glob {pattern, path?}` are not offered but still answered, for a
  model that calls them by habit. Names other harnesses use are mapped onto these
  (`shell`, `exec_command`, `read_file`, `grep`, `glob`, `list_dir`, the old `git {args}`, a
  `functions.` prefix), and so are their argument names (`cmd`, an argv array or `bash -lc
  <line>`, `path`, `filePath`, `include`, `literal`, `caseSensitive`).
- Every path is resolved (symlinks included) against the canonical repository folder and refused
  outside it or inside any `.git` folder (a nested clone's too): no file of the user's elsewhere reaches the model, and
  a link in the answer cannot carry one out. Git runs in the folder as given, so a Windows
  verbatim `\\?\` path never reaches it.
- `Read`: lines as `<n>\t<text>` from `offset` (1-based), 2000 by default, lines over 2000
  characters cut; a note gives the next offset when more follow. Without `offset` / `limit` a
  read whose output would pass 40 000 bytes is refused with a request to read parts or search;
  with them the output stops there with the next offset. Offsets and limits saturate. Directories, binary files
  (a NUL in the first 8 KiB) and files over 16 MiB are refused whole (`cat` and a search over a
  named file say so; a walking search skips them like binary files), never read cut.
- `Grep` (unoffered): ripgrep's regex syntax (the `regex` crate), files walked with ripgrep's own walker
  (`ignore`: `.gitignore`, hidden files skipped), `glob` (a bare name matches at any depth,
  braces expand) and `type` filters. `files_with_matches` (default) answers `Found N files` and
  the paths by modification time, `content` answers `path:line:text` (no path for a single
  file, `-` and `--` around context), `count` answers `path:N` and a total. Brace expansion
  stops at `MAX_BRACE_PATTERNS` (256) patterns or 32 brace groups with an error, so
  `{a,b}{a,b}…` can neither exhaust memory nor recurse deep enough to overflow the stack. `head_limit` 250 by
  default (0: none) and `offset` page the entries, with a note when more follow. `Glob`
  (unoffered): the same walker and matching, at most 100 paths by modification time.
- `Bash` runs no shell. `shell::parse` reads words with single and double quotes and backslash
  escapes, `|`, `&&`, `||`, `;`, newlines and `#` comments, and only `2>/dev/null`, `>/dev/null`,
  `&>/dev/null` and `2>&1` as redirections; variables, `$(…)`, backticks, other redirections,
  `&` and parentheses are refused before anything runs, as is a leading `NAME=value`. Unquoted
  `*`, `?` and `[` expand against the folder (no match keeps the word). `cd <dir>` (inside the
  repository) holds for the rest of one call; each call starts at the root.
- The commands are `git` and the built-ins: `rg`, `grep` / `egrep` / `fgrep` (basic, extended,
  fixed and `-P` dialects; `-r` walks with `.gitignore` too, so a build folder is not read),
  `find` (`-name`, `-path`, `-type`, depth, `-empty`, `-prune`, `!`, `-o`, parentheses; never
  `-exec`, `-delete`, `-fprint*`, `-printf`), `ls`, `tree`, `cat`, `head`, `tail`, `nl`, `wc`,
  `sed` (only `p`, `d`, `q`, `=` with line, `$`, `/re/` and `+N` addresses; never `-i`), `sort`,
  `uniq`, `echo`, `pwd`, `basename`, `dirname`, `which`, `true`, `false`. They live in nitpick,
  so they behave the same on every OS and need no ripgrep installed, and none of them can write.
  `ls` and `find` never follow a symbolic link (`ls -l` shows it as `l`), and the walkers skip
  `.git` at any depth.
  An unknown command or option is an error naming what is available. Stages run one after
  another (each one's output, at most 8 MiB, is the next one's input); the exit status is the
  last stage's, and `Exit code N` closes a failed run's output. The whole call has `timeout` (120
  s by default, at most 600 s).
- Bounds, so a model or a prompt injection cannot hang or exhaust the app: a command reads at
  most 32 MiB of named files and stops writing output past 8 MiB (`sed` and the searches with a
  note), a `find` expression at 256 terms (so a chain of `!` or `-a` cannot overflow the stack
  of the thread that parses, runs and drops it), a walk stops at 200 000 files, a `Grep` call at 20 000 entries, `ls` / `find` / `tree`
  at 20 000 entries, glob expansion at 50 000 visited entries and at the pattern's own depth
  (`**` is one level, as in a shell without `globstar`), numeric options saturate (`nl -w` is
  1–20). Each call carries a stop flag that a timeout or a stop sets (the guard is dropped with
  the call's future), and every walk, file loop and line loop of the built-ins checks it, so the
  blocking work ends too. A panic in a tool is caught and answered as a failed result instead
  of ending the session.
- Git: the first word must be one of `GIT_COMMANDS` (reading commands only: no branch, tag,
  config, fetch, checkout, …), after an optional `--no-pager` and `-C <dir>` inside the
  repository; no argument, before or after a `--` (git hands a `--` to an option that takes a
  value and keeps reading options after it), may be a prefix of `--textconv`, `--filters`,
  `--output`, `--no-index`,
  `--contents`, `--ext-diff`, `--open-files-in-pager`, `--ignore-revs-file`, `--orderfile`,
  `--exclude-from`, `--pathspec-from-file`, `--file`, `--submodule` (a submodule's diff runs
  in a child git without the guards), `--remerge-diff` or `--diff-merges` (re-merging runs the
  merge driver a committed `.gitattributes` names, and writes temporary objects), or
  `--verbose` for status (git accepts
  abbreviated long options), and no short option bundle may hold, before a character that is
  neither a letter nor a digit (git reads a number inside a bundle and goes on), `O` (a pager
  program, an order file), `S` for blame / annotate (a revs file; `log -S` stays), `f` for grep
  (a pattern file), `X` for ls-files (an exclude file) or `v` for status: each runs a program,
  turns a driver on, or reads a file whose text comes back in an error. A path that starts
  with `-` is written `./-x`. Every
  other word (before and after `--`) that exists on disk is resolved and must stay inside the
  repository and out of any `.git` (a colon does not exempt it: on Windows every absolute path
  has one); a word that does not exist is checked lexically unless it holds a `:` (a `rev:path`
  or a pathspec). `git diff` with a path outside the work tree switches to `--no-index` by
  itself and prints any file. `range-diff` is not offered: its inner `log -p` runs textconv
  whatever the guards say. Run as `git --no-pager -c safe.bareRepository=explicit -c
  core.fsmonitor=false -c color.ui=false -c diff.submodule=log -c log.diffMerges=first-parent
  -c gpg.program=false -c
  gpg.ssh.program=false -c gpg.x509.program=false <command> <guards> <args>` (the user's
  `diff.submodule=diff` would run the same unguarded child, a `log.diffMerges=remerge` the merge
  drivers; `--show-signature`, `%G?` or a
  user's `log.showSignature` would otherwise hand the reviewed commits' signatures to gpg or
  ssh-keygen, which may fetch keys): a folder committed in the
  reviewed code can be a bare repository, whose own `config` and `info/attributes` (a textconv
  or diff driver) would otherwise run any program when git is started inside it (`cd`, `-C`);
  the guards are `--no-ext-diff --no-textconv` for diff, log, show and diff-tree and
  `--no-textconv` for blame and annotate, so a committed `.gitattributes` cannot route files to
  the user's own textconv or diff drivers either. Git still refreshes the index's stat data on
  `diff` and `status`, as it does for the user, and a clean filter the user installed (git-lfs)
  can run then, as it does for the user. With `GIT_PAGER=cat`, `PAGER=cat`,
  `GIT_TERMINAL_PROMPT=0`, `GIT_OPTIONAL_LOCKS=0`, `GIT_NO_LAZY_FETCH=1` (a partial clone never
  fetches a missing object; git 2.44 and later read it, an older git still fetches from the
  user's own remote with prompts off), stdin
  closed, through `Process` (process group, killed on drop), 4 MiB of stdout read (output that
  fills it counts as a success, though git dies on the closed pipe).
- Output is cut at 40 000 characters with a note; invalid JSON arguments, an unknown tool and a
  refused command are answered to the model as a failed result, never as a turn failure.
- `catalog::api_models(url, key)` asks `GET <base>/models` (10 s) and reads `data[].id` (or
  `models[].name`), deduplicated, `owned_by` as the description; the app's check button uses
  its count.

## Decisions

- The tools copy Claude Code's read-only set rather than inventing names: the owner's call after
  a weak model fought a custom `git {args}` tool and fell back to reading whole files. Codex,
  Claude Code and OpenCode all hand the model a shell taking one command string, and Claude
  Code and OpenCode a read tool, so those are the shapes models know.
- Search lives in the shell only: none of the three harnesses gives the model a reason to prefer
  a separate search tool (Codex has none and tells it to use `rg`; Claude Code's reason is its
  permission UI and file links, and its default set has no Grep or Glob; OpenCode's description
  names none), nitpick shows an `rg` call as clearly as a Grep one, and the two schemas were the
  heaviest in every request. A live overview on a local model called Grep and Glob zero times.
  `Read` stays: it always numbers lines, which the `diff:` links need, where a shell range often
  comes without numbers.
- No real shell: there is no sandbox to run one in on every platform, so `Bash` is an
  interpreter over commands that cannot write, rather than a shell behind confirmations. The
  search commands are built in (on ripgrep's own `regex`, `globset` and `ignore` crates) so
  nothing has to be installed; only git is a separate program.
- File reads stay inside the repository; `git show <rev>:<path>` covers other versions.
- Chat Completions rather than the Responses API: every compatible server speaks it.
