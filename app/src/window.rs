//! The main window: our own title bar, the navigation, and one page at a time.

use crate::{
    app,
    assets::{Icon, icon},
    pages::{history::HistoryPage, models::ModelsPage, settings::SettingsPage, welcome::WelcomePage},
    state::{self, Phase},
    theme::{ActiveTheme, MEDIUM, SIDEBAR_WIDTH, Theme, u},
    widgets::{SNAPPY, focus_ring, key_cap},
    window_state::{self, SavedWindow},
};
use gpui::{
    Animation, AnimationExt as _, AnyElement, App, AppContext as _, Bounds, Context, Entity, FocusHandle, Focusable,
    IntoElement, MouseButton, Pixels, Render, Role, SharedString, SpringAnimation, Subscription, Task,
    TitlebarOptions, Window, WindowBackgroundAppearance, WindowBounds, WindowHandle, WindowOptions, div,
    ease_out_quint, point, prelude::*, px, size,
};
use speakup_core::Trigger;
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    Models,
    History,
    Settings,
}

impl Section {
    pub const ALL: [Section; 3] = [Section::Models, Section::History, Section::Settings];

    fn title(self) -> &'static str {
        match self {
            Section::Models => "Models",
            Section::History => "History",
            Section::Settings => "Settings",
        }
    }

    fn icon(self) -> Icon {
        match self {
            Section::Models => Icon::Models,
            Section::History => Icon::History,
            Section::Settings => Icon::Settings,
        }
    }
}

pub struct MainWindow {
    pub section: Section,
    pub models: Entity<ModelsPage>,
    pub history: Entity<HistoryPage>,
    pub settings: Entity<SettingsPage>,
    pub welcome: Entity<WelcomePage>,
    focus_handle: FocusHandle,
    title_pressed: bool,
    saving: Option<Task<()>>,
    _subs: Vec<Subscription>,
}

impl Focusable for MainWindow {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl MainWindow {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus_handle = cx.focus_handle();
        // Something must have the focus, or actions such as cmd-1 have no element to land on.
        window.focus(&focus_handle, cx);
        window.set_rem_size(px(app::rem_size(cx)));
        Self {
            section: Section::Models,
            models: cx.new(|cx| ModelsPage::new(window, cx)),
            history: cx.new(|cx| HistoryPage::new(window, cx)),
            settings: cx.new(|cx| SettingsPage::new(window, cx)),
            welcome: cx.new(|cx| WelcomePage::new(window, cx)),
            focus_handle,
            title_pressed: false,
            saving: None,
            _subs: vec![
                cx.observe(&state::state(cx), |_, _, cx| cx.notify()),
                cx.observe_window_bounds(window, Self::remember_place),
                // Follow the system when it switches between light and dark.
                cx.observe_window_appearance(window, |_, window, cx| {
                    cx.set_global(Theme::for_appearance(window.appearance()));
                    cx.refresh_windows();
                }),
            ],
        }
    }

    /// Fires for every step of a move or resize, so writing waits until it has been still for a moment.
    fn remember_place(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let place = SavedWindow::of(window, cx);
        self.saving = Some(cx.background_spawn({
            let timer = cx.background_executor().timer(Duration::from_millis(300));
            async move {
                timer.await;
                if let Err(error) = place.save() {
                    log::warn!("could not save the window place: {error:#}");
                }
            }
        }));
    }

    pub fn go(&mut self, section: Section, window: &mut Window, cx: &mut Context<Self>) {
        if self.section != section {
            self.section = section;
            // The arrow keys move through the history as soon as it is there.
            let focus = if section == Section::History { self.history.focus_handle(cx) } else { self.focus_handle.clone() };
            window.focus(&focus, cx);
            cx.notify();
        }
    }

    pub fn find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.go(Section::History, window, cx);
        let search = self.history.read(cx).search.focus_handle(cx);
        window.focus(&search, cx);
    }

    fn nav_item(&self, section: Section, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = *cx.theme();
        let selected = self.section == section;
        div()
            .id(section.title())
            .role(Role::Tab)
            .aria_label(section.title())
            .aria_selected(selected)
            .tab_index(0)
            .relative()
            .flex()
            .items_center()
            .gap(u(9.))
            .h(u(NAV_HEIGHT))
            .px(u(10.))
            .rounded(u(10.))
            .font_weight(MEDIUM)
            .text_color(if selected { theme.text } else { theme.text_2 })
            .cursor_pointer()
            .hover(move |style| style.text_color(theme.text))
            .active(move |style| style.opacity(0.7))
            .focus_visible(focus_ring(&theme))
            .child(icon(section.icon(), 16.).text_color(if selected { theme.text } else { theme.text_2 }))
            .child(section.title())
            .on_click(cx.listener(move |this, _, window, cx| this.go(section, window, cx)))
    }

    fn sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = *cx.theme();
        let index = Section::ALL.iter().position(|section| *section == self.section).unwrap_or(0);
        div()
            .flex()
            .flex_col()
            .flex_none()
            .w(u(SIDEBAR_WIDTH))
            .h_full()
            .border_r_1()
            .border_color(theme.sidebar_line)
            .bg(theme.sidebar)
            // Clear of the traffic lights. They do not grow with the zoom, so this is in pixels.
            .pt(px(56.))
            .px(u(8.))
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_col()
                    .gap(u(NAV_GAP))
                    .child(
                        div()
                            .absolute()
                            .left_0()
                            .right_0()
                            .h(u(NAV_HEIGHT))
                            .rounded(u(10.))
                            .bg(theme.selected)
                            .with_spring("nav-highlight", SpringAnimation::new(SNAPPY).to(index as f32), |el, ix| {
                                el.top(u(ix * (NAV_HEIGHT + NAV_GAP)))
                            }),
                    )
                    .children(Section::ALL.map(|section| self.nav_item(section, cx).into_any_element())),
            )
            .child(div().flex_1())
            .child(shortcut_line(cx))
    }

    fn page(&self) -> AnyElement {
        match self.section {
            Section::Models => self.models.clone().into_any_element(),
            Section::History => self.history.clone().into_any_element(),
            Section::Settings => self.settings.clone().into_any_element(),
        }
    }
}

