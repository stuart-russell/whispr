use echo_proto::echo::messaging::v1::{Channel, Guild, Message, Persona};
use echo_sdk::client::{EchoEvent, SessionInfo};
use gpui::{Context, EventEmitter};
use std::collections::HashMap;
use std::sync::Arc;
use whispr_core::model::{CoreModel, Reaction};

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
    DmChannelsUpdated,
    MessagesUpdated { channel_id: String },
    PersonasUpdated { guild_id: String },
    PresenceUpdated { identity_id: String },
    ReactionsUpdated { message_id: String },
    MentionReceived { author: String, channel_id: String, snippet: String },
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
    dm_channels: Vec<Channel>,
    messages: HashMap<String, Vec<Message>>,
    personas: HashMap<String, Vec<Persona>>,
    presence: HashMap<String, i32>,
    reactions: HashMap<String, Vec<Reaction>>,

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
            dm_channels: Vec::new(),
            messages: HashMap::new(),
            personas: HashMap::new(),
            presence: HashMap::new(),
            reactions: HashMap::new(),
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
        self.dm_channels = self.core.dm_channels();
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
                // Check for @mentions of the local identity
                if let Some(session) = self.core.session() {
                    let needle = format!("@{}", &session.identity_id);
                    if msg.content.contains(&needle) {
                        let snippet: String = msg.content.chars().take(100).collect();
                        cx.emit(ModelEvent::MentionReceived {
                            author: msg.author_display_name.clone(),
                            channel_id: msg.channel_id.clone(),
                            snippet,
                        });
                    }
                }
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
                cx.emit(ModelEvent::DmChannelsUpdated);
            }
            EchoEvent::ChannelUpdated(_) | EchoEvent::ChannelDeleted(_) => {
                self.sync_all();
                cx.emit(ModelEvent::GuildsUpdated);
            }
            EchoEvent::ReactionAdded(r) => {
                self.sync_reactions(&r.message_id);
                cx.emit(ModelEvent::ReactionsUpdated {
                    message_id: r.message_id.clone(),
                });
            }
            EchoEvent::ReactionRemoved(r) => {
                self.sync_reactions(&r.message_id);
                cx.emit(ModelEvent::ReactionsUpdated {
                    message_id: r.message_id.clone(),
                });
            }
            _ => {
                // Stream*, GuildInviteReceived — no-op for now
            }
        }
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

    fn sync_reactions(&mut self, message_id: &str) {
        self.reactions
            .insert(message_id.to_string(), self.core.reactions_for(message_id));
    }

    fn sync_dm_channels(&mut self) {
        self.dm_channels = self.core.dm_channels();
    }

    // ── Projection getters (views read from these) ─────────────────

    pub fn guilds(&self) -> Vec<Guild> {
        self.guilds.clone()
    }

    pub fn channels_for(&self, guild_id: &str) -> Vec<Channel> {
        self.channels.get(guild_id).cloned().unwrap_or_default()
    }

    /// Return all known DM channels.
    pub fn dm_channels(&self) -> Vec<Channel> {
        self.dm_channels.clone()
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

    /// Build a map of identity_id → display_name from all cached personas.
    /// Used by mention resolution.
    pub fn persona_display_names(&self) -> HashMap<String, String> {
        let mut names = HashMap::new();
        for personas in self.personas.values() {
            for p in personas {
                names.insert(p.identity_id.clone(), p.display_name.clone());
            }
        }
        names
    }

    pub fn reactions_for(&self, message_id: &str) -> Vec<Reaction> {
        self.reactions.get(message_id).cloned().unwrap_or_default()
    }

    pub fn last_own_message(&self, channel_id: &str) -> Option<(String, String)> {
        self.core.last_own_message(channel_id)
    }

    /// Re-sync messages for a specific channel from CoreModel and emit update.
    /// Call after `core.load_messages_for_channel()` completes.
    pub fn sync_channel_messages(&mut self, channel_id: &str, cx: &mut Context<Self>) {
        self.sync_messages(channel_id);
        cx.emit(ModelEvent::MessagesUpdated {
            channel_id: channel_id.to_string(),
        });
    }

    /// Sync DM channels from CoreModel and emit `DmChannelsUpdated`.
    pub fn refresh_dm_channels(&mut self, cx: &mut Context<Self>) {
        self.sync_dm_channels();
        cx.emit(ModelEvent::DmChannelsUpdated);
        cx.notify();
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

#[cfg(test)]
mod tests {
    use super::*;
    use async_trait::async_trait;
    use echo_proto::echo::messaging::v1::{Channel, Guild, Message, Persona};
    use echo_sdk::client::EchoError;
    use echo_sdk::transport::{GatewayStreamHandle, Transport};
    use std::sync::atomic::{AtomicU32, Ordering};
    use tokio::sync::mpsc;
    use whispr_core::model::CoreModel;

    // ── Minimal mock transport ──────────────────────────────────────

    struct MockTransport;

    #[async_trait]
    impl Transport for MockTransport {
        async fn register(&self, _: &str, _: &str) -> Result<(), EchoError> {
            Ok(())
        }
        async fn login(
            &self,
            _: &str,
            _: &str,
        ) -> Result<(String, String, String), EchoError> {
            Ok(("tok".into(), "id_self".into(), "Self".into()))
        }
        async fn get_identity(&self, _: &str, _: &str) -> Result<(), EchoError> {
            Ok(())
        }
        async fn open_gateway_stream(
            &self,
            _: &str,
            _: &str,
        ) -> Result<GatewayStreamHandle, EchoError> {
            let (tx, _rx) = mpsc::channel(1);
            let (_etx, erx) = mpsc::channel(1);
            Ok(GatewayStreamHandle { tx, rx: erx })
        }
        async fn heartbeat(&self, _: &str) -> Result<(), EchoError> {
            Ok(())
        }
        async fn list_guilds(
            &self,
            _: u32,
            _: Option<&str>,
        ) -> Result<(Vec<Guild>, Option<String>), EchoError> {
            Ok((vec![], None))
        }
        async fn list_channels(
            &self,
            _: &str,
            _: u32,
            _: Option<&str>,
        ) -> Result<(Vec<Channel>, Option<String>), EchoError> {
            Ok((vec![], None))
        }
        async fn get_messages(
            &self,
            _: &str,
            _: u32,
            _: Option<&str>,
            _: i32,
        ) -> Result<(Vec<Message>, Option<String>), EchoError> {
            Ok((vec![], None))
        }
        async fn list_personas(
            &self,
            _: &str,
            _: u32,
            _: Option<&str>,
        ) -> Result<(Vec<Persona>, Option<String>), EchoError> {
            Ok((vec![], None))
        }
        async fn send_message(
            &self,
            _: &str,
            _: &str,
            _: &str,
            _: &[String],
        ) -> Result<Message, EchoError> {
            unimplemented!()
        }
        async fn create_guild(
            &self,
            _: &str,
            _: &str,
        ) -> Result<Guild, EchoError> {
            unimplemented!()
        }
        async fn create_channel(
            &self,
            _: &str,
            _: &str,
            _: i32,
        ) -> Result<Channel, EchoError> {
            unimplemented!()
        }
        async fn open_dm(
            &self,
            _: &[String],
        ) -> Result<Channel, EchoError> {
            unimplemented!()
        }
        async fn set_status(
            &self,
            _: &str,
            _: i32,
        ) -> Result<echo_proto::echo::presence::v1::Presence, EchoError> {
            unimplemented!()
        }
        async fn set_activity(
            &self,
            _: &str,
            _: &str,
            _: &str,
            _: Option<&str>,
        ) -> Result<echo_proto::echo::presence::v1::Presence, EchoError> {
            unimplemented!()
        }
        async fn get_presence(
            &self,
            _: &str,
        ) -> Result<echo_proto::echo::presence::v1::Presence, EchoError> {
            unimplemented!()
        }
        async fn get_bulk_presence(
            &self,
            _: &[String],
        ) -> Result<Vec<echo_proto::echo::presence::v1::Presence>, EchoError> {
            unimplemented!()
        }
        async fn prepare_upload(
            &self,
            _: &str,
            _: u64,
            _: &str,
            _: &str,
        ) -> Result<(String, String), EchoError> {
            unimplemented!()
        }
        async fn confirm_upload(
            &self,
            _: &str,
            _: &str,
        ) -> Result<String, EchoError> {
            unimplemented!()
        }
        async fn cancel_upload(
            &self,
            _: &str,
            _: &str,
        ) -> Result<(), EchoError> {
            unimplemented!()
        }
        async fn get_download_url(
            &self,
            _: &str,
            _: &str,
        ) -> Result<String, EchoError> {
            unimplemented!()
        }
        async fn validate_attachments(
            &self,
            _: &[String],
            _: &str,
        ) -> Result<Vec<echo_proto::echo::storage::v1::ValidatedAttachment>, EchoError> {
            unimplemented!()
        }
        async fn start_stream(
            &self,
            _: &str,
            _: &str,
            _: &[i32],
        ) -> Result<String, EchoError> {
            unimplemented!()
        }
        async fn join_stream(
            &self,
            _: &str,
            _: &str,
        ) -> Result<echo_sdk::transport::StreamHandle, EchoError> {
            unimplemented!()
        }
        async fn leave_stream(&self, _: &str, _: &str) -> Result<(), EchoError> {
            unimplemented!()
        }
        async fn update_stream(
            &self,
            _: &str,
            _: &str,
            _: &[i32],
        ) -> Result<Vec<i32>, EchoError> {
            unimplemented!()
        }
        async fn edit_message(
            &self,
            _: &str,
            _: &str,
            _: &str,
        ) -> Result<Message, EchoError> {
            unimplemented!()
        }
        async fn delete_message(
            &self,
            _: &str,
            _: &str,
        ) -> Result<(), EchoError> {
            Ok(())
        }
        async fn add_reaction(
            &self,
            _: &str,
            _: &str,
            _: &str,
            _: &str,
        ) -> Result<(), EchoError> {
            Ok(())
        }
        async fn remove_reaction(
            &self,
            _: &str,
            _: &str,
            _: &str,
            _: &str,
        ) -> Result<(), EchoError> {
            Ok(())
        }
        async fn pin_message(&self, _: &str) -> Result<(), EchoError> {
            unimplemented!()
        }
        async fn unpin_message(&self, _: &str) -> Result<(), EchoError> {
            unimplemented!()
        }
        async fn get_pinned_messages(
            &self,
            _: &str,
        ) -> Result<Vec<Message>, EchoError> {
            unimplemented!()
        }
        async fn join_guild(
            &self,
            _: &str,
            _: &str,
        ) -> Result<Persona, EchoError> {
            unimplemented!()
        }
        async fn leave_guild(&self, _: &str, _: &str) -> Result<(), EchoError> {
            unimplemented!()
        }
        async fn request_to_join(
            &self,
            _: &str,
            _: &str,
        ) -> Result<(), EchoError> {
            unimplemented!()
        }
        async fn invite_to_guild(
            &self,
            _: &str,
            _: &str,
        ) -> Result<Persona, EchoError> {
            unimplemented!()
        }
        async fn kick_persona(
            &self,
            _: &str,
            _: &str,
            _: &str,
            _: &str,
        ) -> Result<(), EchoError> {
            unimplemented!()
        }
        async fn ban_persona(
            &self,
            _: &str,
            _: &str,
            _: &str,
            _: &str,
        ) -> Result<(), EchoError> {
            unimplemented!()
        }
        async fn unban_persona(
            &self,
            _: &str,
            _: &str,
        ) -> Result<(), EchoError> {
            unimplemented!()
        }
        async fn list_join_requests(
            &self,
            _: &str,
            _: u32,
            _: Option<&str>,
        ) -> Result<(Vec<echo_proto::echo::messaging::v1::JoinRequest>, Option<String>), EchoError> {
            unimplemented!()
        }
        async fn approve_join_request(
            &self,
            _: &str,
        ) -> Result<Persona, EchoError> {
            unimplemented!()
        }
        async fn deny_join_request(
            &self,
            _: &str,
        ) -> Result<(), EchoError> {
            unimplemented!()
        }
        async fn list_bans(
            &self,
            _: &str,
            _: u32,
            _: Option<&str>,
        ) -> Result<(Vec<echo_proto::echo::messaging::v1::Ban>, Option<String>), EchoError> {
            unimplemented!()
        }
        async fn get_all_memberships(
            &self,
        ) -> Result<Vec<echo_proto::echo::messaging::v1::Membership>, EchoError> {
            unimplemented!()
        }
        async fn create_role(
            &self,
            _: &str,
            _: &str,
            _: u32,
            _: u32,
            _: &[i32],
            _: bool,
        ) -> Result<echo_proto::echo::messaging::v1::Role, EchoError> {
            unimplemented!()
        }
        async fn update_role(
            &self,
            _: &str,
            _: Option<&str>,
            _: Option<u32>,
            _: Option<u32>,
            _: Option<&[i32]>,
            _: Option<bool>,
        ) -> Result<echo_proto::echo::messaging::v1::Role, EchoError> {
            unimplemented!()
        }
        async fn delete_role(&self, _: &str) -> Result<(), EchoError> {
            unimplemented!()
        }
        async fn list_roles(
            &self,
            _: &str,
            _: u32,
            _: Option<&str>,
        ) -> Result<(Vec<echo_proto::echo::messaging::v1::Role>, Option<String>), EchoError> {
            unimplemented!()
        }
        async fn assign_role(
            &self,
            _: &str,
            _: &str,
            _: &str,
        ) -> Result<Persona, EchoError> {
            unimplemented!()
        }
        async fn unassign_role(
            &self,
            _: &str,
            _: &str,
            _: &str,
        ) -> Result<Persona, EchoError> {
            unimplemented!()
        }
        async fn set_permission_override(
            &self,
            _: &str,
            _: &str,
            _: i32,
            _: i32,
            _: bool,
        ) -> Result<echo_proto::echo::messaging::v1::PermissionOverride, EchoError> {
            unimplemented!()
        }
        async fn delete_permission_override(
            &self,
            _: &str,
        ) -> Result<(), EchoError> {
            unimplemented!()
        }
        async fn list_permission_overrides(
            &self,
            _: &str,
        ) -> Result<Vec<echo_proto::echo::messaging::v1::PermissionOverride>, EchoError> {
            unimplemented!()
        }
        async fn get_effective_permissions(
            &self,
            _: &str,
            _: i32,
            _: &str,
        ) -> Result<Vec<i32>, EchoError> {
            unimplemented!()
        }
        async fn search_messages(
            &self,
            _: &str,
            _: u32,
            _: Option<&str>,
        ) -> Result<(Vec<Message>, Option<String>), EchoError> {
            unimplemented!()
        }
        async fn search_channels(
            &self,
            _: &str,
            _: u32,
            _: Option<&str>,
        ) -> Result<(Vec<Channel>, Option<String>), EchoError> {
            unimplemented!()
        }
        async fn search_guilds(
            &self,
            _: &str,
            _: u32,
            _: Option<&str>,
        ) -> Result<(Vec<Guild>, Option<String>), EchoError> {
            unimplemented!()
        }
    }

    fn build_core() -> Arc<CoreModel> {
        let client = echo_sdk::client::EchoClient::builder()
            .transport(MockTransport)
            .build();
        Arc::new(CoreModel::new(client))
    }

    fn make_persona_inner(id: &str, guild_id: &str, name: &str) -> Persona {
        Persona {
            identity_id: id.into(),
            guild_id: guild_id.into(),
            display_name: name.into(),
            avatar_url: String::new(),
            role_ids: vec![],
            active: true,
        }
    }

    // ── Tests ───────────────────────────────────────────────────────

    #[test]
    fn new_app_model_starts_with_empty_projection() {
        let core = build_core();
        let model = AppModel::new(core);
        assert!(model.guilds().is_empty());
        assert!(model.dm_channels().is_empty());
        assert!(model.active_guild_id().is_none());
        assert!(model.active_channel_id().is_none());
        assert!(matches!(model.connection_status(), ConnectionStatus::Disconnected));
    }

    #[test]
    fn new_app_model_syncs_guilds_from_core() {
        let core = build_core();
        let model = AppModel::new(core.clone());
        assert_eq!(model.guilds(), core.guilds());
    }

    #[test]
    fn projection_getters_return_default_for_missing_keys() {
        let core = build_core();
        let model = AppModel::new(core);
        assert!(model.channels_for("nonexistent").is_empty());
        assert!(model.messages_for("nonexistent").is_empty());
        assert!(model.personas_for("nonexistent").is_empty());
        assert!(model.presence_of("nonexistent").is_none());
        assert!(model.reactions_for("nonexistent").is_empty());
    }

    #[test]
    fn persona_display_names_builds_map() {
        let core = build_core();
        let mut model = AppModel::new(core);

        let personas = vec![
            make_persona_inner("id1", "g1", "Alice"),
            make_persona_inner("id2", "g1", "Bob"),
        ];
        model.personas.insert("g1".into(), personas);

        let names = model.persona_display_names();
        assert_eq!(names.len(), 2);
        assert_eq!(names.get("id1").unwrap(), "Alice");
        assert_eq!(names.get("id2").unwrap(), "Bob");
    }

    #[test]
    fn persona_display_names_across_multiple_guilds() {
        let core = build_core();
        let mut model = AppModel::new(core);
        model.personas.insert("g1".into(), vec![make_persona_inner("id1", "g1", "Alice")]);
        model.personas.insert("g2".into(), vec![make_persona_inner("id2", "g2", "Bob")]);

        let names = model.persona_display_names();
        assert_eq!(names.len(), 2);
        assert!(names.contains_key("id1"));
        assert!(names.contains_key("id2"));
    }

    #[test]
    fn persona_display_names_deduplicates_by_identity_id() {
        let core = build_core();
        let mut model = AppModel::new(core);
        model.personas.insert("g1".into(), vec![make_persona_inner("id1", "g1", "Alice")]);
        model.personas.insert("g2".into(), vec![make_persona_inner("id1", "g2", "Alice Renamed")]);

        let names = model.persona_display_names();
        assert_eq!(names.len(), 1);
        assert!(names.contains_key("id1"));
    }

    #[test]
    fn persona_display_names_empty_when_no_personas() {
        let core = build_core();
        let model = AppModel::new(core);
        assert!(model.persona_display_names().is_empty());
    }

    #[test]
    fn connection_status_defaults_to_disconnected() {
        let core = build_core();
        let model = AppModel::new(core);
        assert!(matches!(model.connection_status(), ConnectionStatus::Disconnected));
    }

    #[test]
    fn core_accessor_returns_same_arc() {
        let core = build_core();
        let model = AppModel::new(core.clone());
        assert!(Arc::ptr_eq(model.core(), &core));
    }

    #[test]
    fn dm_channels_empty_by_default() {
        let core = build_core();
        let model = AppModel::new(core);
        assert!(model.dm_channels().is_empty());
    }

    #[test]
    fn channels_for_guild_empty_by_default() {
        let core = build_core();
        let model = AppModel::new(core);
        assert!(model.channels_for("g1").is_empty());
    }

    #[test]
    fn messages_for_channel_empty_by_default() {
        let core = build_core();
        let model = AppModel::new(core);
        assert!(model.messages_for("ch1").is_empty());
    }

    #[test]
    fn last_own_message_delegates_to_core() {
        let core = build_core();
        let model = AppModel::new(core);
        assert!(model.last_own_message("ch1").is_none());
    }
}
