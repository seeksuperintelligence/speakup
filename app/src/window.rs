//! The main window: a sidebar with the three pages and a box for the key and the microphone, and the
//! main panel, a rounded box inset from the window's edges, which holds the page.

pub(crate) mod side;
#[cfg(all(test, feature = "shots"))]
mod a11y_tests;

use crate::{
    app,
    pages::{history::HistoryPage, models::ModelsPage, settings::SettingsPage},
    state,
    assets::{Icon, icon},
    theme::{
        ActiveTheme, FONT, MEDIUM, NAV_GAP, NAV_ITEM, NAV_TOP, PANEL_INSET, PANEL_RADIUS, RADIUS, SIDEBAR, SIDEBAR_SIDE, TOP,
        Theme, u,
    },
    widgets::{SNAPPY, focus_ring, surface},
    window_state::{self, SavedWindow},
};
use gpui::{
    Animation, AnimationExt as _, AnyElement, App, AppContext as _, Bounds, Context, Entity, FocusHandle, Focusable,
    IntoElement, MouseButton, Pixels, Render, Role, SharedString, SpringAnimation, Subscription, Task,
    TitlebarOptions, Window, WindowBackgroundAppearance, WindowBounds, WindowHandle, WindowOptions, div, ease_out_quint,
    point, prelude::*, px, size,
};
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    Models,
    History,
    Settings,
}

impl Section {
    pub const ALL: [Section; 3] = [Section::Models, Section::History, Section::Settings];

    pub fn title(self) -> &'static str {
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
    focus_handle: FocusHandle,
    title_pressed: bool,
    /// Grows when a tab is chosen with the keyboard: a new spring starts at its target, so the highlight jumps.
    jumps: usize,
    /// Takes "Deleted. Undo" away when its time is up.
    undo_ends: Option<Task<()>>,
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
            focus_handle,
            title_pressed: false,
            jumps: 0,
            undo_ends: None,
            saving: None,
            _subs: vec![
                cx.observe(&state::state(cx), |this, state, cx| {
                    let left = state.read(cx).deleted.as_ref().and_then(|deleted| side::UNDO.checked_sub(deleted.at.elapsed()));
                    if let Some(left) = left {
                        this.undo_ends = Some(cx.spawn(async move |this, cx| {
                            cx.background_executor().timer(left).await;
                            this.update(cx, |_, cx| cx.notify()).ok();
                        }));
                    }
                    cx.notify();
                }),
                cx.observe_window_bounds(window, Self::remember_place),
                // The window closed while the menu of inputs was open: nothing else stops its meters.
                cx.on_release(|_, cx| {
                    if !state::state(cx).read(cx).mic_levels.is_empty() {
                        state::act(state::Command::WatchMics(false), cx);
                    }
                }),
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

    /// The same, from the keyboard: the highlight jumps instead of sliding.
    fn jump(&mut self, section: Section, window: &mut Window, cx: &mut Context<Self>) {
        if self.section != section {
            self.jumps += 1;
        }
        self.go(section, window, cx);
    }

    pub fn find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.jump(Section::History, window, cx);
        self.history.update(cx, |history, cx| history.find(window, cx));
    }

    /// After cmd + or cmd -: the traffic lights stay in the middle of the strip, and the smallest
    /// window grows and shrinks with everything else.
    pub fn follow_scale(window: &mut Window, cx: &App) {
        let scale = app::scale(cx);
        window.set_traffic_light_position(traffic_lights(scale));
        crate::mac::set_min_size(window, window_state::MIN_SIZE.0 * scale, window_state::MIN_SIZE.1 * scale);
    }

    /// One item of the sidebar: icon and name. The highlight behind the chosen one is drawn by `nav`.
    fn nav_item(&self, section: Section, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = *cx.theme();
        let selected = self.section == section;
        let color = if selected { theme.text } else { theme.text_2 };
        div()
            .id(section.title())
            .role(Role::Tab)
            .aria_label(section.title())
            .aria_selected(selected)
            .tab_index(0)
            .flex()
            .items_center()
            .gap(u(10.))
            .h(u(NAV_ITEM))
            .px(u(12.))
            .rounded(u(RADIUS))
            .font_weight(MEDIUM)
            .text_color(color)
            .cursor_pointer()
            .hover(move |style| style.text_color(theme.text))
            .focus_visible(focus_ring(&theme))
            .child(icon(section.icon(), 16.).text_color(color))
            .child(section.title())
            // The sidebar moves the window, so the press must not reach it.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            // Also the first click into a window in the background lands here.
            .on_click(cx.listener(move |this, _, window, cx| this.go(section, window, cx)))
    }

