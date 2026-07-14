use crate::app_model::{AppModel, ModelEvent};
use crate::event_handler::{GuiBridgeEvent, GuiEventHandler};
use echo_sdk::client::GatewayStatus;
use gpui::{prelude::FluentBuilder, InteractiveElement as _, Size as GpuiSize, WindowAppearance, *};
use gpui_component::{
    avatar::Avatar,
    badge::Badge,
    button::Button,
    button::ButtonVariants,
    input::{Input, InputEvent, InputState},
    menu::{ContextMenuExt, PopupMenuItem},
    resizable::{h_resizable, resizable_panel},
    scroll::ScrollableElement,
    scroll::ScrollbarHandle,
    spinner::Spinner,
    text::TextView,
    tooltip::Tooltip,
    v_virtual_list,
    VirtualListScrollHandle,
    *,
};
use gpui_component::{theme::{Theme, ThemeMode}, ActiveTheme};
use std::{collections::HashMap, rc::Rc, sync::Arc};
use whispr_core::event_loop::{EventLoop, EventLoopConfig};
use whispr_core::model::{group_reactions, parse_mentions, resolve_mentions, sorted_member_list, RecentEmojis};
use whispr_core::session::SessionStore;

/// Root view.
pub struct WhisprApp {
    app_model: Entity<AppModel>,
    session_store: Arc<SessionStore>,
    tokio_handle: tokio::runtime::Handle,
    // Login form state
    login_identifier_input: Entity<InputState>,
    password_input: Entity<InputState>,
    is_registering: bool,
    display_name_input: Entity<InputState>,
    error_message: Option<String>,
    is_loading: bool,
    // Flow state
    auto_restore_attempted: bool,
    show_login: bool,
    last_display_name: Option<String>,
    // Chat state
    composer_input: Entity<InputState>,
    editing_message_id: Option<String>,
    // Message list
    message_scroll_handle: VirtualListScrollHandle,
    message_item_sizes: Rc<Vec<GpuiSize<Pixels>>>,
    prev_message_count: HashMap<String, usize>,
    jump_to_bottom: bool,
    // Quick switcher
    show_quick_switcher: bool,
    quick_switcher_input: Entity<InputState>,
    // EventLoop
    event_loop_started: bool,
    // Notifications
    window_focused: bool,
    // Reactions
    recent_emojis: RecentEmojis,
    // Theme
    dark_mode: bool,
    // Error state
    send_error: Option<String>,
}

impl WhisprApp {
    pub fn new(
        model: Arc<whispr_core::model::CoreModel>,
        session_store: Arc<SessionStore>,
        tokio_handle: tokio::runtime::Handle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let login_identifier_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("Username or email"));
        let password_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("Password").masked(true));
        let display_name_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("Display name"));
        let composer_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Message #general")
                .multi_line(true)
                .submit_on_enter(true)
        });
        let quick_switcher_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("Search channels..."));

        // Create AppModel entity wrapping CoreModel
        let app_model = cx.new(|_| AppModel::new(model));

        // Re-render WhisprApp whenever AppModel changes
        cx.observe(&app_model, |_, _entity, cx| cx.notify()).detach();

        // Fire desktop notifications for @mentions when window is unfocused
        cx.subscribe(&app_model, |this, _entity, event: &ModelEvent, _cx| {
            match event {
                ModelEvent::MentionReceived { author, channel_id: _, snippet } => {
                    if !this.window_focused {
                        let title = format!("{} mentioned you", author);
                        let body = if snippet.len() > 60 {
                            format!("{}...", &snippet[..60])
                        } else {
                            snippet.clone()
                        };
                        let _ = notify_rust::Notification::new()
                            .summary(&title)
                            .body(&body)
                            .appname("Whispr")
                            .timeout(5000)
                            .show();
                    }
                }
                ModelEvent::DmChannelsUpdated => {
                    // Observe handler re-renders; no local state to update.
                }
                ModelEvent::ActiveGuildChanged => {
                    // Persist last-selected guild
                    let guild_id = this.app_model.read(_cx).active_guild_id();
                    if let Some(cache) = this.app_model.read(_cx).core().cache() {
                        let _ = cache.set_preference("last_guild_id", guild_id.as_deref().unwrap_or(""));
                    }
                }
                ModelEvent::ActiveChannelChanged => {
                    // Persist last-selected channel
                    let channel_id = this.app_model.read(_cx).active_channel_id();
                    if let Some(cache) = this.app_model.read(_cx).core().cache() {
                        let _ = cache.set_preference("last_channel_id", channel_id.as_deref().unwrap_or(""));
                    }
                }
                _ => {}
            }
        })
        .detach();

        // Send message on Enter (Shift+Enter inserts newline — handled by InputState)
        cx.subscribe_in(
            &composer_input,
            window,
            |this, _state, event: &InputEvent, window, cx| {
                if let InputEvent::PressEnter { shift: false, .. } = event {
                    this.send_message(window, cx);
                }
            },
        )
        .detach();

        Self {
            app_model,
            session_store,
            tokio_handle,
            login_identifier_input,
            password_input,
            is_registering: false,
            display_name_input,
            error_message: None,
            is_loading: false,
            auto_restore_attempted: false,
            show_login: true,
            last_display_name: None,
            composer_input,
            editing_message_id: None,
            message_scroll_handle: VirtualListScrollHandle::new(),
            message_item_sizes: Rc::new(Vec::new()),
            prev_message_count: HashMap::new(),
            jump_to_bottom: false,
            show_quick_switcher: false,
            quick_switcher_input,
            event_loop_started: false,
            window_focused: true,
            recent_emojis: RecentEmojis::new(20),
            dark_mode: false,
            send_error: None,
        }
    }

    fn toggle_theme(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.dark_mode = !self.dark_mode;
        let mode = if self.dark_mode { ThemeMode::Dark } else { ThemeMode::Light };
        // Persist preference
        if let Some(cache) = self.app_model.read(cx).core().cache() {
            let value = if self.dark_mode { "dark" } else { "light" };
            let _ = cache.set_preference("theme", value);
        }
        Theme::change(mode, Some(window), cx);
    }

    fn try_auto_restore(&mut self, cx: &mut Context<Self>) {
        let store = self.session_store.clone();
        let core = self.app_model.read(cx).core().clone();
        let app_model = self.app_model.clone();
        let tokio_handle = self.tokio_handle.clone();
        cx.spawn(async move |this, cx| {
            let session = store.restore();
            let ok = match session {
                Ok(Some(session)) => {
                    let display_name = session.display_name.clone();
                    let token = session.token.clone();
                    let identity_id = session.identity_id.clone();
                    core.restore_session(&token, &identity_id);
                    match tokio::task::block_in_place(|| {
                        tokio_handle.block_on(async { core.connect().await })
                    }) {
                        Ok(()) => {
                            this.update(cx, |this, cx| {
                                this.last_display_name = Some(display_name);
                                this.start_event_loop(cx);
                                cx.notify();
                            })
                            .ok();
                            true
                        }
                        Err(_) => false,
                    }
                }
                Ok(None) => false,
                Err(_) => false,
            };

            this.update(cx, |this, cx| {
                this.auto_restore_attempted = true;
                if ok {
                    this.show_login = false;
                    // Sync projection after login
                    app_model.update(cx, |m, cx| m.re_sync_all(cx));
                    // Restore last-selected guild/channel from preferences
                    if let Some(cache) = app_model.read(cx).core().cache() {
                        let last_guild = cache.get_preference("last_guild_id").ok().flatten()
                            .filter(|s| !s.is_empty());
                        let last_channel = cache.get_preference("last_channel_id").ok().flatten()
                            .filter(|s| !s.is_empty());
                        if let Some(gid) = last_guild {
                            this.switch_to_guild(gid, cx);
                        }
                        if let Some(chid) = last_channel {
                            this.switch_to_channel(chid, cx);
                        }
                    }
                }
            })
            .ok();
        })
        .detach();
    }

    /// Spawn the EventLoop and drain task after successful login/session restore.
    fn start_event_loop(&mut self, cx: &mut Context<Self>) {
        if self.event_loop_started {
            return;
        }
        self.event_loop_started = true;

        let app_model = self.app_model.clone();

        let client_arc = self.app_model.read(cx).core().client().clone();
        let (handler, mut rx) = GuiEventHandler::channel();
        let event_loop = EventLoop::new_from_arc(client_arc, handler, EventLoopConfig::default());

        // EventLoop::start() internally calls tokio::spawn — must be
        // called from within a tokio runtime context.
        let _guard = self.tokio_handle.enter();
        event_loop.start();
        drop(_guard);

        // Drain events from the bridge channel into AppModel on the gpui thread
        cx.spawn(async move |_this, cx| {
            while let Some(bridge_event) = rx.recv().await {
                match bridge_event {
                    GuiBridgeEvent::GatewayEvent(e) => {
                        cx.update_entity(&app_model, |m, cx| m.process_event(&e, cx));
                    }
                    GuiBridgeEvent::GatewayStatus(status) => {
                        let mapped = match status {
                            GatewayStatus::Connected => crate::app_model::ConnectionStatus::Connected,
                            GatewayStatus::Disconnected => crate::app_model::ConnectionStatus::Disconnected,
                            GatewayStatus::Reconnecting { attempt } => crate::app_model::ConnectionStatus::Reconnecting { attempt },
                            GatewayStatus::SessionExpired => crate::app_model::ConnectionStatus::SessionExpired,
                        };
                        cx.update_entity(&app_model, |m, cx| m.set_connection_status(mapped, cx));
                    }
                    GuiBridgeEvent::Heartbeat => {}
                }
            }
        })
        .detach();
    }
}

