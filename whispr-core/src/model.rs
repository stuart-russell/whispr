use crate::cache::{CacheError, MessageCache};
use echo_proto::echo::messaging::v1::{Channel, Guild, Message, Persona};
use echo_sdk::client::{EchoClient, EchoError, EchoEvent, SessionInfo};
use std::collections::HashMap;
use std::sync::RwLock;

/// The Whispr reactive state model.
///
/// Wraps the echo-sdk `EchoClient` and provides the foundational API
/// consumed by all views: authentication, guild/channel data, session info.
///
/// The `whispr` crate wraps this in a gpui `Model<EchoModel>` so views
/// can observe changes reactively. The model itself is GUI-free.
pub struct EchoModel {
    client: EchoClient,
    cache: Option<MessageCache>,
    // ── In-memory reactive state ──
    guilds: RwLock<Vec<Guild>>,
    channels: RwLock<HashMap<String, Vec<Channel>>>,
    messages: RwLock<HashMap<String, Vec<Message>>>,
    personas: RwLock<HashMap<String, Vec<Persona>>>,
    presence: RwLock<HashMap<String, i32>>,
    active_guild_id: RwLock<Option<String>>,
    active_channel_id: RwLock<Option<String>>,
}

impl EchoModel {
    /// Create a new EchoModel wrapping an already-built EchoClient.
    ///
    /// The caller is responsible for building the client with the correct
    /// server URL. Typically done by the `whispr` crate's `App`.
    pub fn new(client: EchoClient) -> Self {
        Self {
            client,
            cache: None,
            guilds: RwLock::new(Vec::new()),
            channels: RwLock::new(HashMap::new()),
            messages: RwLock::new(HashMap::new()),
            personas: RwLock::new(HashMap::new()),
            presence: RwLock::new(HashMap::new()),
            active_guild_id: RwLock::new(None),
            active_channel_id: RwLock::new(None),
        }
    }

    // -- Cache --

    /// Attach a MessageCache for local persistence and startup hydration.
    ///
    /// Should be called once after constructing the model, before any
    /// cache operations.
    pub fn set_cache(&mut self, cache: MessageCache) {
        self.cache = Some(cache);
    }

    /// Hydrate the model's in-memory state from the SQLite cache.
    ///
    /// Call on startup before opening the Gateway stream. The UI will show
    /// cached data while the Gateway connects in the background.
    pub fn hydrate_from_cache(&self) -> Result<CacheHydration, CacheError> {
        let Some(ref cache) = self.cache else {
            return Ok(CacheHydration::default());
        };

        let guilds = cache.load_guilds()?;
        let channels: Vec<(String, Vec<echo_proto::echo::messaging::v1::Channel>)> = guilds
            .iter()
            .filter_map(|g| {
                cache.load_channels(&g.guild_id).ok().map(|chs| (g.guild_id.clone(), chs))
            })
            .collect();
        let personas: Vec<(String, Vec<echo_proto::echo::messaging::v1::Persona>)> = guilds
            .iter()
            .filter_map(|g| {
                cache.load_personas(&g.guild_id).ok().map(|ps| (g.guild_id.clone(), ps))
            })
            .collect();

        Ok(CacheHydration {
            guilds,
            channels,
            personas,
        })
    }

    /// Get a reference to the cache, if set.
    pub fn cache(&self) -> Option<&MessageCache> {
        self.cache.as_ref()
    }

    // ── Data loading ────────────────────────────────────────────────

    /// Load guilds from server (or cache on failure) into memory.
    pub async fn load_guilds(&self) -> Result<(), EchoError> {
        match self.client.messaging().list_guilds(100, None).await {
            Ok((guilds, _)) => {
                if let Some(ref cache) = self.cache {
                    for g in &guilds {
                        let _ = cache.upsert_guild(g);
                    }
                }
                *self.guilds.write().unwrap() = guilds;
                Ok(())
            }
            Err(e) => {
                if let Some(ref cache) = self.cache {
                    if let Ok(cached) = cache.load_guilds() {
                        *self.guilds.write().unwrap() = cached;
                        return Ok(());
                    }
                }
                Err(e)
            }
        }
    }

