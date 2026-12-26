use std::sync::atomic::{AtomicU8, Ordering};

use gpui::SharedString;

mod cs;
mod de;
mod en;
mod es;
mod fr;
mod hi;
mod id;
mod it;
mod ja;
mod ko;
mod nl;
mod pl;
mod pt;
mod ru;
mod sv;
mod th;
mod tr;
mod uk;
mod vi;
mod zh;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
#[doc(hidden)]
pub enum Plural {
    Other,
    OneOther,
    ZeroOneOther,
    EastSlavic,
    Polish,
    Czech,
}

impl Plural {
    fn form(self, count: u64) -> usize {
        let (m10, m100) = (count % 10, count % 100);
        match self {
            Plural::Other => 0,
            Plural::OneOther => usize::from(count != 1),
            Plural::ZeroOneOther => usize::from(count > 1),
            Plural::EastSlavic => {
                if m10 == 1 && m100 != 11 {
                    0
                } else if (2..=4).contains(&m10) && !(12..=14).contains(&m100) {
                    1
                } else {
                    2
                }
            }
            Plural::Polish => {
                if count == 1 {
                    0
                } else if (2..=4).contains(&m10) && !(12..=14).contains(&m100) {
                    1
                } else {
                    2
                }
            }
            Plural::Czech => {
                if count == 1 {
                    0
                } else if (2..=4).contains(&count) {
                    1
                } else {
                    2
                }
            }
        }
    }

    #[cfg(test)]
    fn expected_forms(self) -> usize {
        match self {
            Plural::Other => 1,
            Plural::OneOther | Plural::ZeroOneOther => 2,
            Plural::EastSlavic | Plural::Polish | Plural::Czech => 3,
        }
    }
}