impl Render for WhisprApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Initialize theme based on cached preference or OS preference (once)
        if !cx.has_global::<Theme>() {
            // Check cached preference first
            let cached = self.app_model.read(cx).core().cache()
                .and_then(|c| c.get_preference("theme").ok().flatten());
            let mode = match cached.as_deref() {
                Some("dark") => ThemeMode::Dark,
                Some("light") => ThemeMode::Light,
                _ => match window.appearance() {
                    WindowAppearance::Dark | WindowAppearance::VibrantDark => ThemeMode::Dark,
                    WindowAppearance::Light | WindowAppearance::VibrantLight => ThemeMode::Light,
                },
            };
            self.dark_mode = mode.is_dark();
            Theme::change(mode, Some(window), cx);
        }

        // Track window focus for desktop notification suppression
        self.window_focused = window.is_window_active();

        if !self.auto_restore_attempted {
            self.try_auto_restore(cx);
            self.render_loading(cx).into_any_element()
        } else if self.show_login {
            self.render_login(window, cx).into_any_element()
        } else {
            self.render_main_layout(window, cx).into_any_element()
        }
    }
}

// ── Loading screen ───────────────────────────────────────────────────

impl WhisprApp {
    fn render_loading(&self, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .v_flex()
            .size_full()
            .items_center()
            .justify_center()
            .bg(cx.theme().colors.background)
            .child(Spinner::new().large().color(gpui::blue()))
    }
}

// ── Login sheet ──────────────────────────────────────────────────────