    /// Load channels for a guild from server (or cache).
    pub async fn load_channels(&self, guild_id: &str) -> Result<(), EchoError> {
        match self.client.messaging().list_channels(guild_id, 200, None).await {
            Ok((channels, _)) => {
                if let Some(ref cache) = self.cache {
                    for ch in &channels {
                        let _ = cache.upsert_channel(ch, guild_id);
                    }
                }
                self.channels.write().unwrap().insert(guild_id.to_string(), channels);
                Ok(())
            }
            Err(e) => {
                if let Some(ref cache) = self.cache {
                    if let Ok(cached) = cache.load_channels(guild_id) {
                        self.channels.write().unwrap().insert(guild_id.to_string(), cached);
                        return Ok(());
                    }
                }
                Err(e)
            }
        }
    }

    /// Load messages for a channel (cache-first, server as fallback).
    pub async fn load_messages_for_channel(&self, channel_id: &str, page_size: u32) -> Result<(), EchoError> {
        if let Some(ref cache) = self.cache {
            if let Ok(cached) = cache.load_messages(channel_id, None, page_size) {
                if !cached.is_empty() {
                    self.messages.write().unwrap().insert(channel_id.to_string(), cached);
                    return Ok(());
                }
            }
        }
        match self.client.messaging().get_messages(channel_id, page_size, None, 0).await {
            Ok((msgs, _)) => {
                if let Some(ref cache) = self.cache {
                    for msg in &msgs {
                        let _ = cache.insert_message(msg, channel_id);
                    }
                }
                self.messages.write().unwrap().insert(channel_id.to_string(), msgs);
                Ok(())
            }
            Err(e) => Err(e),
        }
    }

    /// Load personas for a guild.
    pub async fn load_personas(&self, guild_id: &str) -> Result<(), EchoError> {
        match self.client.messaging().list_personas(guild_id, 500, None).await {
            Ok((personas, _)) => {
                if let Some(ref cache) = self.cache {
                    for p in &personas {
                        let _ = cache.upsert_persona(p, guild_id);
                    }
                }
                self.personas.write().unwrap().insert(guild_id.to_string(), personas);
                Ok(())
            }
            Err(e) => {
                if let Some(ref cache) = self.cache {
                    if let Ok(cached) = cache.load_personas(guild_id) {
                        self.personas.write().unwrap().insert(guild_id.to_string(), cached);
                        return Ok(());
                    }
                }
                Err(e)
            }
        }
    }

    /// Edit an existing message's content.
    ///
    /// Called when the user presses Up to edit their last message and resends.
    /// Updates local state on success.
    pub async fn edit_message(&self, message_id: &str, content: &str) -> Result<(), EchoError> {
        let editor_id = self
            .session()
            .map(|s| s.identity_id.clone())
            .unwrap_or_default();
        let msg = self
            .client
            .messaging()
            .edit_message(message_id, content, &editor_id)
            .await?;
        // Update local state
        let mut msgs = self.messages.write().unwrap();
        if let Some(channel_msgs) = msgs.get_mut(&msg.channel_id) {
            if let Some(existing) = channel_msgs.iter_mut().find(|m| m.message_id == msg.message_id) {
                existing.content = msg.content.clone();
                existing.revision = msg.revision;
            }
        }
        Ok(())
    }

    /// Mark a channel as read.
    ///
    /// Stub — the Echo protocol does not yet expose a mark-read RPC.
    /// When the API is added, this will call the server and update local state.
    pub fn mark_channel_read(&self, _channel_id: &str) {
        // TODO: Call Echo mark-read RPC when available
    }

