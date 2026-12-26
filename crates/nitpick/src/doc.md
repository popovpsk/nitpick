# nitpick

The application binary: startup (logging, secrets, settings, themes, language, updater), the
app menu, one window per repository, settings, and the glue that runs `git_repo` on GPUI's
background executor and the `forge` clients / network git on `net_runtime`. Folder modules hold the
window (`workspace/`) and the review itself (`review/`, with the review assistant's panel in
`review/agent/`); this file covers the crate-root files, among them the assistant's profiles and
settings.

Not here: git (`git_repo`), running the assistant's agent CLIs (`agent`), the host clients (`forge` over `gitlab` and `github`; the app
uses only `forge`), the tree / viewed / line-map model
(`review_core`), token sealing (`secret_store`), icons and strings (`ui_resources`),
the diff viewer component (`ui_components`), packaging (`Cargo.toml` `[package.metadata.packager]`).

## Files

- `main.rs` — `main`, `build_window_options` (with the macOS `tabbing_identifier`),
  `open_window`, restoring the windows open at the last quit, app-level action handlers;
  at startup it makes the data and config folders owner-only (`restrict_to_owner`), since
  the log, `nitpick.db`, `agent-models.json` and imported themes inside are created with the
  default mode, and loads the persisted `ModelCache` from `agent-models.json`. An
  app-level handler that touches a window defers the work: gpui runs it while the window that
  dispatched the action is still borrowed, so updating that window directly fails. At startup
  it also calls `review::init_agent` (pruning of stale stored session ids, the login-shell snapshot
  prewarm, the sweep of stale scratch folders), and on quit it calls `agent::quit()`
  (a detached reaper finishes the harnesses' shutdown ladder after the app is gone), so no
  harness process outlives the app.
- `db.rs` — the `app_db::Db` global (`init`: `nitpick.db` in the data folder, an in-memory
  one if that fails, so nothing breaks but nothing is kept), `db`, `barrier` for quit.
- `app_menu.rs` — menu bar actions and `set_menus` (rebuilt on a language change).
- `settings_store.rs` — `Settings` (serde, `settings.json` in the config dir, the GitLab and
  GitHub tokens and the assistant's API key (`agent.api_key`) sealed by `secret_store`; `forge_url` (normalised by `ForgeKind::web_url`: an empty GitHub URL is github.com),
  `forge_configured`, `forge_hosts`, `forge_client`), `app_dir`, `restrict_to_owner` (mode 0700 on
  Unix, a no-op elsewhere), the `SettingsStore` global, `update_settings`,
  `apply_theme` (the System choice follows the OS with One Light / One Dark, falling back to
  gpui-component's defaults until the bundled themes are registered); syntax colors: `SyntaxPalettes`, `apply_syntax_colors` and the `Theme`
  observer that keeps it applied, hover previews, `syntax_palette_names`; hidden-file
  patterns (`hidden_files` for every repository, `repo_hidden_files` keyed by the work
  tree's path), `HideScope`, `add_hide_pattern`; `collapse_viewed_folders`, `tree_comments`, `strike_viewed`,
  `tree_blocks` and `show_tree_blocks` (default true; the tree's block mode and Files/Blocks tab
  bar, beside `tree_mode`, gated through `blocks_tab_visible()` and `blocks_enabled()` while
  `agent.enabled` is on) and `tree_links` (default true; the links between groups in the tree); diff display (`DiffViewMode`, `collapse_viewed_files`, `show_whole_file`,
  `show_moved_code` (default true), `fold_scope_names` (default true: fold bars name the
  enclosing function), `fold_expand_lines` (the fold arrows' step, default 20, clamped to
  `FOLD_EXPAND_LINES_RANGE` 1–1000 on load, and a hand-edited value that is not a number falls
  back to 20 rather than failing the whole file, which would reset every setting),
  `WrapLines`, `markdown_rendered`); the comments sheet's order (`CommentSort`, newest first by default); the start screen's request list order (`request_sort: forge::RequestSort`, created first by default); the diff's `split_ratio` and
  `fit_split_ratio` (each column at least `SPLIT_MIN_COLUMN`, 50/50 when the area is
  narrower); `AgentSettings` (the assistant: `enabled`, `auto_overview`, `active`, per-profile
  `commands`, `models` and `efforts`, `custom` agents, `instructions` (the user's own text for every
  session), `disabled_overview_modules` (ids of `review_core::overview::Module`s turned off; empty
  means every module is on), `disabled_impact_labels` (keywords of built-in labels turned off),
  `impact_labels` (the user's `ImpactLabel`s: `id`, `tag`, `color` as a color id, `hint`,
  `enabled`, every field defaulted, the color a plain string so an unknown one never fails
  the file), `panel_width`, read through `clamp_agent_panel_width` into 320–900) and
  `CustomAgent`.
- `settings_store_tests.rs` — `settings.json` without the newer fields (GitHub and `agent`
  included) still loads; the GitHub host default and override; syntax
  palettes per appearance; fitting the split ratio to a width; the `agent` section round-trips
  and its panel width is clamped; without `tree_blocks` and `disabled_overview_modules` blocks
  are off and every overview module is on; a partial impact label fills in the rest.
- `impact_labels.rs` — the impact labels over `AgentSettings`: `LabelColor` (theme colors
  only: `red`, `green`, `blue`, `yellow`, `magenta`, `cyan`, `orange` as the theme's warning,
  `gray` as its muted foreground; an unknown id reads as cyan), the built-in labels' colors,
  tags and descriptions, `label_chip`, `label_tag` (the folded tag clipped to `TAG_CHARS`, the
  id when blank), `label_problems` (per row: no id, a bad id, a built-in id, an id taken by an
  earlier row, no hint; a blank row has none), `draft_problem` (one edited label against the
  saved others, regardless of order; a blank draft has no id), `overview_format` (the
  enabled modules, the built-in labels not turned off and at most `MAX_CUSTOM_LABELS` enabled
  custom labels without problems, the id lower-cased and the hint folded and clipped to
  `HINT_CHARS`; the other rows with a usable id as `dormant`, so a stored overview drops their
  lines) and `impact_styles` (`ImpactStyles`: `label_tag` and color per label id; an unknown id
  shows itself in gray).
- `impact_labels_tests.rs` — the default format, built-in labels turned off, each problem, the
  taken id, a draft against the saved labels, the chip text, what reaches the format and what
  stays dormant, the limits, styles and their fallbacks, color ids.
- `agent_models.rs` — the model and reasoning-effort picker's data, GPUI-free apart from the
  cache's `Global`: `choices` (the harness-default entry first, named after the default model
  when the harness marks one, then every fetched model as "name (id)" with its description, then
  the stored id as a custom entry when the list lacks it), `display_model_name`,
  `active_model_id`, `resolve_effort_support` (OpenAI API always gets `agent::api_effort_options`;
  CLI/ACP profiles prefer live session effort over the cached model entry), `effective_effort`
  (drops values unsupported or unlisted by a `Known` model, passes through when `Unknown`),
  `effort_choices`, `display_effort_button`, `position`, `effective_command` (the typed command
  or the profile's default, what the fetch is keyed on), `ModelCache` (fetched model lists per
  `(kind, command)` and live `EffortSupport` per `(kind, command, model)`, loaded from and
  atomically saved to `agent-models.json` in the data dir), and `put_models` / `put_live_effort`
  helpers that notify global observers across windows.
- `agent_profiles.rs` — the assistant's profile model over `AgentSettings`, GPUI-free: the
  built-in table (`claude`, `codex`, `opencode`, `deepseek`, `pi`, `antigravity` as
  `agy acp --sandbox`, `hermes` (the Hermes flavor), `openai` (`API_PROFILE`, the API mode,
  whose "command" is the base URL)), custom profiles
  (`custom:<name>`, generic ACP), `profiles`, `profile`, `active_profile` (falls back to
  `claude`), `command` (the override when not blank, else the default), `model` and `effort`
  (`None` when blank), `Profile::has_sandbox` (Claude Code off Windows, Codex and the API mode,
  whose tools cannot write, count as sandboxed),
  `Profile::login_hint`, `set_override`, and `parse_custom_agents` / `format_custom_agents`
  for the settings text field (`name = command` per line).
- `agent_profiles_tests.rs` — the table, fallbacks, overrides, sandbox and login hints per
  profile, and the custom-agents text round trip.
- `settings_window.rs` — the settings window: `open` raises the existing one or opens it asynchronously
  (coalescing repeated `open` and `repository_changed` calls while `cx.open_window` is in flight so
  only one settings window can open; centred on the opener's display; a floating window, as in Zed, so it stays above the
  repository windows; no `tabbing_identifier`, because gpui adds any window that has one as a
  native tab of the main window when macOS prefers tabs, whatever the identifier), `Opener` (the window and repository it was opened from; the
  owner whose repository switches follow, `repository_changed`), the app-level `ShowSettings`
  (the active window's repository from `window_registry`) and `CloseWindow` fallbacks for when
  nothing in a window is focused. Like `Workspace`, the view refocuses itself on the next frame
  when its window is active and nothing is focused, so Escape and shortcuts keep working.
- `settings_view_tests.rs` — the order of the per-repository hidden-file blocks.
- `settings_view_labels.rs` — the Impact labels group of the Assistant page (a child module of
  `settings_view`): a switch per built-in label with its chip and description, written to
  `agent.disabled_impact_labels`, then "Your labels" with "Add label" (up to
  `MAX_CUSTOM_LABELS`, the new label gets a color no built-in or other label uses) and a setting
  item per custom label from `LabelsForm`. A label is shown like a built-in one (its chip, the
  hint clamped to three lines, the pencil and its switch on the right; the switch saves at
  once) or, after the pencil, as an editor card: the chip as it will be saved (`label_tag`),
  id and tag with a caption and help each, color swatches, the hint in a growing textarea, then
  Remove (only for a saved label), Cancel and Save. Every custom label carries the "Your labels"
  title and description as search keywords, so a search that shows "Add label" shows the
  labels too. The editor is a draft: only Save (or Enter in the id or tag) writes it, so typing never
  restarts the assistant session, and Save is off while `draft_problem` finds one (its message
  shows muted while the label is only incomplete, red when it is wrong; a blank draft shows
  none). Cancel drops a label that was never saved. A stored label with a problem (edited by
  hand) shows it under the hint and stays out of the prompt. The rows are rebuilt from the
  settings only when they changed elsewhere and no editor is open; any other settings change
  (the language too) rebuilds the problem messages and rechecks the open editors.
- `settings_view.rs` — the settings view, four pages: Settings, Hidden files, Shortcuts and
  Assistant (the shortcut groups stay out of the general page, and nothing assistant-related
  is on it). `SettingsSection::Assistant` opens the last page (`ASSISTANT_PAGE`), which is
  where the assistant panel's "open settings" lands (`ReviewEvent::OpenAssistantSettings`). `reveal` opens a page by
  re-creating gpui-component's `Settings` under a new id with that page selected: its
  selection lives in keyed state and only a fresh state takes `default_selected_index`, so a
  new window starts on the first page. Escape and ⌘/Ctrl-W close the window; the view takes
  focus when it opens. Settings page: General (language, the "Automatic updates" switch
  (`auto_update`, on by default, passed to `updater::init` at startup and to
  `updater::set_enabled` when flipped) and the version with a "Check for Updates" button
  and the updater's `UpdateState` under it (checking, downloading, up to date, the error, or
  the staged version with "Restart to Update"; the view observes the updater); the switch,
  the button and the status only where the updater is built in), then theme and syntax colors (hover
  previews), Zed theme import, review options (the editor command is saved 400 ms
  after typing stops by a detached task, and reloads when the saved value differs from the
  one it last loaded or saved and the field is not focused; the fold step is a number field
  with arrows that saves a valid value (`fold_step_value`, 1–1000) 400 ms after the last change
  or at once on blur, puts the saved value back on blur if what is typed is not one, and
  reloads like the editor command),
  hidden-file patterns (all
  repositories, then one block per repository — the window it was opened from first, then
  every other open repository and every repository that has rules, by name, each with its
  path under the title (`hidden_roots`, `RepoRules`; a block whose repository lost its rules
  or its window stays until the screen reopens, so clearing a field never removes it under
  the cursor); saved 400 ms after typing
  stops by a detached task, invalid lines named under the field; an empty field shows its
  own dimmed example over the textarea, because the component paints placeholders in
  `muted_foreground`, which reads as typed text on some themes), GitLab and GitHub groups
  (`ForgeForm`: URL + token, "Save and check" saves both fields and shows "Connected as
  @user" or the error; "Create…" next to the token opens the host's new-token page with the
  name and scopes filled in, `ForgeKind::new_token_url`, as JetBrains' Generate does). Text fields with a description (editor command, server URL, token)
  use the vertical item layout, capped at `FIELD_MAX_WIDTH`: in a horizontal item the
  component gives the text up to 60% of the row, so a fixed-width field overflowed; the same goes for a wide control under a description
  (the wrap choice). A save applies the difference between the list the field was loaded
  from and what was typed (`review_core::hidden::merge_patterns`), so a pattern added from a
  tree menu meanwhile, in any window, survives; a field that is not focused reloads when the
  settings change, and `set_repository` reloads both each time the screen opens.
- `localization.rs` — resolves the saved language and exposes `tr()`.
- `zoom.rs` — the zoom actions (code text size, global handlers so they work with nothing
  focused) and re-applying the theme when `ui_scale` or `code_zoom` change.
- `keymap.rs` — `COMMANDS`, the registry of every user-facing shortcut (id, group, key
  context, default keys with `secondary-` for ⌘/Ctrl, action, title); groups Review, Tree,
  Comment (the comment editor's formatting, context `CommentEditor`) and Window, one block
  each on the Shortcuts page; `init` and `apply`
  build the live keymap; `keys`, `conflict`, `assign`, `reset` for the settings screen;
  `needs_modifier` refuses a bare key for a Window or Comment command (it would fire
  anywhere, or eat typing). Actions
  that carry data (`OpenDiffLink`, dispatched by a click on an assistant link) are not commands.
- `keymap_tests.rs` — defaults parse on every OS and never repeat a key in one context.
- `shortcut_dialog.rs` — the dialog that records a new shortcut (`ShortcutRecorder`, focusing
  its own `FocusHandle` on open and whenever recording restarts so initial dialog focus or a
  previously focused footer button does not intercept keys), and
  the keystroke chip helper the settings list shares with it.
- `recent.rs` — `RecentRepos` global (`recent.json` in the data dir): every known
  repository (opened or added from a folder) with the last review of each, and the
  repositories of the windows open at quit.
- `recent_tests.rs` — ordering, bulk add, and the stored format on a `TempDir`; a stored
  merge request without `forge` is GitLab, a GitHub one round-trips.
- `picker.rs` — `Picker`: the fuzzy picker every repository, branch and commit chooser uses, a
  `Popover` around gpui-component's searchable `List` with a `PickerDelegate` (`inline` renders
  the same list without the popover);
  `PickerEntry`, `branch_entries`, `WorktreeInfo` / `list_worktrees` / `sort_worktrees` / `worktree_entries` (usable checkouts sorted dirty-first with changed-file counts and `~`-shortened paths), `PickerEvent` (`Open`, `Confirm { entry, secondary }`);
  `with_anchor` overrides the popover corner (default `Anchor::TopLeft`; the assistant composer
  uses `Anchor::BottomLeft` so the model picker opens upward); `with_row_action` puts an icon
  button on the hovered and the selected row that confirms it as secondary, and drops the
  checkmark of the current entry.
- `window_registry.rs` — which repository each open window shows, persisted into
  `recent.json` as windows open, switch or close; only repository windows are registered, and
  `begin_open` / `finish_open` track in-flight async `open_window` calls so
  `has_windows_or_opening` (quit on the last one off macOS, reopen from the Dock on macOS) ignores
  the settings window and does not race with windows still opening.
- `workspace/`, `review/` — see their `doc.md`.

## Rules

- Applying a theme first resets the metrics a theme file may set (font sizes and families,
  radii, window radius, shadow) to gpui-component's defaults, since a theme only writes the
  fields it has: without the reset, Matrix's square corners stayed after switching away.
  Then `ui_scale` scales the UI font size (the window's rem) and `code_zoom` adds to the
  mono font size the Diff uses, so both survive theme changes and previews. Both edits go
  through `Theme::update`, which rebuilds gpui-component's Base layer (markdown code in
  comments follows), and they apply even when the saved theme no longer exists.

- Shortcuts: modules no longer bind their own keys; `main.rs` calls `gpui_component::init`
  and `ui_components::diff::init`, then `keymap::init` runs after every other `init`,
  snapshots what gpui-component, `ui_components::diff` and the fixed bindings registered
  (`BaseKeymap`), then `apply` clears the keymap and binds the snapshot plus `COMMANDS` with the user's
  overrides. It re-applies whenever `settings.keybindings` changes and resets the app menus,
  so tooltips (`tooltip_with_action`) and menu key equivalents follow at once. An override
  is the whole key list of one command (an empty list unbinds it); a list equal to the
  defaults is dropped, so stored files only carry real changes. Keys are stored in the
  host's spelling (`cmd-b` on macOS, `ctrl-b` elsewhere). Defaults bind ⌘ on macOS and Ctrl
  elsewhere only, not both.
- Recording a shortcut uses `intercept_keystrokes`, which runs before key bindings, so
  ⌘W or Space are recorded instead of acting; it listens only in the dialog's window and
  only while recording, stops on Escape (never recorded) or after one keystroke, and ignores
  bare modifiers. After a keystroke the interceptor stays until the dialog closes (`on_close`,
  Cancel, Save, Remove) and swallows auto-repeats of that key, so holding Enter records it
  without also confirming. Every command using the key in the same context, or where either
  is global, is named and loses the key on save; resetting a command takes its defaults back
  the same way, so no key ever ends up bound twice. Window commands refuse keys without ⌘,
  Ctrl or a function key, since they would fire while typing in any field; review handlers
  pass keys on (`cx.propagate`) while an input has focus, so a plain key there is safe. A key
  also bound by gpui-component or `ui_components::diff` itself (the diff's arrows, `tab`)
  is flagged, since the deeper built-in binding wins where that control has focus.

- Assistant page, four groups, five while the impact module is on (they expand in the sidebar
  like the other pages' groups): General (the enabled and auto-overview switches), Overview
  parts (a switch per overview module, today "Impact labels", "Links between groups" and "Hidden-file candidates",
  written to `agent.disabled_overview_modules`; the gist and the blocks are not modules and are
  not listed), Impact labels (`settings_view_labels.rs`, shown only while that module is on),
  Agents (the profile dropdown, command,
  model, reasoning effort when supported, "Check", the no-sandbox warning, custom agents) and
  Instructions. The dropdown sets `agent.active`; the command and model fields
  always show the stored override of the profile `active_profile` resolves (an empty field
  shows the default command as its placeholder) and are saved 400 ms after typing by writing
  both values for the profile on screen, read when the timer fires, so a profile switch never
  carries one profile's text to another. Switching flushes the pending text to the old
  profile first, then reloads both fields and clears the "Check" status. "Check" runs
  `agent::probe` on what is typed (the default when empty), so it works before the save. For
  the API profile the command field is labelled "API address", an "API key" field (masked,
  one key for the profile, saved with the other fields) follows it, "Check" and the model list
  ask `agent::api_models` with the typed address and key (the check shows the model count),
  and a changed API address or key drops the list instead of fetching it: the key would
  otherwise go to every partial address typed (in clear text to an `http` one), or a new
  provider's key to the old provider's address, so the list after either change comes only
  from "Check" or refresh. The
  custom-agents field saves the parsed list and keeps the lines it ignored (reported under
  the field) until the settings change from elsewhere; the instructions field saves its
  trimmed text 400 ms after typing and is reloaded from the settings only while it is not
  focused. The model control is a searchable `Select` over `agent_models::choices` with the
  free-text field kept under it (the field stays the one stored value: picking an entry sets
  it, typing an id outside the list leaves a custom entry selected), and a refresh button. The
  list comes from `agent::models` when the model field is first drawn while the assistant is
  enabled (the Assistant page is shown; the settings window alone never starts an agent CLI,
  which for Claude Code would run the user's session hooks), when the profile or its command
  changes (after the 400 ms save delay, once requested), and on refresh (which always fetches); results are cached per (kind, command)
  in `ModelCache` (written via `agent_models::put_models` so open assistant panels stay in sync,
  and observed by the settings screen so refreshes or live `EffortOptions` from a panel update
  both model and effort controls), only the latest request counts (`catalog_generation`), and
  while it loads or after a failure or an empty answer the select is absent and only the
  free-text field shows; a failure is logged at debug level, never a notification. The reasoning
  effort dropdown sits under the model field whenever `ModelCache::resolve_effort` returns a
  non-empty `EffortSupport::Known` (always for the API profile, whose default choice is "Don't
  send" so servers that reject `reasoning_effort` never receive it; for CLIs, once the active
  model's effort options are known from the catalog or a live session), precomputed on
  `AgentForm` so `render` never resolves profiles or options, and writes directly to
  `agent.efforts`. Each entry is one line (name and id, the description muted and
  truncated after it), since the select's rows have a fixed height. The items are rebuilt when
  the list or the stored value changes, never in `render`; the first draw only schedules the
  fetch. The no-sandbox warning is built into
  the group only for a profile without one, from the cached profile, so `render` never
  resolves profiles.
- Syntax colors replace only `highlight_theme.style.syntax`; the other highlight fields are the
  app theme's own, and empty for a theme without `highlight`, because the diff takes its code
  and line-number colors from them and the component would keep the previous theme's.
  `Theme::change` (theme switch, theme files reloaded, startup) restores
  the theme's own palette, so a `Theme` global observer re-applies the chosen one; it writes
  only when the style differs, which also ends the loop its own write starts. A palette is
  used only while its appearance matches the app's (light and dark are chosen separately);
  a name the registry does not have yet (themes load asynchronously at startup) or no longer
  has falls back to the theme's own palette, and a theme without one to gpui-component's
  default palette for the appearance (the component itself would keep the previous one).
- Zed import runs the picker and the conversion off the UI thread and reports success or
  the error as a notification in the settings window. Zed's theme files are listed in the
  import menu, found once when the settings screen opens.
- Every window goes through `Root::new`: it mounts the notification, dialog and sheet layers
  and the Linux client-side border.
- Window options: `tabbing_identifier` on every window, so on macOS a new window becomes a
  native tab whenever the user's "Prefer tabs" setting asks for it; transparent,
  client-decorated windows on Linux; `app_owns_titlebar_drag` everywhere.
- The bundled themes register asynchronously; the saved theme is applied once at startup and
  again from `register_bundled_themes`' callback, because the registry is empty before it.
- The windows list in `recent.json` is not rewritten while the app quits, so closing all
  windows through Quit restores them all next launch; closing windows one by one does not.
- The `self-update` feature only forwards to `updater/self-update`; the portable Windows build
  turns it off and this crate has no `#[cfg]` for it.
- Quit on last window closed everywhere except macOS, where the app stays in the dock and
  `on_reopen` opens a new window.
- `recent.json` keeps every known repository, unbounded, in display order: opened ones by
  `opened_at` newest first, then never-opened ones (`opened_at` 0, from "Add Repositories
  from Folder…") by folder name, case-insensitively. Opening sets `opened_at` to
  `max(now, newest + 1)`, so opens within one second still order. The format is the old
  one (`repos`, `open_windows`, same fields), so older files load unchanged. A stored
  merge request is `{"kind":"merge_request","project":..,"iid":..}` plus `"forge":"github"`
  for GitHub; a missing `forge` means GitLab and GitLab's is never written, so GitLab entries
  keep the old shape. A stored work-tree review is `{"kind":"working_tree"}` for the window's
  own checkout (optional `worktree` omitted when `None`) or includes `"worktree":"<path>"` for
  a linked worktree.
- `AddRepositories` and `OpenRepository` with no window open just open a welcome window.
- Picker: the owner keeps one `Picker` entity per chooser and renders
  `picker.popover(id, trigger, cx)`; the open state lives in the `Picker` (the popover is
  controlled), so the owner observes it to re-render. Entries are replaced with
  `set_entries` when the data changes, never built in `render`; matching runs on the
  background executor with `review_core::rank`, and match ranges are precomputed per row.
  Rows are drawn from the entry list they were ranked against. New entries under the same
  query keep the selected entry; a new query resets the selection. Enter before the
  background ranking lands ranks once on the UI thread, so `Confirm` always refers to the
  latest query and the entries the owner set last.
  With an empty query the checked entry (the current repository or branch) is selected,
  otherwise the best match. Enter or click confirms; ⌘/Ctrl-Enter or ⌘/Ctrl-click confirms
  with `secondary`; Escape or a click outside closes.
- Highlighting languages are gpui-component `tree-sitter-*` features in `Cargo.toml`, read
  from gpui-component's `LanguageRegistry` by `ui_components::diff::highlight`. The SQL
  grammar (`tree-sitter-sequel`) requires `cc ~1.2.1`, so `Cargo.lock` keeps `cc` on 1.2.x;
  the grammar crates listed directly are there only for their highlight queries
  (`review/model_grammars.rs`) and must stay on the versions gpui-component resolves.
  `tree-sitter-vue-next` is the exception: a whole grammar gpui-component lacks, registered
  as `vue`; its parser ABI must be one gpui-component's `tree-sitter` loads.

## Decisions

- The assistant's settings are their own top-level page, last in the sidebar, not a group of the
  general page: the owner wanted everything assistant-related in one place, and the panel's
  "open settings" lands there directly.
- The model is picked from the list the harness offers, with free text kept as the fallback and
  the way to type an id the list lacks; `settings.json` still holds the model as a string.

- The default theme (System) is Zed's One Light / One Dark.

- gpui-component and gpui-kit-assets are crates.io releases; nothing is forked or patched.
- No Flatpak build.

- One repository per window; switching repositories happens in the title bar, a new
  repository opens a new window (a native tab on macOS).
- Settings live in their own window, as in Zed: one for the app, opening it again raises it,
  and the repository section follows the window it was last opened from.
- Syntax colors default to the app theme's; the choices are the palettes of every registered
  theme of the current appearance, bundled or imported, one choice per appearance.
- The assistant's profiles are not stored: `settings.json` holds only the user's overrides
  (`commands`, `models`, `efforts`) and custom agents, so a changed built-in default reaches
  everyone who has not overridden it. A custom agent whose name is empty, repeats an earlier one or a
  built-in id (any case) is neither a profile nor kept by the field.
- Zed themes are imported as files (converted once), not read from Zed at startup.
