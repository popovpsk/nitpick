use std::cell::OnceCell;
use std::path::PathBuf;
use std::rc::Rc;

use gpui::*;
use gpui_component::{Root, TitleBar};

use crate::localization::tr;
use crate::settings_view::{SettingsSection, SettingsView};
use crate::workspace::{CloseWindow, ShowSettings};

pub struct Opener {
    pub window: WindowId,
    pub display: Option<DisplayId>,
    pub repo: Option<PathBuf>,
}

impl Opener {
    pub fn of(window: &Window, repo: Option<PathBuf>, cx: &App) -> Self {
        Self {
            window: window.window_handle().window_id(),
            display: window.display(cx).map(|display| display.id()),
            repo,
        }
    }
}

struct PendingOpen {
    owner: Option<WindowId>,
    repo: Option<PathBuf>,
    section: Option<SettingsSection>,
    repo_dirty: bool,
    section_after_build: Option<SettingsSection>,
    activate: bool,
}

#[derive(Default)]
struct SettingsWindow {
    open: Option<(WindowHandle<Root>, WeakEntity<SettingsView>)>,
    opening: Option<PendingOpen>,
    owner: Option<WindowId>,
}

impl Global for SettingsWindow {}

pub fn init(cx: &mut App) {
    cx.on_action(|_: &ShowSettings, cx| {
        let opener = cx.active_window().and_then(|handle| {
            let id = handle.window_id();
            let repo = crate::window_registry::repo_of(id, cx)?;
            Some(Opener {
                window: id,
                display: None,
                repo,
            })
        });
        cx.defer(move |cx| open(opener, None, cx));
    });
    cx.on_action(|_: &CloseWindow, cx| {
        if let Some(handle) = cx.active_window() {
            cx.defer(move |cx| {
                let _ = handle.update(cx, |_, window, _| window.remove_window());
            });
        }
    });
}

pub fn open(opener: Option<Opener>, section: Option<SettingsSection>, cx: &mut App) {
    if let Some((handle, view)) = cx.default_global::<SettingsWindow>().open.clone()
        && let Some(view) = view.upgrade()
    {
        let repo = opener.as_ref().map(|o| o.repo.clone());
        let shown = handle.update(cx, |_, window, cx| {
            view.update(cx, |view, cx| {
                if let Some(repo) = repo {
                    view.set_repository(repo, window, cx);
                }
                if let Some(section) = section {
                    view.reveal(section, cx);
                }
            });
            window.activate_window();
            let focus = view.focus_handle(cx);
            window.focus(&focus, cx);
        });
        if shown.is_ok() {
            if let Some(opener) = opener {
                cx.global_mut::<SettingsWindow>().owner = Some(opener.window);
            }
            return;
        }
    }
    let display = opener.as_ref().and_then(|o| o.display);
    let owner = opener.as_ref().map(|o| o.window);
    let repo = opener.and_then(|o| o.repo);
    let state = cx.default_global::<SettingsWindow>();
    state.open = None;
    state.owner = None;
    if let Some(pending) = state.opening.as_mut() {
        if let Some(owner) = owner {
            pending.owner = Some(owner);
            pending.repo = repo;
            pending.repo_dirty = true;
        }
        if let Some(section) = section {
            pending.section = Some(section);
            pending.section_after_build = Some(section);
        }
        pending.activate = true;
        return;
    }
    state.opening = Some(PendingOpen {
        owner,
        repo,
        section,
        repo_dirty: false,
        section_after_build: None,
        activate: false,
    });
    let options = window_options(display, cx);
    let created: Rc<OnceCell<WeakEntity<SettingsView>>> = Rc::new(OnceCell::new());
    let created_in_builder = created.clone();
    let task = cx.open_window(options, move |window, cx| {
        let (repo, section) = match cx.default_global::<SettingsWindow>().opening.as_mut() {
            Some(pending) => {
                pending.repo_dirty = false;
                pending.section_after_build = None;
                pending.activate = false;
                (pending.repo.clone(), pending.section)
            }
            None => (None, None),
        };
        let view = cx.new(|cx| {
            let mut view = SettingsView::new(window, cx);
            view.set_repository(repo, window, cx);
            if let Some(section) = section {
                view.reveal(section, cx);
            }
            view
        });
        let focus = view.focus_handle(cx);
        window.focus(&focus, cx);
        let _ = created_in_builder.set(view.downgrade());
        cx.new(|cx| Root::new(view, window, cx))
    });
    cx.spawn(async move |cx| {
        let result = task.await;
        cx.update(|cx| {
            let pending = cx.default_global::<SettingsWindow>().opening.take();
            match (result, created.get().cloned()) {
                (Ok(handle), Some(weak)) => {
                    let state = cx.global_mut::<SettingsWindow>();
                    state.open = Some((handle, weak.clone()));
                    state.owner = pending.as_ref().and_then(|p| p.owner);
                    if let Some(pending) = pending
                        && (pending.repo_dirty
                            || pending.section_after_build.is_some()
                            || pending.activate)
                        && let Some(view) = weak.upgrade()
                    {
                        let _ = handle.update(cx, |_, window, cx| {
                            if pending.repo_dirty || pending.section_after_build.is_some() {
                                view.update(cx, |view, cx| {
                                    if pending.repo_dirty {
                                        view.set_repository(pending.repo, window, cx);
                                    }
                                    if let Some(section) = pending.section_after_build {
                                        view.reveal(section, cx);
                                    }
                                });
                            }
                            if pending.activate {
                                window.activate_window();
                                let focus = view.focus_handle(cx);
                                window.focus(&focus, cx);
                            }
                        });
                    }
                }
                (Err(err), _) => log::error!("opening the settings window: {err}"),
                _ => {}
            }
        });
    })
    .detach();
}

pub fn repository_changed(window: WindowId, repo: Option<PathBuf>, cx: &mut App) {
    if !cx.has_global::<SettingsWindow>() {
        return;
    }
    let state = cx.global_mut::<SettingsWindow>();
    if let Some(pending) = state.opening.as_mut()
        && pending.owner == Some(window)
    {
        pending.repo = repo;
        pending.repo_dirty = true;
        return;
    }
    if state.owner != Some(window) {
        return;
    }
    let Some((handle, view)) = state.open.clone() else {
        return;
    };
    let Some(view) = view.upgrade() else {
        return;
    };
    let _ = handle.update(cx, |_, window, cx| {
        view.update(cx, |view, cx| view.set_repository(repo, window, cx));
    });
}

fn window_options(display: Option<DisplayId>, cx: &mut App) -> WindowOptions {
    let bounds = Bounds::centered(display, size(px(900.0), px(720.0)), cx);
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        window_min_size: Some(size(px(640.0), px(420.0))),
        titlebar: Some(TitlebarOptions {
            title: Some(tr().settings.clone()),
            ..TitleBar::title_bar_options()
        }),
        app_owns_titlebar_drag: true,
        app_id: Some("nitpick".into()),
        display_id: display,
        kind: WindowKind::Floating,
        tabbing_identifier: None,
        #[cfg(target_os = "linux")]
        window_background: WindowBackgroundAppearance::Transparent,
        #[cfg(target_os = "linux")]
        window_decorations: Some(WindowDecorations::Client),
        ..Default::default()
    }
}