pub struct Strings {
    plural: Plural,
    pub automatic_updates: SharedString,
    pub automatic_updates_desc: SharedString,
    pub checking_for_updates: SharedString,
    pub check_for_updates: SharedString,
    pub hide_app: SharedString,
    pub hide_others: SharedString,
    pub show_all: SharedString,
    pub quit_app: SharedString,
    pub menu_file: SharedString,
    pub menu_window: SharedString,
    pub minimize: SharedString,
    pub zoom: SharedString,
    pub menu_help: SharedString,
    pub repository: SharedString,
    pub up_to_date: SharedString,
    pub restart_to_update: SharedString,
    pub settings: SharedString,
    pub settings_ellipsis: SharedString,
    pub open: SharedString,
    pub open_repository: SharedString,
    pub open_repository_ellipsis: SharedString,
    pub open_repo_failed: SharedString,
    pub new_review: SharedString,
    pub new_window: SharedString,
    pub close_window: SharedString,
    pub welcome_hint: SharedString,
    pub choose_review: SharedString,
    pub choose_review_tooltip: SharedString,
    pub compare_branches: SharedString,
    pub target_branch: SharedString,
    pub source_branch: SharedString,
    pub choose_branch: SharedString,
    pub swap: SharedString,
    pub compare: SharedString,
    pub merge_requests: SharedString,
    pub search_requests: SharedString,
    pub open_request_t: SharedString,
    pub no_matching_requests: SharedString,
    pub request_sort: SharedString,
    pub sort_created: SharedString,
    pub sort_updated: SharedString,
    pub search_worktrees: SharedString,
    pub switch_worktree: SharedString,
    pub worktree_clean: SharedString,
    pub worktree_detached: SharedString,
    pub worktree_changed_t: SharedString,
    pub no_mrs: SharedString,
    pub pull_requests: SharedString,
    pub no_prs: SharedString,
    pub github_not_configured: SharedString,
    pub gitlab_not_configured: SharedString,
    pub no_forge_remote: SharedString,
    pub no_remote_for_mr: SharedString,
    pub no_remote_for_pr: SharedString,
    pub mr_not_ready: SharedString,
    pub pr_not_ready: SharedString,
    pub loading_review: SharedString,
    pub retry: SharedString,
    pub toggle_tree: SharedString,
    pub expand_all: SharedString,
    pub collapse_all: SharedString,
    pub mark_viewed: SharedString,
    pub mark_unviewed: SharedString,
    pub viewed_short: SharedString,
    pub viewed_options: SharedString,
    pub open_file: SharedString,
    pub split_view: SharedString,
    pub unified_view: SharedString,
    pub single_file_view: SharedString,
    pub all_files_view: SharedString,
    pub cmd_toggle_all_files: SharedString,
    pub collapse_viewed_files: SharedString,
    pub collapse_all_files: SharedString,
    pub expand_all_files: SharedString,
    pub no_changes: SharedString,
    pub context_limited: SharedString,
    pub refresh: SharedString,
    pub open_in_browser: SharedString,
    pub comments: SharedString,
    pub comments_failed: SharedString,
    pub comment_failed: SharedString,
    pub approve: SharedString,
    pub approved: SharedString,
    pub approve_failed: SharedString,
    pub approved_by_t: SharedString,
    pub no_approvals: SharedString,
    pub withdraw_approval: SharedString,
    pub edit_comment: SharedString,
    pub delete_comment: SharedString,
    pub delete_comment_title: SharedString,
    pub delete_comment_desc: SharedString,
    pub comment_edit_failed: SharedString,
    pub comment_delete_failed: SharedString,
    pub comment_line_unavailable: SharedString,
    pub comment_line_far_from_change: SharedString,
    pub comment_line_gone_since_viewed: SharedString,
    pub comment_placeholder: SharedString,
    pub comment_write: SharedString,
    pub comment_preview: SharedString,
    pub cmd_toggle_preview: SharedString,
    pub preview_empty: SharedString,
    pub fmt_bold: SharedString,
    pub fmt_italic: SharedString,
    pub fmt_code: SharedString,
    pub fmt_link: SharedString,
    pub fmt_quote: SharedString,
    pub fmt_bullets: SharedString,
    pub fmt_numbered: SharedString,
    pub fmt_suggest: SharedString,
    pub shortcuts_comment: SharedString,
    pub where_comment: SharedString,
    pub md_rendered: SharedString,
    pub cmd_toggle_rendered: SharedString,
    pub md_unchanged_t: SharedString,
    pub md_too_large: SharedString,
    pub md_failed: SharedString,
    pub md_no_changes: SharedString,
    pub sending: SharedString,
    pub not_sent: SharedString,
    pub sent: SharedString,
    pub md_comments_t: SharedString,
    pub md_show_code: SharedString,
    pub draft_failed: SharedString,
    pub draft_line_ignored: SharedString,
    pub start_review: SharedString,
    pub add_to_review: SharedString,
    pub comment_now: SharedString,
    pub resolve_thread: SharedString,
    pub draft_tag: SharedString,
    pub review_button: SharedString,
    pub review_tooltip: SharedString,
    pub review_title: SharedString,
    pub review_summary_placeholder: SharedString,
    pub review_empty: SharedString,
    pub verdict_comment: SharedString,
    pub verdict_approve: SharedString,
    pub verdict_request_changes: SharedString,
    pub submit_review: SharedString,
    pub discard_review: SharedString,
    pub discard_review_title: SharedString,
    pub discard_review_desc: SharedString,
    pub review_submitted: SharedString,
    pub review_failed: SharedString,
    pub discard_failed: SharedString,
    pub delete_draft_title: SharedString,
    pub delete_draft_desc: SharedString,
    pub draft_general: SharedString,
    pub draft_reply: SharedString,
    pub finish_comment_first: SharedString,
    pub discard_comment_title: SharedString,
    pub discard_comment_desc: SharedString,
    pub discard: SharedString,
    pub keep_editing: SharedString,
    pub send_hint_t: SharedString,
    pub review_hint_t: SharedString,
    pub note_tag: SharedString,
    pub note_placeholder: SharedString,
    pub note_save: SharedString,
    pub note_hint_t: SharedString,
    pub note_finish_first: SharedString,
    pub note_kept: SharedString,
    pub note_delete_title: SharedString,
    pub note_delete_desc: SharedString,
    pub note_failed: SharedString,
    pub notes_title: SharedString,
    pub notes_tooltip: SharedString,
    pub notes_copy: SharedString,
    pub notes_copy_tip: SharedString,
    pub notes_copied: SharedString,
    pub notes_delete_all: SharedString,
    pub notes_delete_all_title: SharedString,
    pub pushed_banner: SharedString,
    pub pushed_banner_desc: SharedString,
    pub resolve_failed: SharedString,
    pub no_changes_request: SharedString,
    pub no_changes_worktree: SharedString,
    pub request_draft: SharedString,
    pub request_merged: SharedString,
    pub request_closed: SharedString,
    pub remote_prefix: SharedString,
    pub code_text_size_desc_t: SharedString,
    pub comment: SharedString,
    pub cancel: SharedString,
    pub reply: SharedString,
    pub resolve: SharedString,
    pub unresolve: SharedString,
    pub ask_thread: SharedString,
    pub ask_thread_tip: SharedString,
    pub copy_thread: SharedString,
    pub copy_thread_tip: SharedString,
    pub thread_copied: SharedString,
    pub resolved: SharedString,
    pub outdated: SharedString,
    pub new_comment: SharedString,
    pub no_comments: SharedString,
    pub comments_code: SharedString,
    pub comments_general: SharedString,
    pub mr_description: SharedString,
    pub no_code_comments: SharedString,
    pub line_comment_hint: SharedString,
    pub comments_active: SharedString,
    pub comments_resolved: SharedString,
    pub comment_sort: SharedString,
    pub sort_newest: SharedString,
    pub sort_oldest: SharedString,
    pub sort_by_file: SharedString,
    pub go_to_code: SharedString,
    pub go_to_file: SharedString,
    pub collapse_thread: SharedString,
    pub expand_thread: SharedString,
    pub show_more: SharedString,
    pub show_less: SharedString,
    pub appearance: SharedString,
    pub general: SharedString,
    pub version: SharedString,
    pub theme: SharedString,
    pub theme_desc: SharedString,
    pub system: SharedString,
    pub language: SharedString,
    pub review: SharedString,
    pub tree_side: SharedString,
    pub left: SharedString,
    pub right: SharedString,
    pub ignore_whitespace: SharedString,
    pub ignore_whitespace_desc: SharedString,
    pub show_moved_code: SharedString,
    pub show_moved_code_desc: SharedString,
    pub fold_scope_names: SharedString,
    pub fold_scope_names_desc: SharedString,
    pub fold_expand_lines: SharedString,
    pub fold_expand_lines_desc: SharedString,
    pub show_whole_file: SharedString,
    pub show_whole_file_desc: SharedString,
    pub wrap_lines: SharedString,
    pub wrap_lines_desc: SharedString,
    pub wrap_split_only: SharedString,
    pub wrap_always: SharedString,
    pub wrap_never: SharedString,
    pub reset_progress: SharedString,
    pub reset_progress_ellipsis: SharedString,
    pub reset_progress_title: SharedString,
    pub reset_progress_desc_t: SharedString,
    pub find_file: SharedString,
    pub find_file_placeholder: SharedString,
    pub no_matching_files: SharedString,
    pub find_in_file: SharedString,
    pub find_in_file_placeholder: SharedString,
    pub find_match_case: SharedString,
    pub find_next: SharedString,
    pub find_previous: SharedString,
    pub no_results: SharedString,
    pub unviewed_label: SharedString,
    pub unviewed_on: SharedString,
    pub unviewed_off: SharedString,
    pub no_unviewed_changes: SharedString,
    pub advance_on_viewed: SharedString,
    pub auto_mark_viewed: SharedString,
    pub tree_view_label: SharedString,
    pub cmd_zoom_in: SharedString,
    pub cmd_zoom_out: SharedString,
    pub cmd_zoom_reset: SharedString,
    pub interface_size: SharedString,
    pub code_text_size: SharedString,
    pub tree_mode_tree: SharedString,
    pub tree_mode_list: SharedString,
    pub compact_folders: SharedString,
    pub show_hidden_files: SharedString,
    pub tree_comments: SharedString,
    pub strike_viewed: SharedString,
    pub tree_view_options: SharedString,
    pub shortcut_needs_modifier: SharedString,
    pub shortcut_builtin: SharedString,
    pub cmd_next_file: SharedString,
    pub cmd_previous_file: SharedString,
    pub cmd_toggle_viewed: SharedString,
    pub cmd_focus_tree: SharedString,
    pub cmd_focus_diff: SharedString,
    pub cmd_select_next: SharedString,
    pub cmd_select_previous: SharedString,
    pub cmd_collapse: SharedString,
    pub cmd_expand: SharedString,
    pub cmd_open_selected: SharedString,
    pub cmd_tree_toggle_viewed: SharedString,
    pub cmd_add_repositories: SharedString,
    pub cmd_next_tab: SharedString,
    pub cmd_previous_tab: SharedString,
    pub shortcuts: SharedString,
    pub shortcuts_review: SharedString,
    pub shortcuts_tree: SharedString,
    pub shortcuts_window: SharedString,
    pub shortcuts_desc: SharedString,
    pub where_review: SharedString,
    pub where_tree: SharedString,
    pub where_window: SharedString,
    pub shortcut_label: SharedString,
    pub shortcut_recording: SharedString,
    pub shortcut_none: SharedString,
    pub shortcut_record: SharedString,
    pub shortcut_hint: SharedString,
    pub add_shortcut: SharedString,
    pub reset_shortcut: SharedString,
    pub reset_all_shortcuts: SharedString,
    pub remove: SharedString,
    pub save: SharedString,
    pub hidden_files_title: SharedString,
    pub hidden_files_tooltip: SharedString,
    pub edit_hidden_files: SharedString,
    pub hide_file_here: SharedString,
    pub hide_folder_here: SharedString,
    pub all_files_hidden: SharedString,
    pub hidden_files_setting: SharedString,
    pub hidden_files_setting_desc: SharedString,
    pub hidden_files_global: SharedString,
    pub hidden_files_global_desc: SharedString,
    pub previous_change: SharedString,
    pub next_change: SharedString,
    pub press_again_next_file: SharedString,
    pub press_again_previous_file: SharedString,
    pub no_next_change: SharedString,
    pub no_previous_change: SharedString,
    pub file_added_tag: SharedString,
    pub file_deleted_tag: SharedString,
    pub file_renamed_tag: SharedString,
    pub collapse_viewed_folders: SharedString,
    pub uncommitted_changes: SharedString,
    pub uncommitted_changes_desc: SharedString,
    pub gitlab_desc: SharedString,
    pub server_url: SharedString,
    pub access_token: SharedString,
    pub create_token: SharedString,
    pub create_token_tooltip: SharedString,
    pub gitlab_token_desc: SharedString,
    pub github_desc: SharedString,
    pub github_token_desc: SharedString,
    pub save_and_check: SharedString,
    pub checking: SharedString,
    pub syntax_colors: SharedString,
    pub syntax_colors_dark_desc: SharedString,
    pub syntax_colors_light_desc: SharedString,
    pub same_as_theme: SharedString,
    pub zed_themes: SharedString,
    pub import_zed_theme: SharedString,
    pub installed_in_zed: SharedString,
    pub choose_file: SharedString,
    pub zed_theme_prompt: SharedString,
    pub toggle_blame: SharedString,
    pub cmd_toggle_blame: SharedString,
    pub cmd_add_comment: SharedString,
    pub blame_you: SharedString,
    pub blame_uncommitted: SharedString,
    pub blame_failed: SharedString,
    pub just_now: SharedString,

