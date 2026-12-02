//! git-rune — A blazing-fast native Rune recreation of GitHub Desktop 3.6.3.

mod changes;
mod dialogs;
mod diff_view;
mod foldouts;
mod history;
mod icons;
mod state;
mod theme;
mod toolbar;
mod worker;

use git_core::*;
use rune::{
    AppSpec, Cursor, Cx, Drag, El, Key, KeyEvent, Phase, Transition, Tx, Waker, col, el, row,
    text,
};

use crate::state::{
    AppState, BgCommand, ContextMenuAction, Dialog, Foldout, MergeDialogMode, SettingsTab,
    SidebarTab,
};
use crate::theme::{
    FONT_SM_SEMIBOLD, FONT_UI_SEMIBOLD, HOVER_IN, HOVER_OUT, SIDEBAR_MAX_W, SIDEBAR_MIN_W,
    SPRING_TAB, TAB_BAR_HEIGHT,
};

type SceneEntry = (&'static str, fn(&mut AppState));

const SCENES: &[SceneEntry] = &[
    ("changes-dark", |s| s.load_demo_fixture(true)),
    ("changes-light", |s| s.load_demo_fixture(false)),
    ("split-diff", |s| {
        s.load_demo_fixture(true);
        s.store.prefs.diff_mode = DiffLayoutMode::Split;
    }),
    ("history-dark", |s| {
        s.load_demo_fixture(true);
        s.active_tab = SidebarTab::History;
    }),
    ("repo-foldout", |s| {
        s.load_demo_fixture(true);
        s.foldout = Foldout::Repositories;
    }),
    ("branch-foldout", |s| {
        s.load_demo_fixture(true);
        s.foldout = Foldout::Branches;
    }),
    ("worktree-foldout", |s| {
        s.load_demo_fixture(true);
        s.foldout = Foldout::Worktrees;
    }),
    ("no-changes", |s| {
        s.load_demo_fixture(true);
        s.status.files.clear();
        s.active_change_path = None;
        s.active_diff = None;
    }),
    ("conflicts", |s| {
        s.load_demo_fixture(true);
        s.status.operation = RepoOperationState::Merging {
            source_branch: Some("main".into()),
            conflicts: vec![
                ConflictFile {
                    path: "apps/desktop/src/diff_view.rs".into(),
                    conflict_markers: 3,
                    our_status: "modified".into(),
                    their_status: "modified".into(),
                },
                ConflictFile {
                    path: "crates/git-core/src/diff.rs".into(),
                    conflict_markers: 1,
                    our_status: "modified".into(),
                    their_status: "modified".into(),
                },
            ],
        };
        s.banner = state::Banner::OperationInProgress {
            title: "Merge in progress".into(),
            subtitle: "Resolve 2 conflicted files before committing the merge.".into(),
            conflict_count: 2,
        };
        s.dialog = Dialog::MergeConflicts;
    }),
    ("settings", |s| {
        s.load_demo_fixture(true);
        s.dialog = Dialog::Preferences { tab: SettingsTab::Appearance };
    }),
    ("stash-diff", |s| {
        s.load_demo_fixture(true);
        s.viewing_stash = true;
        s.active_stash_file = Some("apps/desktop/src/theme.rs".into());
    }),
    ("shortcuts", |s| {
        s.load_demo_fixture(true);
        s.dialog = Dialog::KeyboardShortcuts;
    }),
];

fn init() -> AppState {
    AppState::new_empty()
}

fn setup(s: &mut AppState, waker: Waker) {
    if !s.fixture_mode {
        worker::start_worker(s, waker);
        let initial_path = rune::extra_args()
            .first()
            .map(std::path::PathBuf::from)
            .or_else(|| std::env::current_dir().ok());
        s.send_bg(BgCommand::BootstrapApp { initial_path });
    }
}

fn poll(s: &mut AppState, t: f64, tx: &mut Tx) -> bool {
    worker::drain_events(s, t, tx)
}

fn on_key(s: &mut AppState, key: &KeyEvent, tx: &mut Tx) -> bool {
    let cmd = key.mods.cmd || key.mods.ctrl;
    let shift = key.mods.shift;
    match &key.key {
        Key::Escape => s.close_overlays(),
        Key::Text(t_str) if cmd && t_str.len() == 1 => match t_str.chars().next().unwrap_or(' ').to_ascii_lowercase() {
            '1' => {
                s.set_tab(SidebarTab::Changes);
                true
            }
            '2' => {
                s.set_tab(SidebarTab::History);
                true
            }
            't' => {
                s.toggle_foldout(Foldout::Repositories);
                true
            }
            'b' => {
                s.toggle_foldout(Foldout::Branches);
                true
            }
            'w' if shift => {
                if !s.worktrees.is_empty() {
                    s.toggle_foldout(Foldout::Worktrees);
                }
                true
            }
            'n' if shift => {
                s.modal_field_1.clear();
                s.dialog = Dialog::CreateBranch { from_commit: None, use_default_branch: false };
                true
            }
            'n' => {
                s.execute_context_action(ContextMenuAction::OpenCreateRepoDialog);
                true
            }
            'o' if shift => {
                s.execute_context_action(ContextMenuAction::OpenCloneDialog);
                true
            }
            'o' => {
                s.execute_context_action(ContextMenuAction::OpenAddLocalDialog);
                true
            }
            'p' if shift => {
                s.execute_context_action(ContextMenuAction::PullOrigin);
                true
            }
            'p' => {
                if let Some(repo_path) = s.active_repo_path() {
                    let branch = s.current_branch_name().to_string();
                    let set_upstream = s.status.upstream.is_none();
                    s.send_bg(BgCommand::Push {
                        repo_path,
                        branch,
                        set_upstream,
                        force_with_lease: false,
                    });
                }
                true
            }
            'f' if shift => {
                s.execute_context_action(ContextMenuAction::FetchOrigin);
                true
            }
            'f' => {
                if s.active_tab == SidebarTab::Changes {
                    s.show_changes_filter = !s.show_changes_filter;
                    if !s.show_changes_filter {
                        s.changes_filter.clear();
                    }
                }
                true
            }
            'm' if shift => {
                s.merge_preview = None;
                s.dialog = Dialog::MergeOrRebase {
                    mode: MergeDialogMode::Merge,
                    selected_branch: None,
                };
                true
            }
            'g' if shift => {
                s.execute_context_action(ContextMenuAction::ViewRepoOnGitHub);
                true
            }
            'a' if shift => {
                if let (Some(p), Some(ed)) = (s.active_repo_path(), s.selected_editor().cloned())
                    && let Err(err) = persist::open_in_editor(&ed, &p) {
                        s.push_toast(format!("Open failed: {err}"), true);
                    }
                true
            }
            's' if shift => {
                s.execute_context_action(ContextMenuAction::StashAllChanges);
                true
            }
            ',' => {
                s.dialog = Dialog::Preferences { tab: SettingsTab::Accounts };
                true
            }
            '/' | '?' => {
                s.dialog = Dialog::KeyboardShortcuts;
                true
            }
            'z' if !shift => {
                if s.undo_commit.is_some() && s.active_tab == SidebarTab::Changes {
                    s.execute_context_action(ContextMenuAction::UndoCommit);
                    return true;
                }
                false
            }
            _ => false,
        },
        Key::Enter if cmd => {
            if s.active_tab == SidebarTab::Changes && s.can_commit() {
                s.trigger_commit();
                let _ = tx;
                return true;
            }
            false
        }
        Key::Text(t_str) if key.mods.ctrl && t_str == "`" => {
            if let (Some(p), Some(sh)) = (s.active_repo_path(), s.selected_shell().cloned())
                && let Err(err) = persist::open_in_shell(&sh, &p) {
                    s.push_toast(format!("Open terminal failed: {err}"), true);
                }
            true
        }
        _ => false,
    }
}

fn sidebar_tab_bar(s: &AppState, t: &theme::GitTheme) -> El {
    let changes_selected = s.active_tab == SidebarTab::Changes;
    let history_selected = s.active_tab == SidebarTab::History;
    let count = s.status.files.len();

    let tab_item = |key: &str, label: &str, badge: Option<usize>, selected: bool, target: SidebarTab| -> El {
        let mut inner = row()
            .center()
            .gap(6.0)
            .child(
                text(label)
                    .font(if selected { FONT_UI_SEMIBOLD } else { theme::FONT_UI })
                    .color(if selected { t.text } else { t.text_secondary }),
            );
        if let Some(n) = badge
            && n > 0 {
                inner = inner.child(
                    row()
                        .h(16.0)
                        .px(6.0)
                        .center()
                        .radius(8.0)
                        .fill(t.tab_count_bg)
                        .child(text(n.to_string()).font(FONT_SM_SEMIBOLD).color(t.text)),
                );
            }
        let bar = el()
            .key(format!("{key}-bar"))
            .w_full()
            .h(if selected { 3.0 } else { 0.0 })
            .fill(t.tab_active_bar)
            .motion(SPRING_TAB);

        col()
            .key(key)
            .grow(1.0)
            .h(TAB_BAR_HEIGHT)
            .fill(t.tab_bg)
            .hover_fill(t.tab_hover_bg)
            .hover_motion(HOVER_IN, HOVER_OUT)
            .cursor(Cursor::Pointer)
            .on_press(move |s: &mut AppState| s.set_tab(target))
            .child(row().grow(1.0).w_full().center().child(inner))
            .child(bar)
    };

    row()
        .key("sidebar-tab-bar")
        .w_full()
        .h(TAB_BAR_HEIGHT)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.border)
        .child(tab_item("tab-changes", "Changes", Some(count), changes_selected, SidebarTab::Changes))
        .child(theme::v_divider(t))
        .child(tab_item("tab-history", "History", None, history_selected, SidebarTab::History))
}