    /// Return the last message in a channel authored by the current user.
    ///
    /// Used by the "Up edits last message" keyboard shortcut.
    /// Returns (message_id, content) if found.
    pub fn last_own_message(&self, channel_id: &str) -> Option<(String, String)> {
        let identity_id = self.session()?.identity_id;
        let msgs = self.messages.read().unwrap();
        let channel_msgs = msgs.get(channel_id)?;
        channel_msgs
            .iter()
            .rev()
            .find(|m| m.author_identity_id == identity_id && !m.deleted)
            .map(|m| (m.message_id.clone(), m.content.clone()))
    }

    /// Send a message to a channel and append to local state on success.
    pub async fn send_message(&self, channel_id: &str, content: &str) -> Result<(), EchoError> {
        let identity_id = self
            .session()
            .map(|s| s.identity_id.clone())
            .unwrap_or_default();
        let msg = self
            .client
            .messaging()
            .send_message(channel_id, &identity_id, content, &[])
            .await?;
        // Append to local state
        let mut msgs = self.messages.write().unwrap();
        let channel_msgs = msgs.entry(channel_id.to_string()).or_default();
        channel_msgs.push(msg);
        Ok(())
    }

    // ── Reactive getters ────────────────────────────────────────────

    pub fn guilds(&self) -> Vec<Guild> {
        self.guilds.read().unwrap().clone()
    }

    pub fn channels_for(&self, guild_id: &str) -> Vec<Channel> {
        self.channels.read().unwrap().get(guild_id).cloned().unwrap_or_default()
    }

    pub fn messages_for(&self, channel_id: &str) -> Vec<Message> {
        self.messages.read().unwrap().get(channel_id).cloned().unwrap_or_default()
    }

    pub fn personas_for(&self, guild_id: &str) -> Vec<Persona> {
        self.personas.read().unwrap().get(guild_id).cloned().unwrap_or_default()
    }

    pub fn presence_of(&self, identity_id: &str) -> Option<i32> {
        self.presence.read().unwrap().get(identity_id).copied()
    }

    pub fn active_guild_id(&self) -> Option<String> {
        self.active_guild_id.read().unwrap().clone()
    }

    pub fn active_channel_id(&self) -> Option<String> {
        self.active_channel_id.read().unwrap().clone()
    }

    pub fn set_active_guild(&self, guild_id: Option<String>) {
        *self.active_guild_id.write().unwrap() = guild_id;
    }

    pub fn set_active_channel(&self, channel_id: Option<String>) {
        *self.active_channel_id.write().unwrap() = channel_id;
    }

    // -- Auth --

    /// Register a new Account + Identity on the Echo Server.
    ///
    /// Does NOT log in afterwards — the caller should call `login()` next.
    pub async fn register(&self, login_identifier: &str, password: &str) -> Result<(), EchoError> {
        self.client.register(login_identifier, password).await
    }

    /// Authenticate with the Echo Server and establish a Session.
    ///
    /// On success, the EchoClient internally stores the Session and opens
    /// the Gateway stream. The caller should then call `subscribe()` for
    /// the Channels they want events for.
    pub async fn login(&self, login_identifier: &str, password: &str) -> Result<(), EchoError> {
        self.client.login(login_identifier, password).await
    }

    // -- Session --

    /// Return the current Session info, if authenticated.
    pub fn session(&self) -> Option<SessionInfo> {
        self.client.session()
    }

    /// Whether the client has an active authenticated Session.
    pub fn is_authenticated(&self) -> bool {
        self.session().is_some()
    }

    /// Restore a previous Session without re-authenticating.
    ///
    /// Sets the session info locally. Call `connect()` afterwards to
    /// open the Gateway stream and start receiving events.
    pub fn restore_session(&self, token: &str, identity_id: &str) {
        self.client.restore_session(token, identity_id);
    }

    /// Open the Gateway stream using a previously restored Session.
    ///
    /// Must be called after `restore_session()`. On success, the Gateway
    /// stream is established and events will flow through the event channel.
    pub async fn connect(&self) -> Result<(), EchoError> {
        self.client.connect().await
    }