    pub add_repositories_ellipsis: SharedString,
    pub switch_repository_tooltip: SharedString,
    pub open_in_new_window: SharedString,
    pub search_repositories: SharedString,
    pub search_branches: SharedString,
    pub no_matches: SharedString,
    pub no_new_repositories: SharedString,
    pub scan_failed: SharedString,
    pub change_target_branch: SharedString,
    pub change_source_branch: SharedString,
    pub compare_tooltip: SharedString,

    pub downloading_update_t: SharedString,
    pub update_ready_t: SharedString,
    pub update_check_failed_t: SharedString,
    pub settings_save_failed_t: SharedString,
    pub connected_as_t: SharedString,
    pub merge_base_t: SharedString,
    pub pull_branch_t: SharedString,
    pub pull_failed_t: SharedString,
    pub pull_up_to_date_t: SharedString,
    pub pull_updated_t: SharedString,

    pub repositories_added_t: SharedString,
    pub viewed_progress_t: SharedString,
    pub progress_blocks_t: SharedString,
    pub progress_files_t: SharedString,
    pub progress_changes_t: SharedString,
    pub moved_to_t: SharedString,
    pub moved_from_t: SharedString,
    pub moved_to_lines_t: SharedString,
    pub moved_from_lines_t: SharedString,
    pub moved_edited: SharedString,
    pub zed_imported_t: SharedString,
    pub zed_import_failed_t: SharedString,
    pub shortcut_conflict_t: SharedString,
    pub hidden_count_t: SharedString,
    pub hide_here_t: SharedString,
    pub hide_everywhere_t: SharedString,
    pub hidden_files_repo_t: SharedString,
    pub hidden_files_invalid_t: SharedString,
    pub renamed_from_t: SharedString,
    pub minutes_ago_t: SharedString,
    pub hours_ago_t: SharedString,
    pub days_ago_t: SharedString,
    pub months_ago_t: SharedString,
    pub years_ago_t: SharedString,
    pub image_before: SharedString,
    pub image_after: SharedString,
    pub image_too_large: SharedString,
    pub image_failed: SharedString,
    pub size_bytes: SharedString,
    pub size_kb: SharedString,
    pub size_mb: SharedString,
    pub all_changes: SharedString,
    pub search_commits: SharedString,
    pub pick_commit: SharedString,
    pub commits_count_t: SharedString,
    pub copy_path: SharedString,
    pub open_in_editor: SharedString,
    pub open_in_gitlab: SharedString,
    pub open_on_github: SharedString,
    pub cmd_copy_path: SharedString,
    pub cmd_open_in_editor: SharedString,
    pub editor_command: SharedString,
    pub editor_command_desc: SharedString,
    pub editor_presets: SharedString,
    pub editor_failed: SharedString,
    pub file_not_on_disk_t: SharedString,
    pub file_outside_checkout_t: SharedString,
    pub assistant: SharedString,
    pub assistant_desc: SharedString,
    pub assistant_show: SharedString,
    pub assistant_show_desc: SharedString,
    pub assistant_agent: SharedString,
    pub assistant_agent_desc: SharedString,
    pub assistant_command: SharedString,
    pub assistant_command_desc: SharedString,
    pub assistant_model: SharedString,
    pub assistant_model_desc: SharedString,
    pub assistant_model_placeholder: SharedString,
    pub assistant_model_default: SharedString,
    pub assistant_model_custom: SharedString,
    pub assistant_model_search: SharedString,
    pub assistant_model_loading: SharedString,
    pub assistant_model_refresh: SharedString,
    pub assistant_model_short_default: SharedString,
    pub assistant_switch_agent: SharedString,
    pub assistant_switch_model: SharedString,
    pub assistant_effort: SharedString,
    pub assistant_effort_desc: SharedString,
    pub assistant_api_effort_desc: SharedString,
    pub assistant_effort_default: SharedString,
    pub assistant_effort_api_off: SharedString,
    pub assistant_effort_api_off_short: SharedString,
    pub assistant_effort_tooltip: SharedString,
    pub assistant_check: SharedString,
    pub assistant_auto_overview: SharedString,
    pub assistant_auto_overview_desc: SharedString,
    pub assistant_custom: SharedString,
    pub assistant_custom_desc: SharedString,
    pub assistant_custom_invalid_t: SharedString,
    pub assistant_agents: SharedString,
    pub assistant_instructions_group: SharedString,
    pub assistant_instructions: SharedString,
    pub assistant_instructions_desc: SharedString,
    pub assistant_instructions_placeholder: SharedString,
    pub assistant_no_sandbox: SharedString,
    pub assistant_api_url: SharedString,
    pub assistant_api_url_desc: SharedString,
    pub assistant_api_key: SharedString,
    pub assistant_api_key_desc: SharedString,
    pub assistant_api_key_placeholder: SharedString,
    pub assistant_api_model_desc: SharedString,
    pub assistant_api_ok_t: SharedString,
    pub toggle_assistant: SharedString,
    pub assistant_close: SharedString,
    pub assistant_overview_title: SharedString,
    pub assistant_overview_hint: SharedString,
    pub assistant_resume_title: SharedString,
    pub assistant_resume_hint: SharedString,
    pub assistant_request_overview: SharedString,
    pub assistant_missing_title: SharedString,
    pub assistant_missing_hint_t: SharedString,
    pub assistant_open_settings: SharedString,
    pub assistant_input_placeholder: SharedString,
    pub assistant_input_busy: SharedString,
    pub assistant_send: SharedString,
    pub assistant_stop: SharedString,
    pub assistant_you: SharedString,
    pub assistant_changed_banner: SharedString,
    pub assistant_update_overview: SharedString,
    pub assistant_starting: SharedString,
    pub assistant_restoring: SharedString,
    pub assistant_working: SharedString,
    pub assistant_thinking: SharedString,
    pub assistant_reset_conversation: SharedString,
    pub assistant_reset_menu: SharedString,
    pub assistant_reset_desc: SharedString,
    pub assistant_reset_confirm: SharedString,
    pub assistant_jump_to_latest: SharedString,
    pub assistant_notice_agent_t: SharedString,
    pub assistant_notice_model_t: SharedString,
    pub assistant_notice_settings: SharedString,
    pub assistant_notice_lost: SharedString,
    pub assistant_notice_stopped: SharedString,
    pub assistant_login_command_t: SharedString,
    pub assistant_login_env_t: SharedString,
    pub assistant_login_generic: SharedString,
    pub assistant_login_api_key: SharedString,
    pub assistant_usage_limit: SharedString,
    pub assistant_context_too_long: SharedString,
    pub assistant_model_not_found: SharedString,
    pub assistant_failed_t: SharedString,
    pub assistant_failed_plain: SharedString,
    pub assistant_exited_t: SharedString,
    pub assistant_exited_plain: SharedString,
    pub assistant_start_failed_t: SharedString,
    pub assistant_unsupported: SharedString,
    pub cmd_ask_assistant: SharedString,
    pub ask_assistant: SharedString,
    pub assistant_ask_commit_view: SharedString,
    pub assistant_link_missing_t: SharedString,
    pub tree_files: SharedString,
    pub tree_blocks: SharedString,
    pub tree_blocks_label: SharedString,
    pub show_tree_blocks: SharedString,
    pub tree_links: SharedString,
    pub cmd_toggle_blocks: SharedString,
    pub tree_blocks_commit: SharedString,
    pub tree_blocks_one: SharedString,
    pub tree_blocks_none: SharedString,
    pub tree_blocks_outdated: SharedString,
    pub overview_rest: SharedString,
    pub overview_block_t: SharedString,
    pub overview_files_t: SharedString,
    pub overview_deleted: SharedString,
    pub markdown_too_deep: SharedString,
    pub overview_needs: SharedString,
    pub overview_impact_api: SharedString,
    pub overview_impact_data: SharedString,
    pub overview_impact_removed: SharedString,
    pub overview_impact_infra: SharedString,
    pub overview_impact_contract: SharedString,
    pub overview_careful: SharedString,
    pub overview_skim: SharedString,
    pub overview_glance: SharedString,
    pub mark_block_viewed: SharedString,
    pub mark_block_unviewed: SharedString,
    pub overview_rebuild: SharedString,
    pub overview_rebuild_desc: SharedString,
    pub overview_rebuild_confirm: SharedString,
    pub overview_hidden_t: SharedString,
    pub overview_hide_t: SharedString,
    pub overview_hidden_done: SharedString,
    pub overview_hidden_refused: SharedString,
    pub overview_writing: SharedString,
    pub overview_checking: SharedString,
    pub overview_marker_t: SharedString,
    pub overview_marker_plain: SharedString,
    pub overview_open_group: SharedString,
    pub overview_collapse: SharedString,
    pub overview_expand: SharedString,
    pub assistant_overview_parts: SharedString,
    pub assistant_module_hidden: SharedString,
    pub assistant_module_hidden_desc: SharedString,
    pub assistant_module_needs: SharedString,
    pub assistant_module_needs_desc: SharedString,
    pub assistant_module_impact: SharedString,
    pub assistant_module_impact_desc: SharedString,
    pub whole_file_label: SharedString,
    pub whole_file_on: SharedString,
    pub whole_file_off: SharedString,
    pub partial_tooltip: SharedString,
    pub impact_labels_group: SharedString,
    pub impact_labels_desc: SharedString,
    pub impact_api_desc: SharedString,
    pub impact_data_desc: SharedString,
    pub impact_removed_desc: SharedString,
    pub impact_infra_desc: SharedString,
    pub impact_contract_desc: SharedString,
    pub impact_custom: SharedString,
    pub impact_custom_desc: SharedString,
    pub impact_add: SharedString,
    pub impact_edit: SharedString,
    pub impact_id_label: SharedString,
    pub impact_id_help: SharedString,
    pub impact_id_placeholder: SharedString,
    pub impact_tag_label: SharedString,
    pub impact_tag_help: SharedString,
    pub impact_tag_placeholder: SharedString,
    pub impact_hint_label: SharedString,
    pub impact_hint_help: SharedString,
    pub impact_hint_placeholder: SharedString,
    pub impact_color: SharedString,
    pub impact_no_id: SharedString,
    pub impact_bad_id_t: SharedString,
    pub impact_builtin: SharedString,
    pub impact_taken: SharedString,
    pub impact_no_hint: SharedString,
    pub label_color_red: SharedString,
    pub label_color_orange: SharedString,
    pub label_color_yellow: SharedString,
    pub label_color_green: SharedString,
    pub label_color_cyan: SharedString,
    pub label_color_blue: SharedString,
    pub label_color_magenta: SharedString,
    pub label_color_gray: SharedString,
    pub diff_viewer_t: SharedString,
    pub diff_viewer_files_t: SharedString,
    pub diff_expand_below_t: SharedString,
    pub diff_expand_above_t: SharedString,
    pub diff_unchanged_lines_t: SharedString,
    pub diff_expand_lines_t: SharedString,
    pub diff_added_file: SharedString,
    pub diff_deleted_file: SharedString,
    pub diff_renamed_file: SharedString,
    pub diff_copied_file: SharedString,
    pub diff_expand_file_t: SharedString,
    pub diff_collapse_file_t: SharedString,
    pub diff_no_changes: SharedString,
    pub diff_binary_changes: SharedString,
    pub diff_no_text_changes: SharedString,
    pub diff_empty_file: SharedString,
    pub diff_original: SharedString,
    pub diff_modified: SharedString,
    pub diff_select_line_t: SharedString,
    pub diff_removed_line_t: SharedString,
    pub diff_added_line_t: SharedString,
    pub diff_source_line_t: SharedString,
    pub diff_no_newline: SharedString,
    pub diff_hidden_lines_t: SharedString,
    pub diff_expand_hidden_lines_t: SharedString,
    pub diff_hidden_outside_group_t: SharedString,
    pub diff_hidden_viewed_t: SharedString,
    pub diff_hidden_other_changes_t: SharedString,
    pub diff_muted_other_group_t: SharedString,
    pub diff_muted_other_group: SharedString,
    pub diff_muted_viewed: SharedString,
    pub diff_enclosing_reveal_t: SharedString,
    pub diff_enclosing_jump_t: SharedString,
    pub collapse_expanded_context: SharedString,
}