fn empty_no_repositories(t: &theme::GitTheme) -> El {
    col()
        .key("no-repositories")
        .w_full()
        .grow(1.0)
        .center()
        .gap(16.0)
        .fill(t.bg)
        .child(rune::icon(&icons::REPO, 44.0).color(t.text_muted))
        .child(text("Let's get started!").font(theme::FONT_LG).color(t.text))
        .child(
            text("Add a local Git repository, clone one from GitHub, or create a new repository.")
                .font(theme::FONT_UI)
                .color(t.text_secondary),
        )
        .child(
            row()
                .gap(10.0)
                .child(theme::primary_button(
                    t,
                    "empty-clone",
                    "Clone a repository…",
                    true,
                    |s: &mut AppState, _| s.execute_context_action(ContextMenuAction::OpenCloneDialog),
                ))
                .child(theme::secondary_button(
                    t,
                    "empty-create",
                    "Create a new repository…",
                    true,
                    |s: &mut AppState, _| s.execute_context_action(ContextMenuAction::OpenCreateRepoDialog),
                ))
                .child(theme::secondary_button(
                    t,
                    "empty-add",
                    "Add an existing repository…",
                    true,
                    |s: &mut AppState, _| s.execute_context_action(ContextMenuAction::OpenAddLocalDialog),
                )),
        )
}