    /// The three pages, with a highlight that slides to the chosen one.
    fn nav(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = *cx.theme();
        let index = Section::ALL.iter().position(|section| *section == self.section).unwrap_or(0);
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
                    .h(u(NAV_ITEM))
                    .rounded(u(RADIUS))
                    .bg(theme.nav)
                    .border_1()
                    .border_color(theme.nav_border)
                    .when(!theme.dark, |el| el.shadow(crate::widgets::raised(&theme)))
                    .with_spring(("nav-highlight", self.jumps), SpringAnimation::new(SNAPPY).to(index as f32), move |el, at| {
                        el.top(u(at * (NAV_ITEM + NAV_GAP)))
                    }),
            )
            .children(Section::ALL.map(|section| self.nav_item(section, cx).into_any_element()))
    }

    /// The sidebar: it moves the window, and a double click zooms it as set in System Settings.
    fn sidebar(&self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("sidebar")
            .flex()
            .flex_col()
            .flex_none()
            .justify_between()
            .w(u(SIDEBAR))
            .h_full()
            .px(u(SIDEBAR_SIDE))
            .pt(u(NAV_TOP))
            .pb(u(SIDEBAR_SIDE))
            .child(self.nav(cx))
            .child(
                div()
                    // The menu of inputs opens over the page, and clicks in the box must not move the window.
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(side::talk_box(window, cx)),
            )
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
                    window.titlebar_double_click();
                }
            })
    }

    /// "Deleted. Undo", floating at the bottom of the panel for a few seconds.
    fn undo(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let theme = *cx.theme();
        let state = state::state(cx).read(cx);
        state.deleted.as_ref().filter(|deleted| deleted.at.elapsed() < side::UNDO)?;
        Some(
            div().absolute().left_0().right_0().bottom(u(16.)).flex().justify_center().child(
                surface(cx)
                    // It looks solid, so the row under it gets neither the pointer nor the click.
                    .occlude()
                    .flex()
                    .items_center()
                    .gap(u(4.))
                    .h(u(36.))
                    .pl(u(14.))
                    .pr(u(4.))
                    .text_size(u(13.))
                    .text_color(theme.text_2)
                    .shadow(vec![gpui::BoxShadow {
                        color: theme.shadow,
                        offset: point(px(0.), px(6.)),
                        blur_radius: px(18.),
                        spread_radius: px(0.),
                        inset: false,
                    }])
                    .child("Deleted.")
                    .child(
                        div()
                            .id("undo")
                            .role(Role::Button)
                            .tab_index(0)
                            .flex()
                            .items_center()
                            .h(u(28.))
                            .px(u(10.))
                            .rounded(u(7.))
                            .font_weight(MEDIUM)
                            .text_color(theme.accent_text)
                            .cursor_pointer()
                            .hover(move |style| style.bg(theme.fill_2))
                            .active(move |style| style.bg(theme.well))
                            .focus_visible(focus_ring(&theme))
                            .child("Undo")
                            .on_click(|_, _, cx| state::act(state::Command::UndoDelete, cx)),
                    ),
            ),
        )
    }

    fn page(&self) -> AnyElement {
        match self.section {
            Section::Models => self.models.clone().into_any_element(),
            Section::History => self.history.clone().into_any_element(),
            Section::Settings => self.settings.clone().into_any_element(),
        }
    }
}

/// Where the traffic lights go at a scale: 20 from the left, centred 26 from the top. They are 14 high.
fn traffic_lights(scale: f32) -> gpui::Point<Pixels> {
    point(px((20. * scale - 1.).round()), px((TOP * scale / 2. - 7.).round()))
}

impl Render for MainWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = *cx.theme();
        let title = self.section.title();
        div()
            .id("main")
            .track_focus(&self.focus_handle)
            .key_context("Main")
            .size_full()
            .flex()
            .bg(theme.window_bg)
            .font_family(FONT)
            .text_color(theme.text)
            .text_size(u(15.))
            .line_height(u(20.))
            .on_action(cx.listener(|this, _: &app::GoModels, window, cx| this.jump(Section::Models, window, cx)))
            .on_action(cx.listener(|this, _: &app::GoHistory, window, cx| this.jump(Section::History, window, cx)))
            .on_action(cx.listener(|this, _: &app::GoSettings, window, cx| this.jump(Section::Settings, window, cx)))
            .on_action(cx.listener(|this, _: &app::Find, window, cx| this.find(window, cx)))
            .on_action(|_: &app::FocusNext, window, cx| window.focus_next(cx))
            .on_action(|_: &app::FocusPrev, window, cx| window.focus_prev(cx))
            .on_action(|_: &app::Minimize, window, _| window.minimize_window())
            .on_action(|_: &app::CloseWindow, window, _| window.remove_window())
            .child(self.sidebar(window, cx))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .my(u(PANEL_INSET))
                    .mr(u(PANEL_INSET))
                    .bg(theme.bg)
                    .border_1()
                    .border_color(theme.panel_border)
                    .rounded(u(PANEL_RADIUS))
                    // The page scrolls inside; nothing of it may show outside the panel.
                    .overflow_hidden()
                    .child(
                        div().size_full().child(self.page()).with_animation(
                            // A new id for each page starts the fade again.
                            SharedString::from(title),
                            Animation::new(Duration::from_millis(140)).with_easing(ease_out_quint()),
                            |el, t| el.opacity(t),
                        ),
                    )
                    .children(self.undo(cx)),
            )
    }
}

/// Opens the window where it was last time, at the scale that suits its display.
pub fn open(focus: bool, cx: &mut App) -> Task<anyhow::Result<WindowHandle<MainWindow>>> {
    let automatic = |display: Option<gpui::DisplayId>, cx: &App| {
        window_state::automatic_scale(display.and_then(|display| crate::mac::points_per_inch(display, cx)))
    };
    let (display_id, bounds): (_, Bounds<Pixels>) = window_state::restore(
        |display, cx| state::state(cx).read(cx).settings.zoom.unwrap_or_else(|| automatic(display, cx)),
        cx,
    );
    let auto = automatic(display_id.or_else(|| cx.primary_display().map(|display| display.id())), cx);
    cx.set_global(app::AutoScale(auto));
    let scale = app::scale(cx);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        display_id,
        titlebar: Some(TitlebarOptions {
            title: Some("SpeakUp".into()),
            appears_transparent: true,
            traffic_light_position: Some(traffic_lights(scale)),
        }),
        // We drag the window ourselves; AppKit then does not hold back clicks near the top edge.
        app_owns_titlebar_drag: true,
        window_min_size: Some(size(px(window_state::MIN_SIZE.0 * scale), px(window_state::MIN_SIZE.1 * scale))),
        window_background: WindowBackgroundAppearance::Opaque,
        focus,
        ..Default::default()
    };
    cx.open_window(options, move |window, cx| cx.new(|cx| MainWindow::new(window, cx)))
}