fn fill(template: &str, args: &[&str]) -> String {
    let mut out = String::with_capacity(template.len());
    let mut parts = template.split("{}");
    if let Some(first) = parts.next() {
        out.push_str(first);
    }
    for (arg, part) in args.iter().zip(parts) {
        out.push_str(arg);
        out.push_str(part);
    }
    out
}

impl Strings {
    pub fn open_request(&self, target: &str) -> String {
        fill(&self.open_request_t, &[target])
    }

    pub fn worktree_changed(&self, count: usize) -> String {
        self.plural(&self.worktree_changed_t, count as u64)
    }

    pub fn downloading_update(&self, version: &str) -> String {
        fill(&self.downloading_update_t, &[version])
    }

    pub fn update_ready(&self, version: &str) -> String {
        fill(&self.update_ready_t, &[version])
    }

    pub fn update_check_failed(&self, err: &str) -> String {
        fill(&self.update_check_failed_t, &[err])
    }

    pub fn settings_save_failed(&self, err: &str) -> String {
        fill(&self.settings_save_failed_t, &[err])
    }

    pub fn connected_as(&self, user: &str) -> String {
        fill(&self.connected_as_t, &[user])
    }

    pub fn merge_base(&self, base: &str, commits: usize) -> String {
        fill(&self.merge_base_t, &[base, &commits.to_string()])
    }

    pub fn send_hint(&self, keys: &str) -> String {
        fill(&self.send_hint_t, &[keys])
    }

    pub fn review_hint(&self, keys: &str) -> String {
        fill(&self.review_hint_t, &[keys])
    }

    pub fn note_hint(&self, keys: &str) -> String {
        fill(&self.note_hint_t, &[keys])
    }

    pub fn code_text_size_desc(&self, keys: &str) -> String {
        fill(&self.code_text_size_desc_t, &[keys])
    }

    pub fn file_not_on_disk(&self, path: &str) -> String {
        fill(&self.file_not_on_disk_t, &[path])
    }

    pub fn file_outside_checkout(&self, path: &str) -> String {
        fill(&self.file_outside_checkout_t, &[path])
    }

