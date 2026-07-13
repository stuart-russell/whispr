use echo_proto::echo::messaging::v1::{Channel, Guild, Message, Persona};
use echo_sdk::client::{EchoEvent, SessionInfo};
use gpui::{Context, EventEmitter};
use std::collections::HashMap;
use std::sync::Arc;
use whispr_core::model::CoreModel;

// ── ModelEvent ─────────────────────────────────────────────────────

/// Typed events emitted by `AppModel` when state changes.
///
/// Views subscribe to the variants they care about, avoiding
/// unnecessary re-renders.
#[derive(Clone, Debug)]
#[allow(dead_code)]
pub enum ModelEvent {
    GuildsUpdated,
    ChannelsUpdated { guild_id: String },
    MessagesUpdated { channel_id: String },
    PersonasUpdated { guild_id: String },
    PresenceUpdated { identity_id: String },
    ActiveGuildChanged,
    ActiveChannelChanged,
    LoggedIn,
    ConnectionStatusChanged,
}

// ── AppModel ───────────────────────────────────────────────────────

/// The gpui-aware model layer for Whispr.
///
/// Holds a shared reference to `CoreModel` (pure-Rust state + SDK client)
/// plus a lightweight projection mirror that views read from directly.
/// The `GuiEventHandler` feeds events into this model, which syncs the
/// projection and emits typed `ModelEvent` variants.
///
/// Views may temporarily read from `CoreModel` directly (via `core()`)
/// during the migration period. Over time, all reads move to the
/// projection getters.
pub struct AppModel {
    /// Shared reference to the pure-Rust state layer.
    core: Arc<CoreModel>,

    // ── Projection (mirror of CoreModel state) ─────────────────────
    guilds: Vec<Guild>,
    channels: HashMap<String, Vec<Channel>>,
    messages: HashMap<String, Vec<Message>>,
    personas: HashMap<String, Vec<Persona>>,
    presence: HashMap<String, i32>,

    // ── View state ─────────────────────────────────────────────────
    active_guild_id: Option<String>,
    active_channel_id: Option<String>,
    connection_status: ConnectionStatus,
}

#[derive(Clone, Debug, Default)]
#[allow(dead_code)]
pub enum ConnectionStatus {
    #[default]
    Disconnected,
    Connecting,
    Connected,
    Reconnecting { attempt: u32 },
    SessionExpired,
}

// ── EventEmitter impl ──────────────────────────────────────────────

impl EventEmitter<ModelEvent> for AppModel {}

// ── Constructor + full sync ────────────────────────────────────────

impl AppModel {
    pub fn new(core: Arc<CoreModel>) -> Self {
        let mut model = Self {
            core,
            guilds: Vec::new(),
            channels: HashMap::new(),
            messages: HashMap::new(),
            personas: HashMap::new(),
            presence: HashMap::new(),
            active_guild_id: None,
            active_channel_id: None,
            connection_status: ConnectionStatus::default(),
        };
        model.sync_all();
        model
    }

    /// Access the underlying `CoreModel` (for auth, SDK calls, etc.)
    pub fn core(&self) -> &Arc<CoreModel> {
        &self.core
    }

    /// Read all state from CoreModel and populate the projection.
    fn sync_all(&mut self) {
        self.guilds = self.core.guilds();
        for guild in &self.guilds {
            let gid = &guild.guild_id;
            self.channels.insert(gid.clone(), self.core.channels_for(gid));
            self.personas.insert(gid.clone(), self.core.personas_for(gid));
        }
    }

    // ── Event processing ───────────────────────────────────────────