    // -- Gateway --

    /// Subscribe to Gateway events for the given Channels.
    ///
    /// Must be called after a successful `login()`. Events for these
    /// Channels will be delivered via the `events()` channel.
    pub async fn subscribe(&self, channel_ids: &[&str]) -> Result<(), EchoError> {
        self.client.subscribe(channel_ids).await
    }

    /// Unsubscribe from Gateway events for the given Channels.
    pub async fn unsubscribe(&self, channel_ids: &[&str]) -> Result<(), EchoError> {
        self.client.unsubscribe(channel_ids).await
    }

    // -- Accessors --

    /// Direct access to the underlying SDK client.
    ///
    /// Views use this to call `messaging()`, `presence()`, etc.
    /// Prefer going through EchoModel's own methods where they exist.
    pub fn client(&self) -> &EchoClient {
        &self.client
    }

    // -- Event handling --

    /// Apply a Gateway event to the model's state and persist to cache.
    ///
    /// Called by the EventLoop via an EventHandler implementation.
    pub fn apply_event(&self, event: &EchoEvent) {
        match event {
            EchoEvent::MessageCreated(msg) => {
                let cached_msg = Message {
                    message_id: msg.message_id.clone(),
                    channel_id: msg.channel_id.clone(),
                    author_identity_id: msg.author_identity_id.clone(),
                    content: msg.content.clone(),
                    attachments: vec![],
                    revision: msg.revision,
                    deleted: false,
                };
                let mut msgs = self.messages.write().unwrap();
                let channel_msgs = msgs.entry(msg.channel_id.clone()).or_default();
                if !channel_msgs.iter().any(|m| m.message_id == cached_msg.message_id) {
                    channel_msgs.push(cached_msg.clone());
                }
                if let Some(ref cache) = self.cache {
                    let _ = cache.insert_message(&cached_msg, &msg.channel_id);
                }
            }
            EchoEvent::MessageEdited(msg) => {
                let mut msgs = self.messages.write().unwrap();
                if let Some(channel_msgs) = msgs.get_mut(&msg.channel_id) {
                    if let Some(existing) = channel_msgs.iter_mut().find(|m| m.message_id == msg.message_id) {
                        existing.content = msg.content.clone();
                        existing.revision = msg.revision;
                    }
                }
            }
            EchoEvent::MessageDeleted(msg) => {
                let mut msgs = self.messages.write().unwrap();
                if let Some(channel_msgs) = msgs.get_mut(&msg.channel_id) {
                    if let Some(existing) = channel_msgs.iter_mut().find(|m| m.message_id == msg.message_id) {
                        existing.deleted = true;
                        existing.content = String::new();
                    }
                }
            }
            EchoEvent::PresenceUpdated(p) => {
                self.presence.write().unwrap().insert(p.identity_id.clone(), p.status);
            }
            _ => {}
        }
    }
}

/// Result of hydrating model state from the MessageCache on startup.
#[derive(Debug, Default)]
pub struct CacheHydration {
    pub guilds: Vec<Guild>,
    /// (guild_id, channels)
    pub channels: Vec<(String, Vec<Channel>)>,
    /// (guild_id, personas)
    pub personas: Vec<(String, Vec<Persona>)>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use async_trait::async_trait;
    use echo_sdk::transport::{GatewayStreamHandle, Transport};
    use std::sync::atomic::{AtomicU32, Ordering};
    use tokio::sync::mpsc;

    /// A mock Transport that records calls and returns canned responses.
    struct MockTransport {
        register_calls: AtomicU32,
        login_calls: AtomicU32,
        /// Result to return from login: (session_token, identity_id, display_name)
        login_result: std::sync::Mutex<Result<(String, String, String), EchoError>>,
    }

    impl MockTransport {
        fn new() -> Self {
            Self {
                register_calls: AtomicU32::new(0),
                login_calls: AtomicU32::new(0),
                login_result: std::sync::Mutex::new(Ok((
                    "tok_test".into(),
                    "id_test".into(),
                    "Test User".into(),
                ))),
            }
        }
    }