    pub fn pull_branch(&self, branch: &str) -> String {
        fill(&self.pull_branch_t, &[branch])
    }

    pub fn pull_failed(&self, branch: &str) -> String {
        fill(&self.pull_failed_t, &[branch])
    }

    pub fn pull_up_to_date(&self, branch: &str) -> String {
        fill(&self.pull_up_to_date_t, &[branch])
    }

    pub fn pull_updated(&self, branch: &str) -> String {
        fill(&self.pull_updated_t, &[branch])
    }

    pub fn repositories_added(&self, count: usize) -> String {
        fill(&self.repositories_added_t, &[&count.to_string()])
    }

    pub fn viewed_progress(&self, viewed: usize, total: usize) -> String {
        fill(
            &self.viewed_progress_t,
            &[&viewed.to_string(), &total.to_string()],
        )
    }

    pub fn progress_blocks(&self, viewed: usize, total: usize) -> String {
        fill(
            &self.progress_blocks_t,
            &[&viewed.to_string(), &total.to_string()],
        )
    }

    pub fn progress_files(&self, viewed: usize, total: usize) -> String {
        fill(
            &self.progress_files_t,
            &[&viewed.to_string(), &total.to_string()],
        )
    }

    pub fn progress_changes(&self, viewed: usize, total: usize) -> String {
        fill(
            &self.progress_changes_t,
            &[&viewed.to_string(), &total.to_string()],
        )
    }

    pub fn moved_to(&self, target: &str) -> String {
        fill(&self.moved_to_t, &[target])
    }

    pub fn moved_from(&self, source: &str) -> String {
        fill(&self.moved_from_t, &[source])
    }

    pub fn moved_to_lines(&self, range: &str) -> String {
        fill(&self.moved_to_lines_t, &[range])
    }

    pub fn moved_from_lines(&self, range: &str) -> String {
        fill(&self.moved_from_lines_t, &[range])
    }

    pub fn zed_imported(&self, themes: &str) -> String {
        fill(&self.zed_imported_t, &[themes])
    }

    pub fn approved_by(&self, names: &str) -> String {
        fill(&self.approved_by_t, &[names])
    }

    pub fn reset_progress_desc(&self, count: usize) -> String {
        fill(&self.reset_progress_desc_t, &[&count.to_string()])
    }

    pub fn hidden_count(&self, count: usize) -> String {
        fill(&self.hidden_count_t, &[&count.to_string()])
    }

    pub fn hide_here(&self, pattern: &str) -> String {
        fill(&self.hide_here_t, &[pattern])
    }

    pub fn hide_everywhere(&self, pattern: &str) -> String {
        fill(&self.hide_everywhere_t, &[pattern])
    }

    pub fn hidden_files_repo(&self, repo: &str) -> String {
        fill(&self.hidden_files_repo_t, &[repo])
    }

    pub fn assistant_custom_invalid(&self, lines: &str) -> String {
        fill(&self.assistant_custom_invalid_t, &[lines])
    }

    pub fn impact_bad_id(&self, chars: usize) -> String {
        fill(&self.impact_bad_id_t, &[&chars.to_string()])
    }

    pub fn assistant_missing_hint(&self, command: &str) -> String {
        fill(&self.assistant_missing_hint_t, &[command])
    }

    pub fn assistant_notice_agent(&self, agent: &str) -> String {
        fill(&self.assistant_notice_agent_t, &[agent])
    }

    pub fn assistant_notice_model(&self, summary: &str) -> String {
        fill(&self.assistant_notice_model_t, &[summary])
    }

    pub fn assistant_login_command(&self, command: &str) -> String {
        fill(&self.assistant_login_command_t, &[command])
    }

    pub fn assistant_login_env(&self, variable: &str) -> String {
        fill(&self.assistant_login_env_t, &[variable])
    }

    pub fn assistant_api_ok(&self, models: usize) -> String {
        fill(&self.assistant_api_ok_t, &[&models.to_string()])
    }

    pub fn assistant_failed(&self, detail: &str) -> String {
        fill(&self.assistant_failed_t, &[detail])
    }

    pub fn assistant_exited(&self, detail: &str) -> String {
        fill(&self.assistant_exited_t, &[detail])
    }

    pub fn assistant_start_failed(&self, detail: &str) -> String {
        fill(&self.assistant_start_failed_t, &[detail])
    }

    pub fn assistant_link_missing(&self, path: &str) -> String {
        fill(&self.assistant_link_missing_t, &[path])
    }

    pub fn hidden_files_invalid(&self, patterns: &str) -> String {
        fill(&self.hidden_files_invalid_t, &[patterns])
    }

    pub fn shortcut_conflict(&self, command: &str) -> String {
        fill(&self.shortcut_conflict_t, &[command])
    }

    pub fn zed_import_failed(&self, err: &str) -> String {
        fill(&self.zed_import_failed_t, &[err])
    }

    pub fn renamed_from(&self, path: &str) -> String {
        fill(&self.renamed_from_t, &[path])
    }
    pub fn relative_time(&self, seconds: i64) -> String {
        const MINUTE: i64 = 60;
        const HOUR: i64 = 60 * MINUTE;
        const DAY: i64 = 24 * HOUR;
        const MONTH: i64 = 30 * DAY;
        const YEAR: i64 = 365 * DAY;
        let (template, unit) = if seconds < MINUTE {
            return self.just_now.to_string();
        } else if seconds < HOUR {
            (&self.minutes_ago_t, MINUTE)
        } else if seconds < DAY {
            (&self.hours_ago_t, HOUR)
        } else if seconds < MONTH {
            (&self.days_ago_t, DAY)
        } else if seconds < YEAR {
            (&self.months_ago_t, MONTH)
        } else {
            (&self.years_ago_t, YEAR)
        };
        let count = seconds / unit;
        self.plural(template, count.unsigned_abs())
    }

    pub fn commits_count(&self, count: usize) -> String {
        self.plural(&self.commits_count_t, count as u64)
    }

    pub fn md_unchanged(&self, count: usize) -> String {
        self.plural(&self.md_unchanged_t, count as u64)
    }

    pub fn md_comments(&self, count: usize) -> String {
        self.plural(&self.md_comments_t, count as u64)
    }

    pub fn overview_block(&self, number: usize) -> String {
        fill(&self.overview_block_t, &[&number.to_string()])
    }

    pub fn overview_hidden(&self, count: usize) -> String {
        fill(&self.overview_hidden_t, &[&count.to_string()])
    }

    pub fn overview_files(&self, count: usize) -> String {
        self.plural(&self.overview_files_t, count as u64)
    }

    pub fn overview_hide(&self, count: usize) -> String {
        self.plural(&self.overview_hide_t, count as u64)
    }

    pub fn overview_marker(&self, blocks: usize) -> String {
        if blocks == 0 {
            self.overview_marker_plain.to_string()
        } else {
            self.plural(&self.overview_marker_t, blocks as u64)
        }
    }

    pub fn diff_viewer(&self, name: &str) -> String {
        fill(&self.diff_viewer_t, &[name])
    }

    pub fn diff_viewer_files(&self, count: usize) -> String {
        self.plural(&self.diff_viewer_files_t, count as u64)
    }

    pub fn diff_expand_below(&self, count: usize) -> String {
        self.plural(&self.diff_expand_below_t, count as u64)
    }

    pub fn diff_expand_above(&self, count: usize) -> String {
        self.plural(&self.diff_expand_above_t, count as u64)
    }