    /// Apply an `EchoEvent` to CoreModel, sync the affected projection
    /// fields, and emit a typed `ModelEvent`.
    pub fn process_event(&mut self, event: &EchoEvent, cx: &mut Context<Self>) {
        // Delegate to CoreModel for the actual state mutation
        self.core.apply_event(event);

        match event {
            EchoEvent::MessageCreated(msg) => {
                self.sync_messages(&msg.channel_id);
                cx.emit(ModelEvent::MessagesUpdated {
                    channel_id: msg.channel_id.clone(),
                });
            }
            EchoEvent::MessageEdited(msg) => {
                self.sync_messages(&msg.channel_id);
                cx.emit(ModelEvent::MessagesUpdated {
                    channel_id: msg.channel_id.clone(),
                });
            }
            EchoEvent::MessageDeleted(msg) => {
                self.sync_messages(&msg.channel_id);
                cx.emit(ModelEvent::MessagesUpdated {
                    channel_id: msg.channel_id.clone(),
                });
            }
            EchoEvent::PresenceUpdated(p) => {
                self.sync_presence(&p.identity_id);
                cx.emit(ModelEvent::PresenceUpdated {
                    identity_id: p.identity_id.clone(),
                });
            }
            EchoEvent::MemberJoined(m) => {
                self.sync_personas(&m.guild_id);
                cx.emit(ModelEvent::PersonasUpdated {
                    guild_id: m.guild_id.clone(),
                });
            }
            EchoEvent::MemberLeft(m) => {
                self.sync_personas(&m.guild_id);
                cx.emit(ModelEvent::PersonasUpdated {
                    guild_id: m.guild_id.clone(),
                });
            }
            EchoEvent::MemberKicked(m) => {
                self.sync_personas(&m.guild_id);
                cx.emit(ModelEvent::PersonasUpdated {
                    guild_id: m.guild_id.clone(),
                });
            }
            EchoEvent::MemberBanned(m) => {
                self.sync_personas(&m.guild_id);
                cx.emit(ModelEvent::PersonasUpdated {
                    guild_id: m.guild_id.clone(),
                });
            }
            EchoEvent::ChannelCreated(_ch) => {
                // Re-sync all guilds and channels — channel events don't carry guild_id yet
                self.sync_all();
                cx.emit(ModelEvent::GuildsUpdated);
            }
            EchoEvent::ChannelUpdated(_) | EchoEvent::ChannelDeleted(_) => {
                self.sync_all();
                cx.emit(ModelEvent::GuildsUpdated);
            }
            _ => {
                // ReactionAdded, ReactionRemoved, Stream*, GuildInviteReceived — no-op for now
            }
        }
        cx.notify();
    }

    // ── Projection sync helpers ────────────────────────────────────

    fn sync_messages(&mut self, channel_id: &str) {
        self.messages
            .insert(channel_id.to_string(), self.core.messages_for(channel_id));
    }

    fn sync_personas(&mut self, guild_id: &str) {
        self.personas
            .insert(guild_id.to_string(), self.core.personas_for(guild_id));
    }

    fn sync_presence(&mut self, identity_id: &str) {
        if let Some(status) = self.core.presence_of(identity_id) {
            self.presence.insert(identity_id.to_string(), status);
        }
    }

    // ── Projection getters (views read from these) ─────────────────

    pub fn guilds(&self) -> Vec<Guild> {
        self.guilds.clone()
    }

    pub fn channels_for(&self, guild_id: &str) -> Vec<Channel> {
        self.channels.get(guild_id).cloned().unwrap_or_default()
    }

    pub fn messages_for(&self, channel_id: &str) -> Vec<Message> {
        self.messages.get(channel_id).cloned().unwrap_or_default()
    }

    pub fn personas_for(&self, guild_id: &str) -> Vec<Persona> {
        self.personas.get(guild_id).cloned().unwrap_or_default()
    }

    pub fn presence_of(&self, identity_id: &str) -> Option<i32> {
        self.presence.get(identity_id).copied()
    }

    pub fn last_own_message(&self, channel_id: &str) -> Option<(String, String)> {
        self.core.last_own_message(channel_id)
    }

    // ── View state (active guild/channel) ──────────────────────────

    pub fn active_guild_id(&self) -> Option<String> {
        self.active_guild_id.clone()
    }

    pub fn active_channel_id(&self) -> Option<String> {
        self.active_channel_id.clone()
    }

    pub fn set_active_guild(&mut self, guild_id: Option<String>, cx: &mut Context<Self>) {
        self.active_guild_id = guild_id;
        cx.emit(ModelEvent::ActiveGuildChanged);
        cx.notify();
    }

    pub fn set_active_channel(&mut self, channel_id: Option<String>, cx: &mut Context<Self>) {
        self.active_channel_id = channel_id;
        cx.emit(ModelEvent::ActiveChannelChanged);
        cx.notify();
    }

    // ── Connection status ──────────────────────────────────────────

    #[allow(dead_code)]
    pub fn connection_status(&self) -> &ConnectionStatus {
        &self.connection_status
    }

    #[allow(dead_code)]
    pub fn set_connection_status(&mut self, status: ConnectionStatus, cx: &mut Context<Self>) {
        self.connection_status = status;
        cx.emit(ModelEvent::ConnectionStatusChanged);
        cx.notify();
    }

    // ── Convenience methods (delegate to CoreModel via Arc) ────────

    #[allow(dead_code)]
    pub fn session(&self) -> Option<SessionInfo> {
        self.core.session()
    }

    #[allow(dead_code)]
    pub fn is_authenticated(&self) -> bool {
        self.core.is_authenticated()
    }

    /// Re-sync entire projection from CoreModel and emit GuildsUpdated.
    pub fn re_sync_all(&mut self, cx: &mut Context<Self>) {
        self.sync_all();
        cx.emit(ModelEvent::GuildsUpdated);
        cx.notify();
    }
}