    #[async_trait]
    impl Transport for MockTransport {
        async fn register(
            &self,
            _login_identifier: &str,
            _password: &str,
        ) -> Result<(), EchoError> {
            self.register_calls.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }

        async fn login(
            &self,
            _login_identifier: &str,
            _password: &str,
        ) -> Result<(String, String, String), EchoError> {
            self.login_calls.fetch_add(1, Ordering::SeqCst);
            self.login_result.lock().unwrap().clone()
        }

        async fn get_identity(&self, _identity_id: &str, _session_token: &str) -> Result<(), EchoError> {
            Ok(())
        }

        async fn open_gateway_stream(
            &self,
            _session_token: &str,
            _identity_id: &str,
        ) -> Result<GatewayStreamHandle, EchoError> {
            let (tx, _rx) = mpsc::channel(1);
            let (_etx, erx) = mpsc::channel(1);
            Ok(GatewayStreamHandle { tx, rx: erx })
        }

        // Stub out remaining Transport methods — not used in #02 tests.
        async fn create_guild(&self, _: &str, _: &str) -> Result<echo_proto::echo::messaging::v1::Guild, EchoError> {
            unimplemented!()
        }
        async fn list_guilds(&self, _: u32, _: Option<&str>) -> Result<(Vec<echo_proto::echo::messaging::v1::Guild>, Option<String>), EchoError> {
            unimplemented!()
        }
        async fn create_channel(&self, _: &str, _: &str, _: i32) -> Result<echo_proto::echo::messaging::v1::Channel, EchoError> {
            unimplemented!()
        }
        async fn list_channels(&self, _: &str, _: u32, _: Option<&str>) -> Result<(Vec<echo_proto::echo::messaging::v1::Channel>, Option<String>), EchoError> {
            unimplemented!()
        }
        async fn open_dm(&self, _: &[String]) -> Result<echo_proto::echo::messaging::v1::Channel, EchoError> {
            unimplemented!()
        }
        async fn send_message(&self, _: &str, _: &str, _: &str, _: &[String]) -> Result<echo_proto::echo::messaging::v1::Message, EchoError> {
            unimplemented!()
        }
        async fn get_messages(&self, _: &str, _: u32, _: Option<&str>, _: i32) -> Result<(Vec<echo_proto::echo::messaging::v1::Message>, Option<String>), EchoError> {
            unimplemented!()
        }
        async fn set_status(&self, _: &str, _: i32) -> Result<echo_proto::echo::presence::v1::Presence, EchoError> {
            unimplemented!()
        }
        async fn set_activity(&self, _: &str, _: &str, _: &str, _: Option<&str>) -> Result<echo_proto::echo::presence::v1::Presence, EchoError> {
            unimplemented!()
        }
        async fn get_presence(&self, _: &str) -> Result<echo_proto::echo::presence::v1::Presence, EchoError> {
            unimplemented!()
        }
        async fn get_bulk_presence(&self, _: &[String]) -> Result<Vec<echo_proto::echo::presence::v1::Presence>, EchoError> {
            unimplemented!()
        }
        async fn heartbeat(&self, _: &str) -> Result<(), EchoError> {
            unimplemented!()
        }
        async fn prepare_upload(&self, _: &str, _: u64, _: &str, _: &str) -> Result<(String, String), EchoError> {
            unimplemented!()
        }
        async fn confirm_upload(&self, _: &str, _: &str) -> Result<String, EchoError> {
            unimplemented!()
        }
        async fn cancel_upload(&self, _: &str, _: &str) -> Result<(), EchoError> {
            unimplemented!()
        }
        async fn get_download_url(&self, _: &str, _: &str) -> Result<String, EchoError> {
            unimplemented!()
        }
        async fn validate_attachments(&self, _: &[String], _: &str) -> Result<Vec<echo_proto::echo::storage::v1::ValidatedAttachment>, EchoError> {
            unimplemented!()
        }
        async fn start_stream(&self, _: &str, _: &str, _: &[i32]) -> Result<String, EchoError> {
            unimplemented!()
        }
        async fn join_stream(&self, _: &str, _: &str) -> Result<echo_sdk::transport::StreamHandle, EchoError> {
            unimplemented!()
        }
        async fn leave_stream(&self, _: &str, _: &str) -> Result<(), EchoError> {
            unimplemented!()
        }
        async fn update_stream(&self, _: &str, _: &str, _: &[i32]) -> Result<Vec<i32>, EchoError> {
            unimplemented!()
        }
        async fn edit_message(&self, _: &str, _: &str, _: &str) -> Result<echo_proto::echo::messaging::v1::Message, EchoError> {
            unimplemented!()
        }
        async fn delete_message(&self, _: &str, _: &str) -> Result<(), EchoError> {
            unimplemented!()
        }
        async fn add_reaction(&self, _: &str, _: &str, _: &str, _: &str) -> Result<(), EchoError> {
            unimplemented!()
        }
        async fn remove_reaction(&self, _: &str, _: &str, _: &str, _: &str) -> Result<(), EchoError> {
            unimplemented!()
        }
        async fn pin_message(&self, _: &str) -> Result<(), EchoError> {
            unimplemented!()
        }
        async fn unpin_message(&self, _: &str) -> Result<(), EchoError> {
            unimplemented!()
        }
        async fn get_pinned_messages(&self, _: &str) -> Result<Vec<echo_proto::echo::messaging::v1::Message>, EchoError> {
            unimplemented!()
        }
        async fn join_guild(&self, _: &str, _: &str) -> Result<echo_proto::echo::messaging::v1::Persona, EchoError> {
            unimplemented!()
        }
        async fn leave_guild(&self, _: &str, _: &str) -> Result<(), EchoError> {
            unimplemented!()
        }
        async fn request_to_join(&self, _: &str, _: &str) -> Result<(), EchoError> {
            unimplemented!()
        }
        async fn invite_to_guild(&self, _: &str, _: &str) -> Result<echo_proto::echo::messaging::v1::Persona, EchoError> {
            unimplemented!()
        }
        async fn kick_persona(&self, _: &str, _: &str, _: &str, _: &str) -> Result<(), EchoError> {
            unimplemented!()
        }
        async fn ban_persona(&self, _: &str, _: &str, _: &str, _: &str) -> Result<(), EchoError> {
            unimplemented!()
        }
        async fn unban_persona(&self, _: &str, _: &str) -> Result<(), EchoError> {
            unimplemented!()
        }
        async fn list_personas(&self, _: &str, _: u32, _: Option<&str>) -> Result<(Vec<echo_proto::echo::messaging::v1::Persona>, Option<String>), EchoError> {
            unimplemented!()
        }
        async fn list_join_requests(&self, _: &str, _: u32, _: Option<&str>) -> Result<(Vec<echo_proto::echo::messaging::v1::JoinRequest>, Option<String>), EchoError> {
            unimplemented!()
        }
        async fn approve_join_request(&self, _: &str) -> Result<echo_proto::echo::messaging::v1::Persona, EchoError> {
            unimplemented!()
        }
        async fn deny_join_request(&self, _: &str) -> Result<(), EchoError> {
            unimplemented!()
        }
        async fn list_bans(&self, _: &str, _: u32, _: Option<&str>) -> Result<(Vec<echo_proto::echo::messaging::v1::Ban>, Option<String>), EchoError> {
            unimplemented!()
        }
        async fn get_all_memberships(&self) -> Result<Vec<echo_proto::echo::messaging::v1::Membership>, EchoError> {
            unimplemented!()
        }
        async fn create_role(&self, _: &str, _: &str, _: u32, _: u32, _: &[i32], _: bool) -> Result<echo_proto::echo::messaging::v1::Role, EchoError> {
            unimplemented!()
        }
        async fn update_role(&self, _: &str, _: Option<&str>, _: Option<u32>, _: Option<u32>, _: Option<&[i32]>, _: Option<bool>) -> Result<echo_proto::echo::messaging::v1::Role, EchoError> {
            unimplemented!()
        }
        async fn delete_role(&self, _: &str) -> Result<(), EchoError> {
            unimplemented!()
        }
        async fn list_roles(&self, _: &str, _: u32, _: Option<&str>) -> Result<(Vec<echo_proto::echo::messaging::v1::Role>, Option<String>), EchoError> {
            unimplemented!()
        }
        async fn assign_role(&self, _: &str, _: &str, _: &str) -> Result<echo_proto::echo::messaging::v1::Persona, EchoError> {
            unimplemented!()
        }
        async fn unassign_role(&self, _: &str, _: &str, _: &str) -> Result<echo_proto::echo::messaging::v1::Persona, EchoError> {
            unimplemented!()
        }
        async fn set_permission_override(&self, _: &str, _: &str, _: i32, _: i32, _: bool) -> Result<echo_proto::echo::messaging::v1::PermissionOverride, EchoError> {
            unimplemented!()
        }
        async fn delete_permission_override(&self, _: &str) -> Result<(), EchoError> {
            unimplemented!()
        }
        async fn list_permission_overrides(&self, _: &str) -> Result<Vec<echo_proto::echo::messaging::v1::PermissionOverride>, EchoError> {
            unimplemented!()
        }
        async fn get_effective_permissions(&self, _: &str, _: i32, _: &str) -> Result<Vec<i32>, EchoError> {
            unimplemented!()
        }
        async fn search_messages(&self, _: &str, _: u32, _: Option<&str>) -> Result<(Vec<echo_proto::echo::messaging::v1::Message>, Option<String>), EchoError> {
            unimplemented!()
        }
        async fn search_channels(&self, _: &str, _: u32, _: Option<&str>) -> Result<(Vec<echo_proto::echo::messaging::v1::Channel>, Option<String>), EchoError> {
            unimplemented!()
        }
        async fn search_guilds(&self, _: &str, _: u32, _: Option<&str>) -> Result<(Vec<echo_proto::echo::messaging::v1::Guild>, Option<String>), EchoError> {
            unimplemented!()
        }
    }