    pub fn diff_unchanged_lines(&self, count: usize) -> String {
        self.plural(&self.diff_unchanged_lines_t, count as u64)
    }

    pub fn diff_expand_lines(&self, count: usize) -> String {
        self.plural(&self.diff_expand_lines_t, count as u64)
    }

    pub fn diff_hidden_lines(&self, count: usize) -> String {
        self.plural(&self.diff_hidden_lines_t, count as u64)
    }

    pub fn diff_expand_hidden_lines(&self, count: usize) -> String {
        self.plural(&self.diff_expand_hidden_lines_t, count as u64)
    }

    pub fn diff_hidden_outside_group(&self, count: usize) -> String {
        self.plural(&self.diff_hidden_outside_group_t, count as u64)
    }

    pub fn diff_hidden_viewed(&self, count: usize) -> String {
        self.plural(&self.diff_hidden_viewed_t, count as u64)
    }

    pub fn diff_hidden_other_changes(&self, count: usize) -> String {
        self.plural(&self.diff_hidden_other_changes_t, count as u64)
    }

    pub fn diff_muted_other_group_named(&self, group: &str) -> String {
        fill(&self.diff_muted_other_group_t, &[group])
    }

    pub fn diff_enclosing_reveal(&self, line: usize) -> String {
        fill(&self.diff_enclosing_reveal_t, &[&line.to_string()])
    }

    pub fn diff_enclosing_jump(&self, line: usize) -> String {
        fill(&self.diff_enclosing_jump_t, &[&line.to_string()])
    }

    pub fn diff_expand_file(&self, name: &str) -> String {
        fill(&self.diff_expand_file_t, &[name])
    }

    pub fn diff_collapse_file(&self, name: &str) -> String {
        fill(&self.diff_collapse_file_t, &[name])
    }

    pub fn diff_select_line(&self, side: &str, line: usize) -> String {
        fill(&self.diff_select_line_t, &[side, &line.to_string()])
    }

    pub fn diff_removed_line(&self, side: &str, line: usize) -> String {
        fill(&self.diff_removed_line_t, &[side, &line.to_string()])
    }

    pub fn diff_added_line(&self, side: &str, line: usize) -> String {
        fill(&self.diff_added_line_t, &[side, &line.to_string()])
    }

    pub fn diff_source_line(&self, side: &str, line: usize) -> String {
        fill(&self.diff_source_line_t, &[side, &line.to_string()])
    }

    fn plural(&self, template: &str, count: u64) -> String {
        let forms: Vec<&str> = template.split('|').collect();
        let form = self.plural.form(count);
        fill(
            forms
                .get(form)
                .or(forms.last())
                .copied()
                .unwrap_or_default(),
            &[&count.to_string()],
        )
    }
}

#[macro_export]
#[doc(hidden)]
macro_rules! lang {
    (plural: $plural:ident, $($key:ident : $val:literal),* $(,)?) => {
        $crate::i18n::Strings {
            plural: $crate::i18n::Plural::$plural,
            $( $key: ::gpui::SharedString::new_static($val) ),*
        }
    };
}

macro_rules! languages {
    ($($variant:ident => ($code:literal, $name:literal, $english:literal, $table:path)),* $(,)?) => {
        #[derive(Copy, Clone, PartialEq, Eq, Debug)]
        pub enum Lang {
            $($variant),*
        }

        impl Lang {
            pub fn all() -> &'static [Lang] {
                &[$(Lang::$variant),*]
            }

            pub fn code(self) -> &'static str {
                match self { $(Lang::$variant => $code),* }
            }

            pub fn display_name(self) -> &'static str {
                match self { $(Lang::$variant => $name),* }
            }

            pub fn english_name(self) -> &'static str {
                match self { $(Lang::$variant => $english),* }
            }

            pub fn strings(self) -> &'static Strings {
                match self { $(Lang::$variant => &$table),* }
            }

            pub fn from_code(code: &str) -> Option<Lang> {
                match code {
                    $($code => Some(Lang::$variant),)*
                    _ => None,
                }
            }
        }
    };
}

languages! {
    En => ("en", "English", "English", en::EN),
    Es => ("es", "Español", "Spanish", es::ES),
    Zh => ("zh", "简体中文", "Simplified Chinese", zh::ZH),
    Pt => ("pt", "Português (Brasil)", "Brazilian Portuguese", pt::PT),
    Ru => ("ru", "Русский", "Russian", ru::RU),
    Ja => ("ja", "日本語", "Japanese", ja::JA),
    De => ("de", "Deutsch", "German", de::DE),
    Fr => ("fr", "Français", "French", fr::FR),
    Ko => ("ko", "한국어", "Korean", ko::KO),
    It => ("it", "Italiano", "Italian", it::IT),
    Tr => ("tr", "Türkçe", "Turkish", tr::TR),
    Pl => ("pl", "Polski", "Polish", pl::PL),
    Nl => ("nl", "Nederlands", "Dutch", nl::NL),
    Uk => ("uk", "Українська", "Ukrainian", uk::UK),
    Vi => ("vi", "Tiếng Việt", "Vietnamese", vi::VI),
    Id => ("id", "Bahasa Indonesia", "Indonesian", id::ID),
    Th => ("th", "ไทย", "Thai", th::TH),
    Cs => ("cs", "Čeština", "Czech", cs::CS),
    Sv => ("sv", "Svenska", "Swedish", sv::SV),
    Hi => ("hi", "हिन्दी", "Hindi", hi::HI),
}

impl Lang {
    pub fn from_locale(locale: &str) -> Lang {
        let prefix = locale
            .split(['-', '_', '.', '@'])
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();
        let prefix = if prefix == "in" { "id" } else { &prefix };
        Self::from_code(prefix).unwrap_or(Lang::En)
    }

    pub fn system() -> Lang {
        sys_locale::get_locale()
            .map(|locale| Self::from_locale(&locale))
            .unwrap_or(Lang::En)
    }

    fn index(self) -> u8 {
        Self::all().iter().position(|&l| l == self).unwrap_or(0) as u8
    }

    fn from_index(i: u8) -> Lang {
        Self::all().get(i as usize).copied().unwrap_or(Lang::En)
    }
}

static ACTIVE_LANG: AtomicU8 = AtomicU8::new(0);

pub fn set_active(lang: Lang) {
    ACTIVE_LANG.store(lang.index(), Ordering::Relaxed);
}

pub fn active() -> Lang {
    Lang::from_index(ACTIVE_LANG.load(Ordering::Relaxed))
}