impl WhisprApp {
    fn render_login(&self, _window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let weak_self = cx.entity().downgrade();

        let form = div()
            .v_flex()
            .w(px(380.0))
            .p_5()
            .gap_4()
            .bg(cx.theme().colors.secondary)
            .rounded_lg()
            .shadow_lg()
            .child(
                div()
                    .text_2xl()
                    .font_weight(FontWeight::BOLD)
                    .text_color(cx.theme().colors.foreground)
                    .mb_1()
                    .child("Welcome to Whispr"),
            )
            .child(
                div()
                    .text_sm()
                    .text_color(cx.theme().colors.muted)
                    .mb_1()
                    .child("Connect to your Echo server"),
            );

        // Username
        let form = form.child(
            div()
                .v_flex()
                .gap_1()
                .child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().colors.muted)
                        .font_weight(FontWeight::MEDIUM)
                        .child("Username or email"),
                )
                .child(Input::new(&self.login_identifier_input)),
        );

        // Display name (register only)
        let form = if self.is_registering {
            form.child(
                div()
                    .v_flex()
                    .gap_1()
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().colors.muted)
                            .font_weight(FontWeight::MEDIUM)
                            .child("Display name"),
                    )
                    .child(Input::new(&self.display_name_input)),
            )
        } else {
            form
        };

        // Password
        let form = form.child(
            div()
                .v_flex()
                .gap_1()
                .child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().colors.muted)
                        .font_weight(FontWeight::MEDIUM)
                        .child("Password"),
                )
                .child(Input::new(&self.password_input).mask_toggle()),
        );

        // Error message
        let form = if let Some(ref err) = self.error_message {
            form.child(
                div()
                    .text_sm()
                    .text_color(cx.theme().colors.danger)
                    .p_2()
                    .bg(cx.theme().colors.danger)
                    .rounded_md()
                    .child(err.clone()),
            )
        } else {
            form
        };

        // Submit button
        let button_label = if self.is_registering {
            "Create Account"
        } else {
            "Connect to Echo"
        };

        let form = form.child(
            Button::new("login-btn")
                .primary()
                .label(button_label)
                .w_full()
                .disabled(self.is_loading)
                .on_click({
                    let this = weak_self.clone();
                    move |_event, _window, cx| {
                        if let Some(view) = this.upgrade() {
                            view.update(cx, |this, cx| {
                                this.do_login(cx);
                            });
                        }
                    }
                }),
        );

        // Demo: skip login for testing
        let form = form.child(
            div()
                .h(px(1.0))
                .bg(cx.theme().colors.secondary)
                .my_1(),
        );
        let form = form.child(
            Button::new("demo-btn")
                .label("Continue without server (demo)")
                .w_full()
                .on_click({
                    let this = weak_self.clone();
                    move |_event, _window, cx| {
                        if let Some(view) = this.upgrade() {
                            view.update(cx, |this, cx| {
                                this.show_login = false;
                                cx.notify();
                            });
                        }
                    }
                }),
        );

        // Toggle register/login
        let toggle_text = if self.is_registering {
            "Already have an account? Login"
        } else {
            "Don't have an account? Register"
        };
        let form = form.child(
            Button::new("toggle-register")
                .link()
                .label(toggle_text)
                .on_click({
                    let this = weak_self.clone();
                    move |_event, _window, cx| {
                        if let Some(view) = this.upgrade() {
                            view.update(cx, |this, cx| {
                                this.is_registering = !this.is_registering;
                                this.error_message = None;
                                cx.notify();
                            });
                        }
                    }
                }),
        );

        div()
            .v_flex()
            .size_full()
            .items_center()
            .justify_center()
            .bg(cx.theme().colors.background)
            .child(form)
    }

    fn do_login(&mut self, cx: &mut Context<Self>) {
        let login_identifier = self.login_identifier_input.read(cx).value().to_string();
        let password = self.password_input.read(cx).value().to_string();
        let is_registering = self.is_registering;
        let core = self.app_model.read(cx).core().clone();
        let store = self.session_store.clone();
        let app_model = self.app_model.clone();

        self.is_loading = true;
        self.error_message = None;
        cx.notify();

        let tokio_handle = self.tokio_handle.clone();
        cx.spawn(async move |this, cx| {
            // Bridge: tonic needs a tokio context but SDK types aren't Send.
            // block_in_place expands the thread pool while handle.block_on
            // enters the tokio runtime on this thread.
            let result = tokio::task::block_in_place(|| {
                tokio_handle.block_on(async {
                    if is_registering {
                        let reg = core.register(&login_identifier, &password).await;
                        match reg {
                            Ok(()) => core.login(&login_identifier, &password).await,
                            Err(e) => Err(e),
                        }
                    } else {
                        core.login(&login_identifier, &password).await
                    }
                })
            });

            this.update(cx, |this, cx| {
                match result {
                    Ok(()) => {
                        if let Some(ref session) = core.session() {
                            let _ = store.store(session);
                            this.last_display_name = Some(session.display_name.clone());
                        }
                        this.show_login = false;
                        this.is_loading = false;
                        this.error_message = None;
                        // Start EventLoop and sync projection
                        this.start_event_loop(cx);
                        app_model.update(cx, |m, cx| m.re_sync_all(cx));
                        // Restore last-selected guild/channel from preferences
                        if let Some(cache) = app_model.read(cx).core().cache() {
                            let last_guild = cache.get_preference("last_guild_id").ok().flatten()
                                .filter(|s| !s.is_empty());
                            let last_channel = cache.get_preference("last_channel_id").ok().flatten()
                                .filter(|s| !s.is_empty());
                            if let Some(gid) = last_guild {
                                this.switch_to_guild(gid, cx);
                            }
                            if let Some(chid) = last_channel {
                                this.switch_to_channel(chid, cx);
                            }
                        }
                    }
                    Err(e) => {
                        this.is_loading = false;
                        this.error_message = Some(format!("{}: {}", e.code, e.message));
                        let _ = std::fs::write("/tmp/whispr_error.txt", format!("code={} msg={}", e.code, e.message));
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
}

// ── Main layout (4-panel, with navigation) ──────────────────────────

impl WhisprApp {
    fn render_main_layout(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let channel_id = self.app_model.read(cx).active_channel_id()
            .unwrap_or_else(|| "general".into());
        let channel_name = format!("#{channel_id}");

        // Update composer placeholder to reflect active channel
        self.composer_input.update(cx, |state, cx| {
            state.set_placeholder(format!("Message {channel_name}"), window, cx);
        });

        let layout = div()
            .size_full()
            .flex()
            .flex_col()
            .bg(cx.theme().colors.background)
            .text_color(cx.theme().colors.foreground)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                let ctrl_or_cmd = event.keystroke.modifiers.control || event.keystroke.modifiers.platform;
                // Escape: dismiss quick-switcher, cancel edit mode, or mark channel read
                if event.keystroke.key.as_str() == "escape" {
                    if this.show_quick_switcher {
                        this.show_quick_switcher = false;
                        this.quick_switcher_input.update(cx, |state, cx| state.set_value("", window, cx));
                        cx.notify();
                    } else if this.editing_message_id.is_some() {
                        this.editing_message_id = None;
                        this.composer_input.update(cx, |state, cx| state.set_value("", window, cx));
                    } else {
                        let channel_id = this.app_model.read(cx).active_channel_id()
                            .unwrap_or_else(|| "general".into());
                        this.app_model.update(cx, |m, _cx| m.core().mark_channel_read(&channel_id));
                    }
                }
                // Up: edit last message (only when composer is focused and empty)
                if event.keystroke.key.as_str() == "up"
                    && this.composer_input.read(cx).value().is_empty()
                    && this
                        .composer_input
                        .read(cx)
                        .focus_handle(cx)
                        .is_focused(window)
                {
                    this.edit_last_message(window, cx);
                }
                // Ctrl+K / Cmd+K: quick switcher
                if event.keystroke.key.as_str() == "k" && ctrl_or_cmd {
                    this.show_quick_switcher = true;
                    this.quick_switcher_input
                        .update(cx, |state, cx| state.focus(window, cx));
                    cx.notify();
                }
                // Ctrl+Shift+[ / Ctrl+Shift+]: cycle guilds
                if ctrl_or_cmd && event.keystroke.modifiers.shift
                    && (event.keystroke.key.as_str() == "[" || event.keystroke.key.as_str() == "]")
                {
                    let guilds = this.app_model.read(cx).guilds();
                    if guilds.len() > 1 {
                        let current = this.app_model.read(cx).active_guild_id();
                        let current_idx = current.as_ref()
                            .and_then(|g| guilds.iter().position(|g2| g2.guild_id == *g));
                        let next_idx = if event.keystroke.key.as_str() == "]" {
                            // Next guild
                            current_idx.map(|i| (i + 1) % guilds.len()).unwrap_or(0)
                        } else {
                            // Previous guild
                            current_idx.map(|i| {
                                if i == 0 { guilds.len() - 1 } else { i - 1 }
                            }).unwrap_or(0)
                        };
                        let new_guild_id = guilds[next_idx].guild_id.clone();
                        this.switch_to_guild(new_guild_id, cx);
                    }
                }
                // Ctrl+Tab / Ctrl+Shift+Tab: cycle channels within guild
                if ctrl_or_cmd && event.keystroke.key.as_str() == "tab" {
                    let guild_id = this.app_model.read(cx).active_guild_id();
                    if let Some(gid) = guild_id {
                        let channels = this.app_model.read(cx).channels_for(&gid);
                        if channels.len() > 1 {
                            let current = this.app_model.read(cx).active_channel_id();
                            let current_idx = current.as_ref()
                                .and_then(|c| channels.iter().position(|ch| ch.channel_id == *c));
                            let next_idx = if event.keystroke.modifiers.shift {
                                // Previous channel
                                current_idx.map(|i| {
                                    if i == 0 { channels.len() - 1 } else { i - 1 }
                                }).unwrap_or(0)
                            } else {
                                // Next channel
                                current_idx.map(|i| (i + 1) % channels.len()).unwrap_or(0)
                            };
                            let new_ch = channels[next_idx].channel_id.clone();
                            this.switch_to_channel(new_ch, cx);
                        }
                    }
                }
            }))
            .child(
                div().flex_1().child(
                h_resizable("main-layout")
                    .child(
                        resizable_panel()
                            .size(px(56.0))
                            .size_range(px(48.)..px(72.))
                            .flex_none()
                            .child(self.render_guild_sidebar(cx))
                    )
                    .child(
                        resizable_panel()
                            .size(px(220.0))
                            .size_range(px(150.)..px(350.))
                            .flex_none()
                            .child(self.render_channel_list(cx))
                    )
                    .child(
                        resizable_panel()
                            .child(
                                div()
                                    .flex_1()
                                    .h_full()
                                    .flex()
                                    .flex_col()
                                    .bg(cx.theme().colors.secondary)
                                    .child(self.render_message_list(window, cx))
                                    .child(self.render_composer(&channel_name, cx, window)),
                            )
                    )
                    .child(
                        resizable_panel()
                            .size(px(220.0))
                            .size_range(px(150.)..px(350.))
                            .flex_none()
                            .child(self.render_member_list(cx))
                    )
                )
            )
            .child(self.render_connection_status(cx))
            .child(self.render_send_error(cx));

        // Quick switcher dialog overlay
        if self.show_quick_switcher {
            layout
                .child(self.render_quick_switcher(window, cx))
                .into_any_element()
        } else {
            layout.into_any_element()
        }
    }

    fn render_message_list(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let channel_id = self.app_model.read(cx).active_channel_id()
            .unwrap_or_else(|| "general".into());
        let messages = self.app_model.read(cx).messages_for(&channel_id);

        if messages.is_empty() {
            return div()
                .flex_1()
                .items_center()
                .justify_center()
                .overflow_y_scrollbar()
                .child(
                    div()
                        .text_color(cx.theme().colors.muted)
                        .child("No messages yet. Type below to start chatting."),
                )
                .into_any_element();
        }

        // Detect new messages and auto-scroll if already at bottom
        let prev_count = self
            .prev_message_count
            .get(&channel_id)
            .copied()
            .unwrap_or(0);
        if messages.len() > prev_count {
            // Check if we're at the bottom (offset near end of content)
            let offset = self.message_scroll_handle.offset();
            let content_size = self.message_scroll_handle.content_size();
            // Approximate: if content fits in view or user hasn't scrolled up
            if content_size.height.is_zero()
                || offset.y.abs()
                    < (content_size.height + px(10.0)).max(px(50.0))
            {
                self.message_scroll_handle.scroll_to_bottom();
                self.jump_to_bottom = false;
            } else {
                // User is scrolled up — show jump-to-bottom indicator
                self.jump_to_bottom = true;
            }
        }
        self.prev_message_count
            .insert(channel_id.clone(), messages.len());

        // Estimate item sizes from content
        let item_sizes: Vec<GpuiSize<Pixels>> = messages
            .iter()
            .map(|msg| {
                let line_count = msg.content.lines().count().max(1) as f32;
                let mut estimated_height = px(48.0 + line_count * 18.0);
                if !self.app_model.read(cx).reactions_for(&msg.message_id).is_empty() {
                    estimated_height += px(24.0);
                }
                size(px(0.), estimated_height) // width is ignored by v_virtual_list
            })
            .collect();
        self.message_item_sizes = Rc::new(item_sizes);

        let scroll_handle = self.message_scroll_handle.clone();
        let jump_to_bottom = self.jump_to_bottom;

        div()
            .flex_1()
            .relative()
            .child(
                v_virtual_list(
                    cx.entity().clone(),
                    "message-list",
                    self.message_item_sizes.clone(),
                    move |this, visible_range, _window, _cx| {
                        let ch_id = this.app_model.read(_cx).active_channel_id()
                            .unwrap_or_else(|| "general".into());
                        let msgs = this.app_model.read(_cx).messages_for(&ch_id);

                        visible_range
                            .map(|ix| {
                                msgs.get(ix).map(|msg| {
                                    let author = msg.author_identity_id.clone();
                                    let is_deleted = msg.deleted;
                                    let identity_id = this.app_model.read(_cx).session().map(|s| s.identity_id).unwrap_or_default();
                                    let is_own = msg.author_identity_id == identity_id;
                                    let entity = _cx.entity().clone();
                                    let msg_id = msg.message_id.clone();
                                    let msg_content = msg.content.clone();

                                    div()
                                        .id(format!("msg-{ix}"))
                                        .py_2()
                                        .px_3()
                                        .rounded_md()
                                        .hover(|style| style.bg(_cx.theme().colors.muted))
                                        .group("msg-hover")
                                        .context_menu(move |menu, _window, _cx| {
                                            let menu = menu.separator();
                                            let menu = if is_own {
                                                let e = entity.clone();
                                                let mid = msg_id.clone();
                                                let mc = msg_content.clone();
                                                let menu = menu.item(
                                                    PopupMenuItem::new("Edit")
                                                        .on_click(move |_, window, app| {
                                                            let mid = mid.clone();
                                                            let mc = mc.clone();
                                                            let e = e.clone();
                                                            app.update_entity(&e, move |this, cx| {
                                                                this.editing_message_id = Some(mid);
                                                                this.composer_input.update(cx, |state, cx| {
                                                                    state.set_value(&mc, window, cx);
                                                                });
                                                            });
                                                        })
                                                );
                                                let mid_del = msg_id.clone();
                                                let e_del = entity.clone();
                                                menu.item(
                                                    PopupMenuItem::new("Delete")
                                                        .on_click(move |_, _window, app| {
                                                            let mid = mid_del.clone();
                                                            let e = e_del.clone();
                                                            app.update_entity(&e, move |this, cx| {
                                                                let core = this.app_model.read(cx).core().clone();
                                                                let message_id = mid.clone();
                                                                let tokio_handle = this.tokio_handle.clone();
                                                                cx.spawn(async move |_this, _cx| {
                                                                    let _ = tokio::task::block_in_place(|| {
                                                                        tokio_handle.block_on(async { core.delete_message(&message_id).await })
                                                                    });
                                                                }).detach();
                                                            });
                                                        })
                                                )
                                            } else {
                                                menu
                                            };
                                            let menu = menu.separator();
                                            let mc2 = std::rc::Rc::new(msg_content.clone());
                                            menu.item(
                                                PopupMenuItem::new("Copy Text")
                                                    .on_click(move |_, _window, app| {
                                                        app.write_to_clipboard(ClipboardItem::new_string((*mc2).clone()));
                                                    })
                                            )
                                        })
                                        .child(
                                            div()
                                                .flex()
                                                .flex_row()
                                                .gap_2()
                                                .items_baseline()
                                                .child(
                                                    div()
                                                        .text_sm()
                                                        .font_weight(FontWeight::BOLD)
                                                         .text_color(_cx.theme().colors.foreground)
                                                         .child(author),
                                                )
                                                .child(
                                                    div()
                                                        .text_xs()
                                                        .text_color(_cx.theme().colors.muted)
                                                        .child("now"),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .text_sm()
                                                .mt_1()
                                                .child(if is_deleted {
                                                    div()
                                                        .text_color(_cx.theme().colors.muted)
                                                        .child("[message deleted]")
                                                        .into_any_element()
                                                } else {
                                                    let persona_names = this.app_model.read(_cx).persona_display_names();
                                                    let display_content = resolve_mention_content(&msg.content, &persona_names);
                                                    let edited = msg.revision > 0;
                                                    div()
                                                        .child(
                                                            TextView::markdown(
                                                                format!("msg-md-{ix}"),
                                                                display_content,
                                                            )
                                                        )
                                                        .when(edited, |el| {
                                                            el.child(
                                                                div()
                                                                    .text_xs()
                                                                    .text_color(_cx.theme().colors.muted)
                                                                    .italic()
                                                                    .child(" (edited)")
                                                            )
                                                        })
                                                        .into_any_element()
                                                }),
                                        )
                                        .child(this.render_reactions(msg.message_id.clone(), _cx))
                                        .into_any_element()
                                })
                            })
                            .flatten()
                            .collect()
                    },
                )
                .track_scroll(&scroll_handle)
                .p_4(),
            )
            .when(jump_to_bottom, |parent| {
                parent.child(
                    div()
                        .absolute()
                        .bottom(px(12.0))
                        .right(px(4.0))
                        .child(
                            Button::new("jump-to-bottom")
                                .primary()
                                .label("↓ Jump to bottom")
                                .on_click(cx.listener(
                                    |this, _: &ClickEvent, _window, cx| {
                                        this.message_scroll_handle
                                            .scroll_to_bottom();
                                        this.jump_to_bottom = false;
                                        cx.notify();
                                    },
                                )),
                        ),
                )
            })
            .into_any_element()
    }

    fn render_composer(
        &self,
        _channel_name: &str,
        cx: &mut Context<Self>,
        _window: &mut Window,
    ) -> impl IntoElement {
        let text = self.composer_input.read(cx).value().to_string();
        let text_for_button = text.clone();
        let is_editing = self.editing_message_id.is_some();

        div()
            .h(px(80.0))
            .px_4()
            .py_2()
            .flex()
            .flex_row()
            .items_end()
            .gap_2()
            .bg(cx.theme().colors.background)
            .border_t_1()
            .border_color(cx.theme().colors.border)
            .child(
                div()
                    .flex_1()
                    .h_full()
                    .child(
                        Input::new(&self.composer_input)
                            .appearance(false)
                            .h_full(),
                    ),
            )
            .child(
                div()
                    .pb_1()
                    .child(
                        Button::new("send")
                            .primary()
                            .label(if is_editing { "Save" } else { "Send" })
                            .disabled(text_for_button.trim().is_empty())
                            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                                this.send_message(window, cx);
                            })),
                    ),
            )
    }

    fn send_message(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.composer_input.read(cx).value().trim().to_string();
        if text.is_empty() {
            return;
        }

        // Clear error state from previous attempt
        self.send_error = None;

        // Get Arc<CoreModel> for the async SDK call
        let core = self.app_model.read(cx).core().clone();

        // If editing, send edit; otherwise send new message
        if let Some(message_id) = self.editing_message_id.take() {
            // Clear the composer for edit
            self.composer_input
                .update(cx, |state, cx| state.set_value("", window, cx));
            let tokio_handle = self.tokio_handle.clone();
            cx.spawn(async move |_this, _cx| {
                let result = tokio::task::block_in_place(|| {
                    tokio_handle.block_on(async { core.edit_message(&message_id, &text).await })
                });
                if let Err(e) = result {
                    eprintln!("Edit message failed: {e}");
                }
            })
            .detach();
        } else {
            let app_model = self.app_model.clone();
            let tokio_handle = self.tokio_handle.clone();
            cx.spawn(async move |this, cx| {
                let channel_id = app_model.read_with(cx, |m, _| m.active_channel_id())
                    .unwrap_or_else(|| "general".into());
                let result = tokio::task::block_in_place(|| {
                    tokio_handle.block_on(async { core.send_message(&channel_id, &text).await })
                });
                if let Err(e) = result {
                    this.update(cx, |this, cx| {
                        this.send_error = Some(format!("Send failed — {e}: {text}"));
                        cx.notify();
                    }).ok();
                }
            })
            .detach();
        }
        cx.notify();
    }

    /// Prefill the composer with the last message sent by the current user
    /// for editing. Triggered by the Up arrow key.
    fn edit_last_message(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let channel_id = self.app_model.read(cx).active_channel_id()
            .unwrap_or_else(|| "general".into());
        if let Some((message_id, content)) = self.app_model.read(cx).last_own_message(&channel_id) {
            self.editing_message_id = Some(message_id);
            self.composer_input
                .update(cx, |state, cx| state.set_value(content, window, cx));
            cx.notify();
        }
    }

    // ── Quick switcher ──────────────────────────────────────────────

    fn render_quick_switcher(
        &self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let weak_self = cx.entity().downgrade();
        let query = self.quick_switcher_input.read(cx).value().to_string();

        // Filter channels by query
        let guild_id = self.app_model.read(cx).active_guild_id();
        let channels = guild_id
            .as_ref()
            .map(|g| self.app_model.read(cx).channels_for(g))
            .unwrap_or_default();
        let filtered: Vec<_> = channels
            .iter()
            .filter(|ch| ch.name.to_lowercase().contains(&query.to_lowercase()))
            .collect();

        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .bg(rgba(0x000000))
            .opacity(0.5_f32)
            .flex()
            .items_start()
            .justify_center()
            .pt(px(80.0))
            .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _window, cx| {
                // Click outside closes the switcher
                this.show_quick_switcher = false;
                cx.notify();
            }))
            .child(
                div()
                    .w(px(480.0))
                    .max_h(px(400.0))
                    .bg(cx.theme().colors.secondary)
                    .rounded_lg()
                    .shadow_lg()
                    .v_flex()
                    .overflow_hidden()
                    .on_mouse_down(MouseButton::Left, |_, _, _| {
                        // Prevent click inside dialog from closing
                    })
                    .child(
                        div()
                            .p_3()
                            .border_b_1()
                            .border_color(cx.theme().colors.border)
                            .child(Input::new(&self.quick_switcher_input)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .overflow_y_scrollbar()
                            .p_2()
                            .v_flex()
                            .gap_1()
                            .children(filtered.iter().map(|ch| {
                                let ch_id = ch.channel_id.clone();
                                let ch_name = ch.name.clone();
                                let this = weak_self.clone();

                                Button::new(format!("qs-{ch_id}"))
                                    .link()
                                    .label(format!("# {ch_name}"))
                                    .w_full()
                                    .on_click(move |_event, window, cx| {
                                        if let Some(view) = this.upgrade() {
                                            view.update(cx, |this, cx| {
                                                this.switch_to_channel(ch_id.clone(), cx);
                                                this.show_quick_switcher = false;
                                                // Clear search
                                                this.quick_switcher_input.update(cx, |state, cx| {
                                                    state.set_value("", window, cx)
                                                });
                                            });
                                        }
                                    })
                            })),
                    ),
            )
    }

    // ── Panel helpers ───────────────────────────────────────────────

    fn render_guild_sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let guilds = self.app_model.read(cx).guilds();
        let weak_self = cx.entity().downgrade();
        let is_empty = guilds.is_empty();

        div()
            .w(px(56.0))
            .h_full()
            .bg(cx.theme().colors.secondary)
            .flex()
            .flex_col()
            .items_center()
            .pt_3()
            .gap_2()
            .border_r_1()
            .border_color(cx.theme().colors.secondary)
            .children(
                guilds.iter().map(move |guild| {
                    let id = guild.guild_id.clone();
                    let name = guild.name.clone();
                    let this = weak_self.clone();

                    div()
                        .id(format!("guild-{id}"))
                        .child(
                            Avatar::new()
                                .name(&name)
                                .with_size(px(40.0))
                        )
                        .tooltip(move |window, cx| {
                            Tooltip::new(name.as_str()).build(window, cx)
                        })
                        .cursor_pointer()
                        .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                            if let Some(view) = this.upgrade() {
                                view.update(cx, |this, cx| {
                                    this.switch_to_guild(id.clone(), cx);
                                });
                            }
                        })
                }),
            )
            .child(if is_empty {
                div()
                    .text_xs()
                    .text_color(cx.theme().colors.muted)
                    .pt_2()
                    .child("No guilds")
            } else {
                div()
            })
    }

    fn render_channel_list(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let guild_id = self.app_model.read(cx).active_guild_id();
        let channels = guild_id
            .as_ref()
            .map(|g| self.app_model.read(cx).channels_for(g))
            .unwrap_or_default();
        let dm_channels = self.app_model.read(cx).dm_channels();
        let weak_self = cx.entity().downgrade();

        let guild_label = guild_id
            .as_deref()
            .map(|g| {
                self.app_model
                    .read(cx).guilds()
                    .iter()
                    .find(|g2| g2.guild_id == g)
                    .map(|g2| g2.name.clone())
                    .unwrap_or_else(|| g.to_string())
            })
            .unwrap_or_else(|| "Select a guild".to_string());

        div()
            .w(px(220.0))
            .h_full()
            .bg(cx.theme().colors.background)
            .flex()
            .flex_col()
            .border_r_1()
            .border_color(cx.theme().colors.secondary)
            .child(
                div()
                    .flex_1()
                    .overflow_y_scrollbar()
                    .v_flex()
                    .child(
                        div()
                            .px_3()
                            .pt_4()
                            .pb_2()
                            .text_sm()
                            .font_weight(FontWeight::BOLD)
                            .text_color(cx.theme().colors.foreground)
                            .child("Direct Messages"),
                    )
                    .child(
                        div()
                            .px_2()
                            .children(dm_channels.iter().map({
                                let weak_self = weak_self.clone();
                                move |ch| {
                                    let ch_id = ch.channel_id.clone();
                                    let name = ch.name.clone();
                                    let this = weak_self.clone();

                                    Button::new(format!("dm-{ch_id}"))
                                        .link()
                                        .label(name)
                                        .w_full()
                                        .on_click(move |_event, _window, cx| {
                                            if let Some(view) = this.upgrade() {
                                                view.update(cx, |this, cx| {
                                                    this.switch_to_channel(ch_id.clone(), cx);
                                                });
                                            }
                                        })
                                }
                            })),
                    )
                    .child(
                        div()
                            .px_3()
                            .pt_4()
                            .pb_2()
                            .text_sm()
                            .font_weight(FontWeight::BOLD)
                            .text_color(cx.theme().colors.foreground)
                            .child(guild_label),
                    )
                    .child(
                        div()
                            .px_2()
                            .children(channels.iter().map({
                                let weak_self = weak_self.clone();
                                move |ch| {
                                    let ch_id = ch.channel_id.clone();
                                    let name = ch.name.clone();
                                    let topic = ch.topic.clone();
                                    let this = weak_self.clone();

                                    Button::new(format!("ch-{ch_id}"))
                                        .link()
                                        .label(format!("# {name}"))
                                        .w_full()
                                        .tooltip(if topic.is_empty() { name.clone() } else { topic })
                                        .on_click(move |_event, _window, cx| {
                                            if let Some(view) = this.upgrade() {
                                                view.update(cx, |this, cx| {
                                                    this.switch_to_channel(ch_id.clone(), cx);
                                                });
                                            }
                                        })
                                }
                            })),
                    ),
            )
            .child(
                div()
                    .px_3()
                    .py_2()
                    .border_t_1()
                    .border_color(cx.theme().colors.border)
                    .child({
                        let weak_self = cx.entity().downgrade();
                        let dark_mode = self.dark_mode;
                        let label = if dark_mode { "☀ Light Mode" } else { "🌙 Dark Mode" };
                        Button::new("theme-toggle")
                            .link()
                            .label(label)
                            .on_click(move |_event, window, cx| {
                                if let Some(view) = weak_self.upgrade() {
                                    view.update(cx, |this, cx| {
                                        this.toggle_theme(window, cx);
                                    });
                                }
                            })
                    }),
            )
    }

    fn render_connection_status(&self, cx: &mut Context<Self>) -> impl IntoElement {
        use crate::app_model::ConnectionStatus;
        let status = self.app_model.read(cx).connection_status();
        let (text, color) = match status {
            ConnectionStatus::Disconnected => ("Disconnected".into(), cx.theme().colors.muted),
            ConnectionStatus::Connecting => ("Connecting...".into(), cx.theme().colors.muted),
            ConnectionStatus::Connected => ("Connected".into(), cx.theme().colors.muted),
            ConnectionStatus::Reconnecting { attempt } => (
                format!("Reconnecting (attempt {attempt})..."),
                cx.theme().colors.secondary_foreground,
            ),
            ConnectionStatus::SessionExpired => (
                "Session expired — please re-login".into(),
                cx.theme().colors.danger,
            ),
        };
        div()
            .px_3()
            .py_1()
            .text_xs()
            .border_t_1()
            .border_color(cx.theme().colors.border)
            .text_color(color)
            .child(text)
    }

    fn render_send_error(&self, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(ref error) = self.send_error {
            div()
                .px_3()
                .py_1()
                .text_xs()
                .bg(cx.theme().colors.danger)
                .text_color(gpui::white())
                .child(error.clone())
        } else {
            div()
        }
    }

    fn render_member_list(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let guild_id = self.app_model.read(cx).active_guild_id();
        let active_channel_id = self.app_model.read(cx).active_channel_id();
        let weak_self = cx.entity().downgrade();

        let header = "Members";
        let mut entries: Vec<AnyElement> = Vec::new();

        if let Some(gid) = guild_id {
            let personas = self.app_model.read(cx).personas_for(&gid);
            let personas = sorted_member_list(&personas);
            for p in personas.iter() {
                let identity_id = p.identity_id.clone();
                let name = p.display_name.clone();
                let presence = self.app_model.read(cx).presence_of(&identity_id);
                let badge_color = presence_color(presence.unwrap_or(-1));
                let this = weak_self.clone();

                entries.push(
                    div()
                        .px_3()
                        .py_1()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .child(
                            Badge::new()
                                .dot()
                                .color(badge_color)
                                .child(Avatar::new().name(&name).small())
                        )
                        .child(
                            div()
                                .text_sm()
                                .text_color(cx.theme().colors.muted)
                                .child(name),
                        )
                        .on_mouse_down(MouseButton::Right, move |_event, _window, cx| {
                            if let Some(view) = this.upgrade() {
                                view.update(cx, |this, cx| {
                                    this.open_dm_with(identity_id.clone(), cx);
                                });
                            }
                        })
                        .into_any_element(),
                );
            }
        } else if let Some(ch_id) = active_channel_id {
            let dm_channels = self.app_model.read(cx).dm_channels();
            let label = dm_channels
                .iter()
                .find(|ch| ch.channel_id == ch_id)
                .map(|ch| ch.name.clone())
                .unwrap_or_else(|| "Direct Message".to_string());

            entries.push(
                div()
                    .px_3()
                    .py_1()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .child(
                        Badge::new()
                            .dot()
                            .color(gpui::green())
                            .child(Avatar::new().name(&label).small())
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(cx.theme().colors.muted)
                            .child(label),
                    )
                    .into_any_element(),
            );
        } else {
            entries.push(
                div()
                    .px_3()
                    .py_1()
                    .text_sm()
                    .text_color(cx.theme().colors.muted)
                    .child("No members to display")
                    .into_any_element(),
            );
        }

        div()
            .w(px(220.0))
            .h_full()
            .bg(cx.theme().colors.background)
            .flex()
            .flex_col()
            .border_l_1()
            .border_color(cx.theme().colors.secondary)
            .child(
                div()
                    .px_3()
                    .pt_4()
                    .pb_2()
                    .text_sm()
                    .font_weight(FontWeight::BOLD)
                    .text_color(cx.theme().colors.foreground)
                    .child(header),
            )
            .child(
                div()
                    .flex_1()
                    .overflow_y_scrollbar()
                    .px_2()
                    .children(entries),
            )
    }

    // ── Reactions ─────────────────────────────────────────────────────

    fn render_reactions(
        &mut self,
        message_id: String,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let weak_self = cx.entity().downgrade();
        let reactions = self.app_model.read(cx).reactions_for(&message_id);
        let current_identity_id = self.app_model.read(cx).session()
            .map(|s| s.identity_id.clone())
            .unwrap_or_default();
        let groups = group_reactions(&reactions, &current_identity_id);
        let channel_id = self.app_model.read(cx).active_channel_id()
            .unwrap_or_else(|| "general".into());

        const COMMON_EMOJIS: &[&str] = &[
            "👍", "❤️", "😄", "🎉", "🚀", "👀", "💯", "🔥", "😢", "🤔", "✨", "🙌", "😂", "👏", "💪", "🎊",
        ];

        let msg_id_for_groups = message_id.clone();
        let ch_id_for_groups = channel_id.clone();
        let weak_for_groups = weak_self.clone();

        div()
            .flex()
            .flex_row()
            .gap_1()
            .mt_1()
            .items_center()
            .children(groups.into_iter().map(move |g| {
                let msg_id = msg_id_for_groups.clone();
                let ch_id = ch_id_for_groups.clone();
                let emoji = g.emoji.clone();
                let includes_self = g.includes_self;
                let this = weak_for_groups.clone();

                div()
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .bg(if includes_self { cx.theme().colors.danger } else { cx.theme().colors.border })
                    .border_1()
                    .border_color(if includes_self { cx.theme().colors.danger } else { cx.theme().colors.border })
                    .text_color(cx.theme().colors.foreground)
                    .text_sm()
                    .cursor_pointer()
                                    .child(format!("{} {}", emoji, g.count))
                    .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                        if let Some(view) = this.upgrade() {
                            view.update(cx, |this, cx| {
                                if includes_self {
                                    this.remove_reaction(msg_id.clone(), emoji.clone(), ch_id.clone(), cx);
                                } else {
                                    this.add_reaction(msg_id.clone(), emoji.clone(), ch_id.clone(), cx);
                                }
                            });
                        }
                    })
            }))
            .child(
                div()
                    .invisible()
                    .group_hover("msg-hover", |s| s.visible())
                    .child(
                        popover::Popover::new(format!("emoji-picker-{}", message_id))
                            .anchor(Anchor::BottomLeft)
                            .trigger(
                                Button::new(format!("add-reaction-{}", message_id))
                                    .ghost()
                                    .with_size(gpui_component::Size::XSmall)
                                    .label("+"),
                            )
                            .content({
                                let weak_self = weak_self.clone();
                                let msg_id = message_id.clone();
                                let ch_id = channel_id.clone();
                                move |_state, _window, cx| {
                                    let recent: Vec<String> = if let Some(view) = weak_self.upgrade() {
                                        view.read_with(cx, |this, _| this.recent_emojis.list().to_vec())
                                    } else {
                                        vec![]
                                    };

                                    div()
                                        .w(px(280.0))
                                        .v_flex()
                                        .gap_2()
                                        .bg(cx.theme().colors.secondary)
                                        .rounded_lg()
                                        .p_3()
                                        .when(!recent.is_empty(), |this| {
                                            this.child(
                                                div()
                                                    .flex()
                                                    .flex_row()
                                                    .gap_1()
                                                    .children(recent.iter().map(|emoji| {
                                                        let e = emoji.clone();
                                                        let msg = msg_id.clone();
                                                        let ch = ch_id.clone();
                                                        let this = weak_self.clone();
                                                        div()
                                                            .px_2()
                                                            .py_1()
                                                            .rounded_md()
                                                            .hover(|s| s.bg(cx.theme().colors.border))
                                                            .cursor_pointer()
                                                            .text_lg()
                                                            .child(e.clone())
                                                            .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                                                                if let Some(view) = this.upgrade() {
                                                                    view.update(cx, |this, cx| {
                                                                        this.add_reaction(msg.clone(), e.clone(), ch.clone(), cx);
                                                                    });
                                                                }
                                                            })
                                                    }))
                                            )
                                            .child(
                                                div()
                                                    .h(px(1.0))
                                                    .bg(cx.theme().colors.border)
                                                    .mt_1()
                                                    .mb_1(),
                                            )
                                        })
                                        .child(
                                            div()
                                                .grid()
                                                .grid_cols(6)
                                                .gap_1()
                                                .children(COMMON_EMOJIS.iter().map(|emoji| {
                                                    let e = emoji.to_string();
                                                    let msg = msg_id.clone();
                                                    let ch = ch_id.clone();
                                                    let this = weak_self.clone();
                                                    div()
                                                        .px_2()
                                                        .py_1()
                                                        .rounded_md()
                                                        .hover(|s| s.bg(cx.theme().colors.border))
                                                        .cursor_pointer()
                                                        .text_lg()
                                                        .child(e.clone())
                                                        .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                                                            if let Some(view) = this.upgrade() {
                                                                view.update(cx, |this, cx| {
                                                                    this.add_reaction(msg.clone(), e.clone(), ch.clone(), cx);
                                                                });
                                                            }
                                                        })
                                                })),
                                        )
                                }
                            }),
                    ),
            )
    }

    fn add_reaction(
        &mut self,
        message_id: String,
        emoji: String,
        channel_id: String,
        cx: &mut Context<Self>,
    ) {
        let core = self.app_model.read(cx).core().clone();
        let persona_id = self.app_model.read(cx).session()
            .map(|s| s.identity_id.clone())
            .unwrap_or_default();

        self.recent_emojis.record(&emoji);

        let tokio_handle = self.tokio_handle.clone();
        cx.spawn(async move |this, cx| {
            let _ = tokio::task::block_in_place(|| {
                tokio_handle.block_on(async {
                    core.add_reaction(&message_id, &persona_id, &emoji, &channel_id).await
                })
            });
            this.update(cx, |_, cx| {
                cx.notify();
            }).ok();
        }).detach();
    }

    fn remove_reaction(
        &mut self,
        message_id: String,
        emoji: String,
        channel_id: String,
        cx: &mut Context<Self>,
    ) {
        let core = self.app_model.read(cx).core().clone();
        let persona_id = self.app_model.read(cx).session()
            .map(|s| s.identity_id.clone())
            .unwrap_or_default();

        let tokio_handle = self.tokio_handle.clone();
        cx.spawn(async move |this, cx| {
            let _ = tokio::task::block_in_place(|| {
                tokio_handle.block_on(async {
                    core.remove_reaction(&message_id, &persona_id, &emoji, &channel_id).await
                })
            });
            this.update(cx, |_, cx| {
                cx.notify();
            }).ok();
        }).detach();
    }

    /// Switch to a channel: update active channel and load messages if needed.
    fn switch_to_channel(&mut self, channel_id: String, cx: &mut Context<Self>) {
        // Check if messages are already loaded for this channel
        let needs_load = self.app_model.read(cx).messages_for(&channel_id).is_empty();
        self.app_model.update(cx, |m, cx| {
            m.set_active_channel(Some(channel_id.clone()), cx);
        });
        // Load messages if the channel had no cached messages
        if needs_load {
            let core = self.app_model.read(cx).core().clone();
            let app_model = self.app_model.clone();
            let tokio_handle = self.tokio_handle.clone();
            let ch_id = channel_id;
            cx.spawn(async move |_this, cx| {
                let _ = tokio::task::block_in_place(|| {
                    tokio_handle.block_on(async {
                        core.load_messages_for_channel(&ch_id, 50).await
                    })
                });
                cx.update_entity(&app_model, |m, cx| {
                    m.sync_channel_messages(&ch_id, cx);
                });
            })
            .detach();
        }
    }

    /// Switch to a guild and select its first channel.
    fn switch_to_guild(&mut self, guild_id: String, cx: &mut Context<Self>) {
        let first_channel = self.app_model.read(cx).channels_for(&guild_id)
            .first()
            .map(|ch| ch.channel_id.clone());
        self.app_model.update(cx, |m, cx| {
            m.set_active_guild(Some(guild_id), cx);
        });
        if let Some(ch_id) = first_channel {
            self.switch_to_channel(ch_id, cx);
        }
    }

    fn open_dm_with(&mut self, identity_id: String, cx: &mut Context<Self>) {
        let handle = self.tokio_handle.clone();
        let core = self.app_model.read(cx).core().clone();
        let identity_ids = vec![identity_id];
        let result = tokio::task::block_in_place(|| {
            handle.block_on(async move {
                core.open_dm(&identity_ids).await
            })
        });
        if let Ok(channel) = result {
            let channel_id = channel.channel_id.clone();
            self.app_model.update(cx, |m, cx| {
                m.refresh_dm_channels(cx);
            });
            self.switch_to_channel(channel_id, cx);
        }
    }
}