/// The key to hold, at the bottom of the sidebar. It goes down when the real one does.
pub fn shortcut_line(cx: &App) -> impl IntoElement {
    let theme = *cx.theme();
    let state = state::state(cx).read(cx);
    let shortcut = &state.settings.shortcut;
    let listening = matches!(state.phase, Phase::Opening | Phase::Listening { .. });
    let hint = match state.settings.trigger {
        _ if state.in_use().is_none() => "Get a model first",
        Trigger::Hold => "Hold to talk",
        Trigger::Press => "Press to talk",
    };
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(u(10.))
        .h(u(56.))
        .px(u(4.))
        .line_height(u(18.))
        .child(key_cap(shortcut.symbol(), listening, &theme))
        .child(
            div()
                .min_w_0()
                .child(div().font_weight(MEDIUM).truncate().child(SharedString::from(shortcut.label())))
                .child(div().text_color(theme.text_2).truncate().child(hint)),
        )
}

const NAV_HEIGHT: f32 = 32.;
const NAV_GAP: f32 = 2.;

impl Render for MainWindow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = *cx.theme();
        let title = self.section.title();
        let welcome = !state::state(cx).read(cx).settings.welcomed;
        div()
            .id("main")
            .track_focus(&self.focus_handle)
            .key_context("Main")
            .size_full()
            .relative()
            .flex()
            .text_color(theme.text)
            .text_size(u(14.))
            .line_height(u(20.))
            .on_action(cx.listener(|this, _: &app::GoModels, window, cx| this.go(Section::Models, window, cx)))
            .on_action(cx.listener(|this, _: &app::GoHistory, window, cx| this.go(Section::History, window, cx)))
            .on_action(cx.listener(|this, _: &app::GoSettings, window, cx| this.go(Section::Settings, window, cx)))
            .on_action(cx.listener(|this, _: &app::Find, window, cx| this.find(window, cx)))
            .on_action(|_: &app::FocusNext, window, cx| window.focus_next(cx))
            .on_action(|_: &app::FocusPrev, window, cx| window.focus_prev(cx))
            .on_action(|_: &app::Minimize, window, _| window.minimize_window())
            .on_action(|_: &app::CloseWindow, window, _| window.remove_window())
            .when(welcome, |el| el.child(self.welcome.clone()))
            .when(!welcome, |el| {
                el.child(self.sidebar(cx)).child(
                    div().flex_1().min_w_0().h_full().bg(theme.bg).child(
                        div().size_full().child(self.page()).with_animation(
                            // A new id for each page starts the fade again.
                            SharedString::from(title),
                            Animation::new(Duration::from_millis(140)).with_easing(ease_out_quint()),
                            |el, t| el.opacity(t),
                        ),
                    ),
                )
            })
            // The strip that drags the window lies over the top of both columns.
            .child(
                div()
                    .id("title-bar")
                    .absolute()
                    .top_0()
                    .left_0()
                    .w(u(SIDEBAR_WIDTH))
                    .h(px(50.))
                    .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, _| this.title_pressed = true))
                    .on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, _| this.title_pressed = false))
                    .on_mouse_up_out(MouseButton::Left, cx.listener(|this, _, _, _| this.title_pressed = false))
                    .on_mouse_move(cx.listener(|this, _, window, _| {
                        if std::mem::take(&mut this.title_pressed) {
                            window.start_window_move();
                        }
                    }))
                    .on_click(|event, window, _| {
                        if event.click_count() == 2 {
                            window.titlebar_double_click(); // zoom or minimise, as set in System Settings
                        }
                    }),
            )
    }
}

/// Opens the window where it was last time.
pub fn open(focus: bool, cx: &mut App) -> Task<anyhow::Result<WindowHandle<MainWindow>>> {
    let (display_id, bounds): (_, Bounds<Pixels>) = window_state::restore(cx);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        display_id,
        titlebar: Some(TitlebarOptions {
            title: Some("SpeakUp".into()),
            appears_transparent: true,
            traffic_light_position: Some(point(px(20.), px(21.))),
        }),
        // We drag the window ourselves; AppKit then does not hold back clicks near the top edge.
        app_owns_titlebar_drag: true,
        window_min_size: Some(size(px(window_state::MIN_SIZE.0), px(window_state::MIN_SIZE.1))),
        window_background: WindowBackgroundAppearance::Blurred,
        focus,
        ..Default::default()
    };
    cx.open_window(options, move |window, cx| cx.new(|cx| MainWindow::new(window, cx)))
}