pub fn strings() -> &'static Strings {
    active().strings()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fill_handles_placeholders() {
        assert_eq!(fill("v{} ready", &["1.2.3"]), "v1.2.3 ready");
        assert_eq!(fill("no placeholders", &[]), "no placeholders");
    }

    #[test]
    fn twenty_languages() {
        assert_eq!(Lang::all().len(), 20);
    }

    #[test]
    fn locale_maps_to_language() {
        assert_eq!(Lang::from_locale("ru-RU"), Lang::Ru);
        assert_eq!(Lang::from_locale("ru_RU"), Lang::Ru);
        assert_eq!(Lang::from_locale("en-US"), Lang::En);
        assert_eq!(Lang::from_locale("zh_Hans_CN"), Lang::Zh);
        assert_eq!(Lang::from_locale("pt-BR"), Lang::Pt);
        assert_eq!(Lang::from_locale("uk_UA"), Lang::Uk);
        assert_eq!(Lang::from_locale("pl-PL"), Lang::Pl);
        assert_eq!(Lang::from_locale("cs-CZ"), Lang::Cs);
        assert_eq!(Lang::from_locale("ja-JP"), Lang::Ja);
        assert_eq!(Lang::from_locale("ko-KR"), Lang::Ko);
        assert_eq!(Lang::from_locale("hi-IN"), Lang::Hi);
        assert_eq!(Lang::from_locale("de.UTF-8"), Lang::De);
        assert_eq!(Lang::from_locale("fr@euro"), Lang::Fr);
        assert_eq!(Lang::from_locale("in_ID"), Lang::Id);
        assert_eq!(Lang::from_locale("xx"), Lang::En);
        assert_eq!(Lang::from_locale(""), Lang::En);
    }

    #[test]
    fn every_language_round_trips() {
        for &lang in Lang::all() {
            assert_eq!(Lang::from_code(lang.code()), Some(lang));
            assert_eq!(Lang::from_index(lang.index()), lang);
            assert!(!lang.display_name().is_empty(), "{lang:?}");
            assert!(
                !lang.english_name().is_empty() && lang.english_name().is_ascii(),
                "{lang:?}"
            );
            assert!(!lang.strings().settings.is_empty(), "{lang:?}");
        }
    }

    #[test]
    fn plural_families_pick_the_right_form() {
        assert_eq!(Plural::Other.form(0), 0);
        assert_eq!(Plural::Other.form(1), 0);
        assert_eq!(Plural::Other.form(5), 0);

        assert_eq!(Plural::OneOther.form(0), 1);
        assert_eq!(Plural::OneOther.form(1), 0);
        assert_eq!(Plural::OneOther.form(2), 1);

        assert_eq!(Plural::ZeroOneOther.form(0), 0);
        assert_eq!(Plural::ZeroOneOther.form(1), 0);
        assert_eq!(Plural::ZeroOneOther.form(2), 1);

        assert_eq!(Plural::EastSlavic.form(0), 2);
        assert_eq!(Plural::EastSlavic.form(1), 0);
        assert_eq!(Plural::EastSlavic.form(2), 1);
        assert_eq!(Plural::EastSlavic.form(5), 2);
        assert_eq!(Plural::EastSlavic.form(11), 2);
        assert_eq!(Plural::EastSlavic.form(12), 2);
        assert_eq!(Plural::EastSlavic.form(14), 2);
        assert_eq!(Plural::EastSlavic.form(21), 0);
        assert_eq!(Plural::EastSlavic.form(22), 1);
        assert_eq!(Plural::EastSlavic.form(101), 0);
        assert_eq!(Plural::EastSlavic.form(111), 2);
        assert_eq!(Plural::EastSlavic.form(112), 2);

        assert_eq!(Plural::Polish.form(0), 2);
        assert_eq!(Plural::Polish.form(1), 0);
        assert_eq!(Plural::Polish.form(2), 1);
        assert_eq!(Plural::Polish.form(5), 2);
        assert_eq!(Plural::Polish.form(11), 2);
        assert_eq!(Plural::Polish.form(12), 2);
        assert_eq!(Plural::Polish.form(14), 2);
        assert_eq!(Plural::Polish.form(21), 2);
        assert_eq!(Plural::Polish.form(22), 1);
        assert_eq!(Plural::Polish.form(101), 2);
        assert_eq!(Plural::Polish.form(111), 2);
        assert_eq!(Plural::Polish.form(112), 2);

        assert_eq!(Plural::Czech.form(0), 2);
        assert_eq!(Plural::Czech.form(1), 0);
        assert_eq!(Plural::Czech.form(2), 1);
        assert_eq!(Plural::Czech.form(4), 1);
        assert_eq!(Plural::Czech.form(5), 2);
        assert_eq!(Plural::Czech.form(22), 2);
        assert_eq!(Plural::Czech.form(101), 2);
    }

    #[test]
    fn relative_time_picks_the_unit_and_plural_form() {
        let en = Lang::En.strings();
        let ru = Lang::Ru.strings();
        let day = 24 * 3600;
        assert_eq!(en.relative_time(5), "just now");
        assert_eq!(en.relative_time(-30), "just now");
        assert_eq!(en.relative_time(60), "1 minute ago");
        assert_eq!(en.relative_time(3 * 3600 + 5), "3 hours ago");
        assert_eq!(en.relative_time(day), "1 day ago");
        assert_eq!(en.relative_time(45 * day), "1 month ago");
        assert_eq!(en.relative_time(800 * day), "2 years ago");
        assert_eq!(ru.relative_time(21 * 60), "21 минуту назад");
        assert_eq!(ru.relative_time(3 * 3600), "3 часа назад");
        assert_eq!(ru.relative_time(12 * 3600), "12 часов назад");
        assert_eq!(ru.relative_time(22 * day), "22 дня назад");
        assert_eq!(ru.relative_time(11 * 30 * day), "11 месяцев назад");
        assert_eq!(en.commits_count(1), "1 commit");
        assert_eq!(en.commits_count(4), "4 commits");
        assert_eq!(ru.commits_count(21), "21 коммит");
        assert_eq!(ru.commits_count(3), "3 коммита");
        assert_eq!(ru.commits_count(11), "11 коммитов");
        assert_eq!(ru.relative_time(5 * 365 * day), "5 лет назад");
    }

    #[test]
    fn interpolated_templates_have_one_placeholder() {
        for &lang in Lang::all() {
            let s = lang.strings();
            for template in [
                &s.downloading_update_t,
                &s.update_ready_t,
                &s.update_check_failed_t,
                &s.settings_save_failed_t,
                &s.connected_as_t,
                &s.pull_branch_t,
                &s.pull_failed_t,
                &s.pull_up_to_date_t,
                &s.pull_updated_t,
                &s.repositories_added_t,
                &s.zed_imported_t,
                &s.zed_import_failed_t,
                &s.shortcut_conflict_t,
                &s.hidden_count_t,
                &s.hide_here_t,
                &s.hide_everywhere_t,
                &s.hidden_files_repo_t,
                &s.hidden_files_invalid_t,
                &s.renamed_from_t,
                &s.reset_progress_desc_t,
                &s.file_not_on_disk_t,
                &s.file_outside_checkout_t,
                &s.send_hint_t,
                &s.review_hint_t,
                &s.note_hint_t,
                &s.code_text_size_desc_t,
                &s.approved_by_t,
                &s.assistant_custom_invalid_t,
                &s.assistant_missing_hint_t,
                &s.assistant_notice_agent_t,
                &s.assistant_notice_model_t,
                &s.assistant_login_command_t,
                &s.assistant_login_env_t,
                &s.assistant_api_ok_t,
                &s.assistant_failed_t,
                &s.assistant_exited_t,
                &s.assistant_start_failed_t,
                &s.assistant_link_missing_t,
                &s.overview_block_t,
                &s.overview_hidden_t,
                &s.impact_bad_id_t,
                &s.open_request_t,
                &s.moved_to_t,
                &s.moved_from_t,
                &s.moved_to_lines_t,
                &s.moved_from_lines_t,
                &s.diff_viewer_t,
                &s.diff_expand_file_t,
                &s.diff_collapse_file_t,
                &s.diff_muted_other_group_t,
                &s.diff_enclosing_reveal_t,
                &s.diff_enclosing_jump_t,
            ] {
                assert_eq!(template.matches("{}").count(), 1, "{lang:?}: {template}");
            }
            assert_eq!(s.merge_base_t.matches("{}").count(), 2, "{lang:?}");
            for template in [
                &s.minutes_ago_t,
                &s.hours_ago_t,
                &s.days_ago_t,
                &s.months_ago_t,
                &s.years_ago_t,
                &s.commits_count_t,
                &s.md_unchanged_t,
                &s.md_comments_t,
                &s.overview_files_t,
                &s.overview_hide_t,
                &s.overview_marker_t,
                &s.worktree_changed_t,
                &s.diff_viewer_files_t,
                &s.diff_expand_below_t,
                &s.diff_expand_above_t,
                &s.diff_unchanged_lines_t,
                &s.diff_expand_lines_t,
                &s.diff_hidden_lines_t,
                &s.diff_expand_hidden_lines_t,
                &s.diff_hidden_outside_group_t,
                &s.diff_hidden_viewed_t,
                &s.diff_hidden_other_changes_t,
            ] {
                let forms: Vec<&str> = template.split('|').collect();
                assert_eq!(
                    forms.len(),
                    s.plural.expected_forms(),
                    "{lang:?}: {template}"
                );
                for form in forms {
                    assert_eq!(form.matches("{}").count(), 1, "{lang:?}: {template}");
                }
            }
            for template in [
                &s.viewed_progress_t,
                &s.progress_blocks_t,
                &s.progress_files_t,
                &s.progress_changes_t,
                &s.diff_select_line_t,
                &s.diff_removed_line_t,
                &s.diff_added_line_t,
                &s.diff_source_line_t,
            ] {
                assert_eq!(template.matches("{}").count(), 2, "{lang:?}: {template}");
            }
        }
    }

    #[test]
    fn special_literals_preserved_across_all_languages() {
        for &lang in Lang::all() {
            let s = lang.strings();
            assert!(
                s.editor_command_desc.contains("{file}")
                    && s.editor_command_desc.contains("{line}")
                    && s.editor_command_desc.contains("{root}"),
                "{lang:?}: {}",
                s.editor_command_desc
            );
            assert!(
                s.impact_id_placeholder
                    .chars()
                    .next()
                    .is_some_and(|c| c.is_ascii_alphabetic())
                    && s.impact_id_placeholder
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric()),
                "{lang:?}: {}",
                s.impact_id_placeholder
            );
            assert!(
                s.markdown_too_deep.starts_with('*') && s.markdown_too_deep.ends_with('*'),
                "{lang:?}: {}",
                s.markdown_too_deep
            );
            assert!(
                s.remote_prefix.ends_with(' '),
                "{lang:?}: {:?}",
                s.remote_prefix
            );
        }
    }

    #[test]
    fn diff_strings_format_and_pluralize() {
        let en = Lang::En.strings();
        let ru = Lang::Ru.strings();

        for template in [
            &en.diff_viewer_files_t,
            &en.diff_expand_below_t,
            &en.diff_expand_above_t,
            &en.diff_unchanged_lines_t,
            &en.diff_expand_lines_t,
            &en.diff_hidden_lines_t,
            &en.diff_expand_hidden_lines_t,
            &en.diff_hidden_outside_group_t,
            &en.diff_hidden_viewed_t,
            &en.diff_hidden_other_changes_t,
        ] {
            assert_eq!(template.split('|').count(), 2, "En: {template}");
        }
        for template in [
            &ru.diff_viewer_files_t,
            &ru.diff_expand_below_t,
            &ru.diff_expand_above_t,
            &ru.diff_unchanged_lines_t,
            &ru.diff_expand_lines_t,
            &ru.diff_hidden_lines_t,
            &ru.diff_expand_hidden_lines_t,
            &ru.diff_hidden_outside_group_t,
            &ru.diff_hidden_viewed_t,
            &ru.diff_hidden_other_changes_t,
        ] {
            assert_eq!(template.split('|').count(), 3, "Ru: {template}");
        }

        assert_eq!(en.diff_viewer("main.rs"), "Diff for main.rs");
        assert_eq!(ru.diff_viewer("main.rs"), "Изменения в main.rs");
        assert_eq!(en.diff_expand_file("main.rs"), "Expand main.rs");
        assert_eq!(ru.diff_expand_file("main.rs"), "Развернуть main.rs");
        assert_eq!(en.diff_collapse_file("main.rs"), "Collapse main.rs");
        assert_eq!(ru.diff_collapse_file("main.rs"), "Свернуть main.rs");

        assert_eq!(en.diff_viewer_files(1), "Diff for 1 file");
        assert_eq!(en.diff_viewer_files(2), "Diff for 2 files");
        assert_eq!(ru.diff_viewer_files(1), "Изменения в 1 файле");
        assert_eq!(ru.diff_viewer_files(2), "Изменения в 2 файлах");
        assert_eq!(ru.diff_viewer_files(5), "Изменения в 5 файлах");
        assert_eq!(ru.diff_viewer_files(21), "Изменения в 21 файле");

        assert_eq!(en.diff_expand_below(1), "Show 1 line below");
        assert_eq!(en.diff_expand_below(3), "Show 3 lines below");
        assert_eq!(ru.diff_expand_below(1), "Показать 1 строку ниже");
        assert_eq!(ru.diff_expand_below(2), "Показать 2 строки ниже");
        assert_eq!(ru.diff_expand_below(5), "Показать 5 строк ниже");
        assert_eq!(ru.diff_expand_below(11), "Показать 11 строк ниже");

        assert_eq!(en.diff_expand_above(1), "Show 1 line above");
        assert_eq!(en.diff_expand_above(4), "Show 4 lines above");
        assert_eq!(ru.diff_expand_above(1), "Показать 1 строку выше");
        assert_eq!(ru.diff_expand_above(3), "Показать 3 строки выше");
        assert_eq!(ru.diff_expand_above(14), "Показать 14 строк выше");

        assert_eq!(en.diff_unchanged_lines(1), "1 unchanged line");
        assert_eq!(en.diff_unchanged_lines(20), "20 unchanged lines");
        assert_eq!(ru.diff_unchanged_lines(1), "1 неизменённая строка");
        assert_eq!(ru.diff_unchanged_lines(2), "2 неизменённые строки");
        assert_eq!(ru.diff_unchanged_lines(5), "5 неизменённых строк");

        assert_eq!(en.diff_expand_lines(1), "Expand 1 unchanged line");
        assert_eq!(en.diff_expand_lines(8), "Expand 8 unchanged lines");
        assert_eq!(ru.diff_expand_lines(1), "Развернуть 1 неизменённую строку");
        assert_eq!(ru.diff_expand_lines(2), "Развернуть 2 неизменённые строки");
        assert_eq!(ru.diff_expand_lines(5), "Развернуть 5 неизменённых строк");

        assert_eq!(
            en.diff_select_line(&en.diff_original, 10),
            "Select Original line 10"
        );
        assert_eq!(
            ru.diff_select_line(&ru.diff_original, 10),
            "Выбрать: Исходная строка 10"
        );
        assert_eq!(
            en.diff_removed_line(&en.diff_original, 12),
            "Original line 12, removed"
        );
        assert_eq!(
            ru.diff_removed_line(&ru.diff_original, 12),
            "Исходная строка 12, удалена"
        );
        assert_eq!(
            en.diff_added_line(&en.diff_modified, 15),
            "Modified line 15, added"
        );
        assert_eq!(
            ru.diff_added_line(&ru.diff_modified, 15),
            "Изменённая строка 15, добавлена"
        );
        assert_eq!(en.diff_source_line(&en.diff_modified, 7), "Modified line 7");
        assert_eq!(
            ru.diff_source_line(&ru.diff_modified, 7),
            "Изменённая строка 7"
        );
    }
}