    fn build_model(transport: MockTransport) -> EchoModel {
        let client = EchoClient::builder().transport(transport).build();
        EchoModel::new(client)
    }

    #[tokio::test]
    async fn test_register_delegates_to_sdk() {
        let transport = MockTransport::new();
        let model = build_model(transport);

        let result = model.register("alice", "hunter2").await;
        assert!(result.is_ok());
    }

    #[tokio::test]
    async fn test_login_sets_session() {
        let transport = MockTransport::new();
        let model = build_model(transport);

        // Before login, no session
        assert!(model.session().is_none());
        assert!(!model.is_authenticated());

        // Login
        model.login("alice", "hunter2").await.unwrap();

        // After login, session is present
        assert!(model.is_authenticated());
        let session = model.session().unwrap();
        assert_eq!(session.identity_id, "id_test");
        assert_eq!(session.token, "tok_test");
    }

    #[tokio::test]
    async fn test_login_error_does_not_set_session() {
        let transport = MockTransport::new();
        // Override login result to return an error
        *transport.login_result.lock().unwrap() = Err(EchoError {
            code: "unauthenticated".into(),
            message: "wrong password".into(),
        });
        let model = build_model(transport);

        let result = model.login("alice", "wrongpass").await;
        assert!(result.is_err());
        assert!(!model.is_authenticated());
    }

    #[tokio::test]
    async fn test_client_accessor_returns_same_client() {
        let transport = MockTransport::new();
        let model = build_model(transport);
        model.login("alice", "hunter2").await.unwrap();

        let session = model.client().session().unwrap();
        assert_eq!(session.identity_id, "id_test");
    }
}