fn view(s: &AppState, cx: &mut Cx<AppState>) -> El {
    let t = s.theme();
    let inset = cx.titlebar_inset();

    let top_bar = toolbar::view(s, &t, inset);

    let main_body = if s.selected_repo().is_none() {
        empty_no_repositories(&t)
    } else {
        let dir = if s.tab_direction >= 0 { 18.0 } else { -18.0 };
        let tab_transition = Transition::offset(dir, 0.0).combined(Transition::opacity());

        let sidebar_content = match s.active_tab {
            SidebarTab::Changes => changes::sidebar(s, &t)
                .key("sidebar-changes-pane")
                .transition(tab_transition)
                .transition_motion(SPRING_TAB, SPRING_TAB),
            SidebarTab::History => history::sidebar(s, &t)
                .key("sidebar-history-pane")
                .transition(tab_transition)
                .transition_motion(SPRING_TAB, SPRING_TAB),
        };

        let sidebar = col()
            .key("repository-sidebar")
            .w(s.sidebar_width)
            .h_full()
            .shrink()
            .fill(t.box_bg)
            .border_sides([0.0, 1.0, 0.0, 0.0], t.border)
            .clip_rounded(0.0)
            .child(sidebar_tab_bar(s, &t))
            .child(sidebar_content.grow(1.0).min_h(0.0).w_full());

        let resize_handle = el()
            .key("sidebar-resize-grip")
            .w(4.0)
            .h_full()
            .cursor(Cursor::ResizeColumn)
            .hover_fill(t.accent.alpha(0.35))
            .on_drag(|s: &mut AppState, drag: &mut Drag, tx: &mut Tx| {
                match drag.phase {
                    Phase::Down => s.dragging_sidebar_resize = true,
                    Phase::Move => {
                        let next = (drag.x).clamp(SIDEBAR_MIN_W, SIDEBAR_MAX_W);
                        if (next - s.sidebar_width).abs() > 0.5 {
                            s.sidebar_width = next;
                            tx.instant();
                        }
                    }
                    Phase::Up => {
                        s.dragging_sidebar_resize = false;
                        s.store.prefs.sidebar_width = s.sidebar_width.round() as u32;
                        s.save_prefs();
                    }
                }
            });

        let right_pane = match s.active_tab {
            SidebarTab::Changes => {
                if s.viewing_stash || !s.status.files.is_empty() {
                    diff_view::changes_diff_pane(s, &t)
                } else {
                    changes::no_changes_view(s, &t)
                }
            }
            SidebarTab::History => history::detail_pane(s, &t),
        };

        row()
            .key("repository-body")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .fill(t.bg)
            .child(sidebar)
            .child(resize_handle)
            .child(right_pane.grow(1.0).min_w(0.0).h_full())
    };

    let mut shell = col()
        .key("app-shell")
        .w_full()
        .h_full()
        .fill(t.bg)
        .child(top_bar);

    if let Some(banner) = dialogs::banner_view(s, &t) {
        shell = shell.child(banner);
    }
    shell = shell.child(main_body);

    let mut root = el()
        .key("git-rune-root")
        .w_full()
        .h_full()
        .fill(t.bg)
        .child(shell);

    if let Some(foldout) = foldouts::view(s, &t, inset) {
        root = root.child(foldout);
    }
    if let Some(dialog) = dialogs::dialog_overlay(s, &t) {
        root = root.child(dialog);
    }
    if let Some(menu) = dialogs::context_menu_overlay(s, &t) {
        root = root.child(menu);
    }
    if let Some(toasts) = dialogs::toast_overlay(s, &t) {
        root = root.child(toasts);
    }

    root
}

fn main() {
    rune::set_app_id("ly.anoma.github-runetop");
    let spec = AppSpec::<AppState> {
        min_size: Some((900.0, 580.0)),
        scenes: SCENES,
        fonts: rune_theme_opencode::FONTS,
        families: rune_theme_opencode::FAMILIES,
        setup: Some(setup),
        poll: Some(poll),
        on_key: Some(on_key),
        ..AppSpec::new("GitHub Runetop", (1280.0, 820.0), init, view)
    };
    rune::run(spec);
}