// ── Mention helpers ─────────────────────────────────────────────────

/// Resolve @mentions in message content to display names.
///
/// Parses `@identity_id` patterns, looks up display names from
/// cached personas, and returns the content with IDs replaced by
/// display names. If a persona isn't cached, the raw ID is kept.
pub fn resolve_mention_content(content: &str, persona_names: &HashMap<String, String>) -> String {
    let matches = parse_mentions(content);
    if matches.is_empty() {
        return content.to_string();
    }
    let resolved = resolve_mentions(&matches, persona_names);
    let mut result = String::new();
    let mut pos = 0;
    for (m, r) in matches.iter().zip(resolved.iter()) {
        result.push_str(&content[pos..m.start]);
        result.push_str("@**");
        result.push_str(&r.display_name);
        result.push_str("**");
        pos = m.end;
    }
    result.push_str(&content[pos..]);
    result
}

// ── Member list helpers ─────────────────────────────────────────────

/// Map a presence status code to a gpui color.
///
/// | Code | Meaning  | Color  |
/// |------|----------|--------|
/// | 0    | Online   | green  |
/// | 1    | Idle     | yellow |
/// | 2    | DND      | red    |
/// | _    | Offline  | default |
pub fn presence_color(status: i32) -> Hsla {
    match status {
        0 => gpui::green(),
        1 => gpui::yellow(),
        2 => gpui::red(),
        _ => Hsla::default(),
    }
}