use crate::cache::{CacheError, MessageCache};
use echo_proto::echo::messaging::v1::{Channel, Guild, Message, Persona};
use echo_sdk::client::{EchoClient, EchoError, EchoEvent, SessionInfo};
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

/// The pure-Rust state layer for Echo data.
///
/// Wraps the echo-sdk `EchoClient` and provides the foundational API:
/// authentication, guild/channel/message/persona data, cache hydration.
/// GUI-free — the `whispr` crate wraps this in a gpui `AppModel`.
pub struct CoreModel {
    client: Arc<EchoClient>,
    cache: Option<MessageCache>,
    guilds: RefCell<Vec<Guild>>,
    channels: RefCell<HashMap<String, Vec<Channel>>>,
    dm_channels: RefCell<Vec<Channel>>,
    messages: RefCell<HashMap<String, Vec<Message>>>,
    personas: RefCell<HashMap<String, Vec<Persona>>>,
    presence: RefCell<HashMap<String, i32>>,
    reactions: RefCell<HashMap<String, Vec<Reaction>>>,
}

impl CoreModel {
    /// Create a new CoreModel wrapping an already-built EchoClient.
    pub fn new(client: EchoClient) -> Self {
        Self {
            client: Arc::new(client),
            cache: None,
            guilds: RefCell::new(Vec::new()),
            channels: RefCell::new(HashMap::new()),
            dm_channels: RefCell::new(Vec::new()),
            messages: RefCell::new(HashMap::new()),
            personas: RefCell::new(HashMap::new()),
            presence: RefCell::new(HashMap::new()),
            reactions: RefCell::new(HashMap::new()),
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
                *self.guilds.borrow_mut() = guilds;
                Ok(())
            }
            Err(e) => {
                if let Some(ref cache) = self.cache {
                    if let Ok(cached) = cache.load_guilds() {
                        *self.guilds.borrow_mut() = cached;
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
                self.channels.borrow_mut().insert(guild_id.to_string(), channels);
                Ok(())
            }
            Err(e) => {
                if let Some(ref cache) = self.cache {
                    if let Ok(cached) = cache.load_channels(guild_id) {
                        self.channels.borrow_mut().insert(guild_id.to_string(), cached);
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
                    self.messages.borrow_mut().insert(channel_id.to_string(), cached);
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
                self.messages.borrow_mut().insert(channel_id.to_string(), msgs);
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
                self.personas.borrow_mut().insert(guild_id.to_string(), personas);
                Ok(())
            }
            Err(e) => {
                if let Some(ref cache) = self.cache {
                    if let Ok(cached) = cache.load_personas(guild_id) {
                        self.personas.borrow_mut().insert(guild_id.to_string(), cached);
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
        let mut msgs = self.messages.borrow_mut();
        if let Some(channel_msgs) = msgs.get_mut(&msg.channel_id) {
            if let Some(existing) = channel_msgs.iter_mut().find(|m| m.message_id == msg.message_id) {
                existing.content = msg.content.clone();
                existing.revision = msg.revision;
            }
        }
        Ok(())
    }

    /// Delete a message by ID. Marks it as deleted locally on success.
    pub async fn delete_message(&self, message_id: &str) -> Result<(), EchoError> {
        let deleter_id = self
            .session()
            .map(|s| s.identity_id.clone())
            .unwrap_or_default();
        self.client
            .messaging()
            .delete_message(message_id, &deleter_id)
            .await?;
        // Mark locally
        let mut msgs = self.messages.borrow_mut();
        for channel_msgs in msgs.values_mut() {
            if let Some(existing) = channel_msgs.iter_mut().find(|m| m.message_id == message_id) {
                existing.deleted = true;
                break;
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
        let msgs = self.messages.borrow();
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
        let mut msgs = self.messages.borrow_mut();
        let channel_msgs = msgs.entry(channel_id.to_string()).or_default();
        channel_msgs.push(msg);
        Ok(())
    }

    // ── Getters ─────────────────────────────────────────────────────

    pub fn guilds(&self) -> Vec<Guild> {
        self.guilds.borrow().clone()
    }

    pub fn channels_for(&self, guild_id: &str) -> Vec<Channel> {
        self.channels.borrow().get(guild_id).cloned().unwrap_or_default()
    }

    /// Return all known DM channels.
    pub fn dm_channels(&self) -> Vec<Channel> {
        self.dm_channels.borrow().clone()
    }

    /// Add a DM channel to the tracked list (dedup by channel_id).
    pub fn add_dm_channel(&self, channel: Channel) {
        let mut dm = self.dm_channels.borrow_mut();
        if !dm.iter().any(|c| c.channel_id == channel.channel_id) {
            dm.push(channel);
        }
    }

    pub fn messages_for(&self, channel_id: &str) -> Vec<Message> {
        self.messages.borrow().get(channel_id).cloned().unwrap_or_default()
    }

    pub fn personas_for(&self, guild_id: &str) -> Vec<Persona> {
        self.personas.borrow().get(guild_id).cloned().unwrap_or_default()
    }

    pub fn presence_of(&self, identity_id: &str) -> Option<i32> {
        self.presence.borrow().get(identity_id).copied()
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
    pub fn client(&self) -> &Arc<EchoClient> {
        &self.client
    }

    // -- Event mutators (called by AppModel) --

    /// Apply a Gateway event to local in-memory state and cache.
    ///
    /// Pure state mutation — no projection sync, no emit.
    /// AppModel calls this, then syncs its projection and emits.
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
                let mut msgs = self.messages.borrow_mut();
                let channel_msgs = msgs.entry(msg.channel_id.clone()).or_default();
                if !channel_msgs.iter().any(|m| m.message_id == cached_msg.message_id) {
                    channel_msgs.push(cached_msg.clone());
                }
                if let Some(ref cache) = self.cache {
                    let _ = cache.insert_message(&cached_msg, &msg.channel_id);
                }
            }
            EchoEvent::MessageEdited(msg) => {
                let mut msgs = self.messages.borrow_mut();
                if let Some(channel_msgs) = msgs.get_mut(&msg.channel_id) {
                    if let Some(existing) = channel_msgs.iter_mut().find(|m| m.message_id == msg.message_id) {
                        existing.content = msg.content.clone();
                        existing.revision = msg.revision;
                    }
                }
            }
            EchoEvent::MessageDeleted(msg) => {
                let mut msgs = self.messages.borrow_mut();
                if let Some(channel_msgs) = msgs.get_mut(&msg.channel_id) {
                    if let Some(existing) = channel_msgs.iter_mut().find(|m| m.message_id == msg.message_id) {
                        existing.deleted = true;
                        existing.content = String::new();
                    }
                }
            }
            EchoEvent::PresenceUpdated(p) => {
                self.presence.borrow_mut().insert(p.identity_id.clone(), p.status);
            }
            EchoEvent::ReactionAdded(r) => {
                let mut reactions = self.reactions.borrow_mut();
                let msg_reactions = reactions.entry(r.message_id.clone()).or_default();
                if !msg_reactions.iter().any(|rx| rx.persona_id == r.persona_id && rx.emoji == r.emoji) {
                    msg_reactions.push(Reaction {
                        emoji: r.emoji.clone(),
                        identity_id: r.identity_id.clone(),
                        persona_id: r.persona_id.clone(),
                        display_name: r.display_name.clone(),
                    });
                }
            }
            EchoEvent::ReactionRemoved(r) => {
                let mut reactions = self.reactions.borrow_mut();
                if let Some(msg_reactions) = reactions.get_mut(&r.message_id) {
                    msg_reactions.retain(|rx| !(rx.persona_id == r.persona_id && rx.emoji == r.emoji));
                }
            }
            EchoEvent::ChannelCreated(ch) => {
                if ch.channel_type == "CHANNEL_TYPE_DM" {
                    let channel = Channel {
                        channel_id: ch.channel_id.clone(),
                        guild_id: ch.guild_id.clone(),
                        r#type: 1, // CHANNEL_TYPE_DM
                        name: ch.name.clone(),
                        topic: String::new(),
                        parent_channel_id: ch.parent_channel_id.clone(),
                        position: 0,
                        is_archived: false,
                    };
                    self.add_dm_channel(channel);
                }
            }
            _ => {}
        }
    }

    // -- Reactions --

    /// Return all reactions for a message.
    pub fn reactions_for(&self, message_id: &str) -> Vec<Reaction> {
        self.reactions.borrow().get(message_id).cloned().unwrap_or_default()
    }

    /// Add a reaction to a message via the SDK.
    ///
    /// The `persona_id` identifies which guild persona is reacting.
    /// Typically the current user's persona in the active guild.
    pub async fn add_reaction(
        &self,
        message_id: &str,
        persona_id: &str,
        emoji: &str,
        channel_id: &str,
    ) -> Result<(), EchoError> {
        self.client
            .messaging()
            .add_reaction(message_id, persona_id, emoji, channel_id)
            .await
    }

    /// Remove a reaction from a message via the SDK.
    pub async fn remove_reaction(
        &self,
        message_id: &str,
        persona_id: &str,
        emoji: &str,
        channel_id: &str,
    ) -> Result<(), EchoError> {
        self.client
            .messaging()
            .remove_reaction(message_id, persona_id, emoji, channel_id)
            .await
    }

    // -- DMs --

    /// Open or create a direct message channel with the given identities.
    /// The returned channel is stored in the DM channel list.
    pub async fn open_dm(
        &self,
        identity_ids: &[String],
    ) -> Result<Channel, EchoError> {
        let channel = self.client.messaging().open_dm(identity_ids).await?;
        self.add_dm_channel(channel.clone());
        Ok(channel)
    }
}

// ── Reaction types ──────────────────────────────────────────────────

/// A single reaction on a message.
#[derive(Clone, Debug)]
pub struct Reaction {
    pub emoji: String,
    pub identity_id: String,
    pub persona_id: String,
    pub display_name: String,
}

/// A grouped reaction (same emoji, count, and self-flag).
#[derive(Clone, Debug, PartialEq)]
pub struct ReactionGroup {
    pub emoji: String,
    pub count: usize,
    pub includes_self: bool,
}

/// Group raw reactions by emoji, count them, and mark whether the
/// current user has reacted.
///
/// Results are sorted by count descending, then alphabetically by emoji.
pub fn group_reactions(reactions: &[Reaction], current_identity_id: &str) -> Vec<ReactionGroup> {
    let mut groups: HashMap<String, ReactionGroup> = HashMap::new();
    for r in reactions {
        let entry = groups.entry(r.emoji.clone()).or_insert(ReactionGroup {
            emoji: r.emoji.clone(),
            count: 0,
            includes_self: false,
        });
        entry.count += 1;
        if r.identity_id == current_identity_id {
            entry.includes_self = true;
        }
    }
    let mut result: Vec<ReactionGroup> = groups.into_values().collect();
    result.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.emoji.cmp(&b.emoji)));
    result
}

// ── Recent emojis ───────────────────────────────────────────────────

/// Track recently used emojis with LRU semantics.
pub struct RecentEmojis {
    emojis: Vec<String>,
    max: usize,
}

impl RecentEmojis {
    pub fn new(max: usize) -> Self {
        Self {
            emojis: Vec::new(),
            max,
        }
    }

    /// Record an emoji as recently used. Moves it to the front if
    /// already present.
    pub fn record(&mut self, emoji: &str) {
        self.emojis.retain(|e| e != emoji);
        self.emojis.insert(0, emoji.to_string());
        self.emojis.truncate(self.max);
    }

    /// Return the current list of recent emojis (most recent first).
    pub fn list(&self) -> &[String] {
        &self.emojis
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

/// Sort personas for the member list sidebar.
///
/// Personas with at least one role (`role_ids` non-empty) appear first,
/// followed by those without roles. Within each group, sort alphabetically
/// by `display_name`.
///
/// When a Role type with a hierarchy field lands, this sort can be upgraded
/// to sort by highest role first.
pub fn sorted_member_list(personas: &[Persona]) -> Vec<Persona> {
    let mut cloned: Vec<Persona> = personas.to_vec();
    cloned.sort_by(|a, b| {
        let a_has_roles = !a.role_ids.is_empty();
        let b_has_roles = !b.role_ids.is_empty();
        b_has_roles
            .cmp(&a_has_roles)
            .then_with(|| a.display_name.cmp(&b.display_name))
    });
    cloned
}

// ── Mention parsing ─────────────────────────────────────────────────

/// A raw mention match found in message content (e.g. `@id_abc123`).
#[derive(Clone, Debug, PartialEq)]
pub struct MentionMatch {
    /// The identity ID extracted after the `@`.
    pub identity_id: String,
    /// Byte offset where `@` starts in the content.
    pub start: usize,
    /// Byte offset just past the end of the identity ID.
    pub end: usize,
}

/// A resolved mention ready for display.
#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedMention {
    pub identity_id: String,
    pub display_name: String,
}

/// Find all `@<id>` patterns in message content.
///
/// An ID is one or more word characters (`[a-zA-Z0-9_]+`) immediately
/// following an `@` sign. Offsets are byte offsets into the content.
pub fn parse_mentions(content: &str) -> Vec<MentionMatch> {
    let mut results = Vec::new();
    let bytes = content.as_bytes();
    let len = bytes.len();
    let mut i = 0;

    while i < len {
        if bytes[i] == b'@' && (i == 0 || !is_word_byte(bytes[i - 1])) {
            let start = i;
            i += 1;
            let id_start = i;
            while i < len && is_word_byte(bytes[i]) {
                i += 1;
            }
            if i > id_start {
                let identity_id = content[id_start..i].to_string();
                results.push(MentionMatch {
                    identity_id,
                    start,
                    end: i,
                });
            }
        } else {
            i += 1;
        }
    }
    results
}

/// Resolve mention matches to display names using cached persona data.
///
/// Personas passed as a map of `identity_id → display_name`.
/// Unresolvable mentions fall back to showing the raw identity_id.
pub fn resolve_mentions(
    matches: &[MentionMatch],
    persona_names: &HashMap<String, String>,
) -> Vec<ResolvedMention> {
    matches
        .iter()
        .map(|m| {
            let display_name = persona_names
                .get(&m.identity_id)
                .cloned()
                .unwrap_or_else(|| m.identity_id.clone());
            ResolvedMention {
                identity_id: m.identity_id.clone(),
                display_name,
            }
        })
        .collect()
}

fn is_word_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

// ── DM helpers ──────────────────────────────────────────────────────

/// Check if a channel is a direct message conversation.
/// DM channels have `type` set to `CHANNEL_TYPE_DM` (1).
pub fn is_dm_channel(channel: &Channel) -> bool {
    channel.r#type == 1
}

/// Return the other participant in a DM conversation.
///
/// Given the list of personas in a DM and the current user's identity_id,
/// returns the persona of the other participant. Returns `None` if no
/// other participant is found or if the list is empty.
pub fn dm_participant(personas: &[Persona], current_identity_id: &str) -> Option<Persona> {
    personas
        .iter()
        .find(|p| p.identity_id != current_identity_id)
        .cloned()
}

// ── Message helpers ─────────────────────────────────────────────────

/// Check if a message was authored by the given identity.
pub fn is_own_message(message: &Message, current_identity_id: &str) -> bool {
    message.author_identity_id == current_identity_id
}

/// Check if a message has been edited (revision > 0).
pub fn is_edited(message: &Message) -> bool {
    message.revision > 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use async_trait::async_trait;
    use echo_sdk::transport::{GatewayStreamHandle, Transport};
    use std::sync::atomic::{AtomicU32, Ordering};
    use tokio::sync::mpsc;

    // ── sorted_member_list tests ─────────────────────────────────

    fn make_persona(identity_id: &str, display_name: &str, roles: &[&str]) -> Persona {
        Persona {
            identity_id: identity_id.to_string(),
            guild_id: "g1".to_string(),
            display_name: display_name.to_string(),
            avatar_url: String::new(),
            role_ids: roles.iter().map(|s| s.to_string()).collect(),
            active: true,
        }
    }

    #[test]
    fn sort_roles_first_then_alphabetical() {
        let personas = vec![
            make_persona("id1", "Charlie", &[]),
            make_persona("id2", "Alice", &["admin"]),
            make_persona("id3", "Bob", &["member"]),
            make_persona("id4", "Dave", &[]),
        ];
        let sorted = sorted_member_list(&personas);
        // Roles first: Alice (admin), Bob (member)
        // Then no-roles alphabetical: Charlie, Dave
        assert_eq!(sorted[0].display_name, "Alice", "admin role should be first");
        assert_eq!(sorted[1].display_name, "Bob", "member role should be second");
        assert_eq!(sorted[2].display_name, "Charlie", "no-role alphabetical first");
        assert_eq!(sorted[3].display_name, "Dave", "no-role alphabetical second");
    }

    #[test]
    fn sort_roles_first_multiple_same_role() {
        let personas = vec![
            make_persona("id1", "Zelda", &["member"]),
            make_persona("id2", "Alice", &["member"]),
        ];
        let sorted = sorted_member_list(&personas);
        assert_eq!(sorted[0].display_name, "Alice");
        assert_eq!(sorted[1].display_name, "Zelda");
    }

    #[test]
    fn sort_empty_list_returns_empty() {
        let sorted = sorted_member_list(&[]);
        assert!(sorted.is_empty());
    }

    #[test]
    fn sort_single_persona() {
        let personas = vec![make_persona("id1", "Solo", &[])];
        let sorted = sorted_member_list(&personas);
        assert_eq!(sorted.len(), 1);
        assert_eq!(sorted[0].display_name, "Solo");
    }

    #[test]
    fn sort_does_not_mutate_input() {
        let personas = vec![
            make_persona("id1", "Charlie", &[]),
            make_persona("id2", "Alice", &["admin"]),
        ];
        let _sorted = sorted_member_list(&personas);
        // Original order unchanged
        assert_eq!(personas[0].display_name, "Charlie");
        assert_eq!(personas[1].display_name, "Alice");
    }

    /// A mock Transport that records calls and returns canned responses.
    struct MockTransport {
        register_calls: AtomicU32,
        login_calls: AtomicU32,
        send_message_calls: AtomicU32,
        /// Result to return from login: (session_token, identity_id, display_name)
        login_result: std::sync::Mutex<Result<(String, String, String), EchoError>>,
        send_message_result: std::sync::Mutex<
            Result<echo_proto::echo::messaging::v1::Message, EchoError>,
        >,
        edit_message_result: std::sync::Mutex<
            Result<echo_proto::echo::messaging::v1::Message, EchoError>,
        >,
        list_guilds_result: std::sync::Mutex<
            Result<(Vec<echo_proto::echo::messaging::v1::Guild>, Option<String>), EchoError>,
        >,
        list_channels_result: std::sync::Mutex<
            Result<(Vec<echo_proto::echo::messaging::v1::Channel>, Option<String>), EchoError>,
        >,
        get_messages_result: std::sync::Mutex<
            Result<(Vec<echo_proto::echo::messaging::v1::Message>, Option<String>), EchoError>,
        >,
        list_personas_result: std::sync::Mutex<
            Result<(Vec<echo_proto::echo::messaging::v1::Persona>, Option<String>), EchoError>,
        >,
    }

    impl MockTransport {
        fn new() -> Self {
            Self {
                register_calls: AtomicU32::new(0),
                login_calls: AtomicU32::new(0),
                send_message_calls: AtomicU32::new(0),
                login_result: std::sync::Mutex::new(Ok((
                    "tok_test".into(),
                    "id_test".into(),
                    "Test User".into(),
                ))),
                send_message_result: std::sync::Mutex::new(Err(EchoError {
                    code: "unimplemented".into(),
                    message: "send_message not configured".into(),
                })),
                edit_message_result: std::sync::Mutex::new(Err(EchoError {
                    code: "unimplemented".into(),
                    message: "edit_message not configured".into(),
                })),
                list_guilds_result: std::sync::Mutex::new(Ok((vec![], None))),
                list_channels_result: std::sync::Mutex::new(Ok((vec![], None))),
                get_messages_result: std::sync::Mutex::new(Ok((vec![], None))),
                list_personas_result: std::sync::Mutex::new(Ok((vec![], None))),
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
            self.list_guilds_result.lock().unwrap().clone()
        }
        async fn create_channel(&self, _: &str, _: &str, _: i32) -> Result<echo_proto::echo::messaging::v1::Channel, EchoError> {
            unimplemented!()
        }
        async fn list_channels(&self, _: &str, _: u32, _: Option<&str>) -> Result<(Vec<echo_proto::echo::messaging::v1::Channel>, Option<String>), EchoError> {
            self.list_channels_result.lock().unwrap().clone()
        }
        async fn open_dm(&self, identity_ids: &[String]) -> Result<echo_proto::echo::messaging::v1::Channel, EchoError> {
            Ok(echo_proto::echo::messaging::v1::Channel {
                channel_id: format!("dm-{}", identity_ids.join("-")),
                guild_id: String::new(),
                r#type: 1, // CHANNEL_TYPE_DM
                name: format!("DM {}", identity_ids.len()),
                topic: String::new(),
                parent_channel_id: None,
                position: 0,
                is_archived: false,
            })
        }
        async fn send_message(&self, _: &str, _: &str, _: &str, _: &[String]) -> Result<echo_proto::echo::messaging::v1::Message, EchoError> {
            self.send_message_calls.fetch_add(1, Ordering::SeqCst);
            self.send_message_result.lock().unwrap().clone()
        }
        async fn get_messages(&self, _: &str, _: u32, _: Option<&str>, _: i32) -> Result<(Vec<echo_proto::echo::messaging::v1::Message>, Option<String>), EchoError> {
            self.get_messages_result.lock().unwrap().clone()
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
            self.edit_message_result.lock().unwrap().clone()
        }
        async fn delete_message(&self, _: &str, _: &str) -> Result<(), EchoError> {
            Ok(())
        }
        async fn add_reaction(&self, _: &str, _: &str, _: &str, _: &str) -> Result<(), EchoError> {
            Ok(())
        }
        async fn remove_reaction(&self, _: &str, _: &str, _: &str, _: &str) -> Result<(), EchoError> {
            Ok(())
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
            self.list_personas_result.lock().unwrap().clone()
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

    fn build_model(transport: MockTransport) -> CoreModel {
        let client = EchoClient::builder().transport(transport).build();
        CoreModel::new(client)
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

    // ── group_reactions tests ────────────────────────────────────

    fn r(emoji: &str, identity_id: &str, persona_id: &str) -> Reaction {
        Reaction {
            emoji: emoji.to_string(),
            identity_id: identity_id.to_string(),
            persona_id: persona_id.to_string(),
            display_name: "User".to_string(),
        }
    }

    #[test]
    fn group_reactions_counts_by_emoji() {
        let reactions = vec![
            r("👍", "alice", "p1"),
            r("👍", "bob", "p2"),
            r("❤️", "alice", "p1"),
        ];
        let groups = group_reactions(&reactions, "none");
        assert_eq!(groups.len(), 2);
        // 👍 has 2, ❤️ has 1 — sorted by count descending
        assert_eq!(groups[0].emoji, "👍");
        assert_eq!(groups[0].count, 2);
        assert_eq!(groups[0].includes_self, false);
        assert_eq!(groups[1].emoji, "❤️");
        assert_eq!(groups[1].count, 1);
    }

    #[test]
    fn group_reactions_detects_self() {
        let reactions = vec![
            r("👍", "alice", "p1"),
            r("👍", "bob", "p2"),
        ];
        let groups = group_reactions(&reactions, "alice");
        assert_eq!(groups[0].includes_self, true);
    }

    #[test]
    fn group_reactions_empty_returns_empty() {
        let groups = group_reactions(&[], "alice");
        assert!(groups.is_empty());
    }

    #[test]
    fn group_reactions_same_count_sorted_alphabetically() {
        let reactions = vec![
            r("😄", "alice", "p1"),
            r("👍", "bob", "p2"),
        ];
        let groups = group_reactions(&reactions, "none");
        assert_eq!(groups[0].emoji, "👍");
        assert_eq!(groups[1].emoji, "😄");
    }

    // ── RecentEmojis tests ───────────────────────────────────────

    #[test]
    fn recent_emojis_records_and_lists() {
        let mut recent = RecentEmojis::new(3);
        recent.record("👍");
        recent.record("❤️");
        assert_eq!(recent.list(), &["❤️", "👍"]);
    }

    #[test]
    fn recent_emojis_moves_existing_to_front() {
        let mut recent = RecentEmojis::new(3);
        recent.record("👍");
        recent.record("❤️");
        recent.record("👍"); // 👍 should move to front
        assert_eq!(recent.list(), &["👍", "❤️"]);
    }

    #[test]
    fn recent_emojis_truncates_at_max() {
        let mut recent = RecentEmojis::new(2);
        recent.record("a");
        recent.record("b");
        recent.record("c");
        assert_eq!(recent.list().len(), 2);
        assert_eq!(recent.list(), &["c", "b"]);
    }

    #[test]
    fn recent_emojis_empty_by_default() {
        let recent = RecentEmojis::new(5);
        assert!(recent.list().is_empty());
    }

    // ── CoreModel reaction state tests ───────────────────────────

    #[test]
    fn apply_event_reaction_added_stores_reaction() {
        let transport = MockTransport::new();
        let model = build_model(transport);
        let event = EchoEvent::ReactionAdded(echo_proto::echo::gateway::v1::ReactionAdded {
            message_id: "msg1".into(),
            channel_id: "ch1".into(),
            persona_id: "p1".into(),
            identity_id: "alice".into(),
            display_name: "Alice".into(),
            emoji: "👍".into(),
        });
        model.apply_event(&event);
        let reactions = model.reactions_for("msg1");
        assert_eq!(reactions.len(), 1);
        assert_eq!(reactions[0].emoji, "👍");
        assert_eq!(reactions[0].identity_id, "alice");
    }

    #[test]
    fn apply_event_reaction_added_deduplicates() {
        let transport = MockTransport::new();
        let model = build_model(transport);
        let event = EchoEvent::ReactionAdded(echo_proto::echo::gateway::v1::ReactionAdded {
            message_id: "msg1".into(),
            channel_id: "ch1".into(),
            persona_id: "p1".into(),
            identity_id: "alice".into(),
            display_name: "Alice".into(),
            emoji: "👍".into(),
        });
        model.apply_event(&event);
        model.apply_event(&event); // duplicate
        assert_eq!(model.reactions_for("msg1").len(), 1);
    }

    #[test]
    fn apply_event_reaction_removed_removes_reaction() {
        let transport = MockTransport::new();
        let model = build_model(transport);
        // Add a reaction
        model.apply_event(&EchoEvent::ReactionAdded(echo_proto::echo::gateway::v1::ReactionAdded {
            message_id: "msg1".into(),
            channel_id: "ch1".into(),
            persona_id: "p1".into(),
            identity_id: "alice".into(),
            display_name: "Alice".into(),
            emoji: "👍".into(),
        }));
        // Remove it
        model.apply_event(&EchoEvent::ReactionRemoved(echo_proto::echo::gateway::v1::ReactionRemoved {
            message_id: "msg1".into(),
            channel_id: "ch1".into(),
            persona_id: "p1".into(),
            emoji: "👍".into(),
        }));
        assert!(model.reactions_for("msg1").is_empty());
    }

    #[test]
    fn reactions_for_unknown_message_returns_empty() {
        let transport = MockTransport::new();
        let model = build_model(transport);
        assert!(model.reactions_for("nonexistent").is_empty());
    }

    #[tokio::test]
    async fn add_reaction_delegates_to_sdk() {
        let transport = MockTransport::new();
        let model = build_model(transport);
        model.login("alice", "hunter2").await.unwrap();
        let result = model.add_reaction("msg1", "p1", "👍", "ch1").await;
        assert!(result.is_ok());
    }

    #[tokio::test]
    async fn remove_reaction_delegates_to_sdk() {
        let transport = MockTransport::new();
        let model = build_model(transport);
        model.login("alice", "hunter2").await.unwrap();
        let result = model.remove_reaction("msg1", "p1", "👍", "ch1").await;
        assert!(result.is_ok());
    }

    // ── parse_mentions tests ─────────────────────────────────────

    #[test]
    fn parse_single_mention() {
        let matches = parse_mentions("hello @alice how are you");
        assert_eq!(matches.len(), 1);
        assert_eq!(matches[0].identity_id, "alice");
        assert_eq!(matches[0].start, 6);
        assert_eq!(matches[0].end, 12);
    }

    #[test]
    fn parse_multiple_mentions() {
        let matches = parse_mentions("@alice and @bob_42 check this out");
        assert_eq!(matches.len(), 2);
        assert_eq!(matches[0].identity_id, "alice");
        assert_eq!(matches[1].identity_id, "bob_42");
    }

    #[test]
    fn parse_no_mentions() {
        let matches = parse_mentions("hello world, no mentions here");
        assert!(matches.is_empty());
    }

    #[test]
    fn parse_email_is_not_mention() {
        let matches = parse_mentions("email me at user@example.com");
        assert!(matches.is_empty());
    }

    #[test]
    fn parse_mention_at_start() {
        let matches = parse_mentions("@first hello");
        assert_eq!(matches.len(), 1);
        assert_eq!(matches[0].identity_id, "first");
        assert_eq!(matches[0].start, 0);
    }

    #[test]
    fn parse_at_sign_alone_no_match() {
        let matches = parse_mentions("just an @ sign");
        assert!(matches.is_empty());
    }

    #[test]
    fn parse_mixed_content() {
        let matches = parse_mentions("Hey @alice, see @id_abc_123 and bob@mail.com");
        assert_eq!(matches.len(), 2);
        assert_eq!(matches[0].identity_id, "alice");
        assert_eq!(matches[1].identity_id, "id_abc_123");
    }

    // ── resolve_mentions tests ───────────────────────────────────

    #[test]
    fn resolve_known_mentions() {
        let mut names = HashMap::new();
        names.insert("alice".into(), "Alice Wonderland".into());
        names.insert("bob".into(), "Bob Builder".into());
        let matches = parse_mentions("@alice say hi to @bob");
        let resolved = resolve_mentions(&matches, &names);
        assert_eq!(resolved.len(), 2);
        assert_eq!(resolved[0].identity_id, "alice");
        assert_eq!(resolved[0].display_name, "Alice Wonderland");
        assert_eq!(resolved[1].identity_id, "bob");
        assert_eq!(resolved[1].display_name, "Bob Builder");
    }

    #[test]
    fn resolve_unknown_mentions_fall_back_to_id() {
        let names = HashMap::new();
        let matches = parse_mentions("hello @unknown_user");
        let resolved = resolve_mentions(&matches, &names);
        assert_eq!(resolved.len(), 1);
        assert_eq!(resolved[0].identity_id, "unknown_user");
        assert_eq!(resolved[0].display_name, "unknown_user");
    }

    #[test]
    fn resolve_empty_returns_empty() {
        let names = HashMap::new();
        let resolved = resolve_mentions(&[], &names);
        assert!(resolved.is_empty());
    }

    // ── DM helper tests ──────────────────────────────────────────────

    #[test]
    fn is_dm_channel_true_for_type_1() {
        let ch = Channel {
            channel_id: "dm1".into(),
            guild_id: String::new(),
            r#type: 1,
            name: "DM".into(),
            topic: String::new(),
            parent_channel_id: None,
            position: 0,
            is_archived: false,
        };
        assert!(is_dm_channel(&ch));
    }

    #[test]
    fn is_dm_channel_false_for_guild_type() {
        let ch = Channel {
            channel_id: "g1".into(),
            guild_id: "guild1".into(),
            r#type: 2,
            name: "general".into(),
            topic: String::new(),
            parent_channel_id: None,
            position: 0,
            is_archived: false,
        };
        assert!(!is_dm_channel(&ch));
    }

    #[test]
    fn is_dm_channel_false_for_unspecified_type() {
        let ch = Channel {
            channel_id: "x".into(),
            guild_id: String::new(),
            r#type: 0,
            name: String::new(),
            topic: String::new(),
            parent_channel_id: None,
            position: 0,
            is_archived: false,
        };
        assert!(!is_dm_channel(&ch));
    }

    #[test]
    fn dm_participant_returns_other_person() {
        let personas = vec![
            Persona {
                identity_id: "id_self".into(),
                guild_id: String::new(),
                display_name: "Me".into(),
                avatar_url: String::new(),
                role_ids: vec![],
                active: true,
            },
            Persona {
                identity_id: "id_other".into(),
                guild_id: String::new(),
                display_name: "Alice".into(),
                avatar_url: String::new(),
                role_ids: vec![],
                active: true,
            },
        ];
        let result = dm_participant(&personas, "id_self");
        assert!(result.is_some());
        let p = result.unwrap();
        assert_eq!(p.identity_id, "id_other");
        assert_eq!(p.display_name, "Alice");
    }

    #[test]
    fn dm_participant_returns_none_when_only_self() {
        let personas = vec![Persona {
            identity_id: "id_self".into(),
            guild_id: String::new(),
            display_name: "Me".into(),
            avatar_url: String::new(),
            role_ids: vec![],
            active: true,
        }];
        let result = dm_participant(&personas, "id_self");
        assert!(result.is_none());
    }

    #[test]
    fn dm_participant_returns_none_for_empty_list() {
        let result = dm_participant(&[], "id_self");
        assert!(result.is_none());
    }

    #[test]
    fn dm_participant_handles_three_participants() {
        // Group DM: returns first non-self participant
        let personas = vec![
            Persona {
                identity_id: "id_self".into(),
                guild_id: String::new(),
                display_name: "Me".into(),
                avatar_url: String::new(),
                role_ids: vec![],
                active: true,
            },
            Persona {
                identity_id: "id_a".into(),
                guild_id: String::new(),
                display_name: "Alice".into(),
                avatar_url: String::new(),
                role_ids: vec![],
                active: true,
            },
            Persona {
                identity_id: "id_b".into(),
                guild_id: String::new(),
                display_name: "Bob".into(),
                avatar_url: String::new(),
                role_ids: vec![],
                active: true,
            },
        ];
        let result = dm_participant(&personas, "id_self");
        assert!(result.is_some());
        assert_eq!(result.unwrap().identity_id, "id_a");
    }

    #[tokio::test]
    async fn open_dm_delegates_to_sdk() {
        let transport = MockTransport::new();
        let model = build_model(transport);
        let result = model.open_dm(&["id_other".into()]).await;
        assert!(result.is_ok());
        let ch = result.unwrap();
        assert_eq!(ch.r#type, 1); // DM type
        assert_eq!(ch.guild_id, ""); // DMs have no guild
        assert!(ch.channel_id.starts_with("dm-"));
    }

    #[tokio::test]
    async fn open_dm_channel_id_includes_all_participants() {
        let transport = MockTransport::new();
        let model = build_model(transport);
        let result = model.open_dm(&["id_a".into(), "id_b".into()]).await;
        assert!(result.is_ok());
        let ch = result.unwrap();
        assert!(ch.channel_id.contains("id_a"));
        assert!(ch.channel_id.contains("id_b"));
    }

    #[tokio::test]
    async fn open_dm_stores_channel_in_dm_list() {
        let transport = MockTransport::new();
        let model = build_model(transport);
        assert!(model.dm_channels().is_empty());
        model.open_dm(&["id_other".into()]).await.unwrap();
        let dms = model.dm_channels();
        assert_eq!(dms.len(), 1);
        assert_eq!(dms[0].r#type, 1);
    }

    #[tokio::test]
    async fn open_dm_dedups_by_channel_id() {
        let transport = MockTransport::new();
        let model = build_model(transport);
        model.open_dm(&["id_other".into()]).await.unwrap();
        model.open_dm(&["id_other".into()]).await.unwrap();
        let dms = model.dm_channels();
        assert_eq!(dms.len(), 1, "should not duplicate DM with same participants");
    }

    #[test]
    fn add_dm_channel_dedups() {
        let transport = MockTransport::new();
        let model = build_model(transport);
        let ch = Channel {
            channel_id: "dm1".into(),
            guild_id: String::new(),
            r#type: 1,
            name: "DM".into(),
            topic: String::new(),
            parent_channel_id: None,
            position: 0,
            is_archived: false,
        };
        model.add_dm_channel(ch.clone());
        model.add_dm_channel(ch);
        assert_eq!(model.dm_channels().len(), 1);
    }

    // ── Message helper tests ─────────────────────────────────────────

    #[test]
    fn is_own_message_true_when_author_matches() {
        let msg = Message {
            message_id: "m1".into(),
            channel_id: "ch1".into(),
            author_identity_id: "id_self".into(),
            content: "hello".into(),
            attachments: vec![],
            revision: 0,
            deleted: false,
        };
        assert!(is_own_message(&msg, "id_self"));
    }

    #[test]
    fn is_own_message_false_when_author_differs() {
        let msg = Message {
            message_id: "m1".into(),
            channel_id: "ch1".into(),
            author_identity_id: "id_other".into(),
            content: "hello".into(),
            attachments: vec![],
            revision: 0,
            deleted: false,
        };
        assert!(!is_own_message(&msg, "id_self"));
    }

    #[test]
    fn is_edited_true_when_revision_positive() {
        let msg = Message {
            message_id: "m1".into(),
            channel_id: "ch1".into(),
            author_identity_id: "id1".into(),
            content: "edited".into(),
            attachments: vec![],
            revision: 1,
            deleted: false,
        };
        assert!(is_edited(&msg));
    }

    #[test]
    fn is_edited_false_when_revision_zero() {
        let msg = Message {
            message_id: "m1".into(),
            channel_id: "ch1".into(),
            author_identity_id: "id1".into(),
            content: "original".into(),
            attachments: vec![],
            revision: 0,
            deleted: false,
        };
        assert!(!is_edited(&msg));
    }

    #[tokio::test]
    async fn delete_message_marks_deleted_locally() {
        let transport = MockTransport::new();
        let model = build_model(transport);
        // Seed a message
        {
            let mut msgs = model.messages.borrow_mut();
            let channel_msgs = msgs.entry("ch1".into()).or_default();
            channel_msgs.push(Message {
                message_id: "m1".into(),
                channel_id: "ch1".into(),
                author_identity_id: "id_self".into(),
                content: "hello".into(),
                attachments: vec![],
                revision: 0,
                deleted: false,
            });
        }
        let result = model.delete_message("m1").await;
        assert!(result.is_ok());
        let msgs = model.messages.borrow();
        let msg = msgs.get("ch1").unwrap().iter().find(|m| m.message_id == "m1").unwrap();
        assert!(msg.deleted);
    }

    #[tokio::test]
    async fn delete_message_nonexistent_still_succeeds() {
        let transport = MockTransport::new();
        let model = build_model(transport);
        let result = model.delete_message("nonexistent").await;
        assert!(result.is_ok());
    }

    // ── Helper for constructing test Messages ───────────────────────

    fn make_msg(message_id: &str, channel_id: &str, content: &str) -> echo_proto::echo::messaging::v1::Message {
        echo_proto::echo::messaging::v1::Message {
            message_id: message_id.to_string(),
            channel_id: channel_id.to_string(),
            author_identity_id: "author1".to_string(),
            content: content.to_string(),
            attachments: vec![],
            revision: 0,
            deleted: false,
        }
    }

    // ── apply_event: MessageCreated ─────────────────────────────────

    #[test]
    fn apply_event_message_created_adds_to_channel() {
        let transport = MockTransport::new();
        let model = build_model(transport);
        let event = EchoEvent::MessageCreated(echo_proto::echo::gateway::v1::MessageCreated {
            message_id: "m1".into(),
            channel_id: "ch1".into(),
            author_identity_id: "alice".into(),
            author_display_name: "Alice".into(),
            author_avatar_url: String::new(),
            content: "Hello world".into(),
            attachments: vec![],
            revision: 1,
        });
        model.apply_event(&event);
        let msgs = model.messages_for("ch1");
        assert_eq!(msgs.len(), 1);
        assert_eq!(msgs[0].message_id, "m1");
        assert_eq!(msgs[0].content, "Hello world");
    }

    #[test]
    fn apply_event_message_created_deduplicates() {
        let transport = MockTransport::new();
        let model = build_model(transport);
        let event = EchoEvent::MessageCreated(echo_proto::echo::gateway::v1::MessageCreated {
            message_id: "m1".into(),
            channel_id: "ch1".into(),
            author_identity_id: "alice".into(),
            author_display_name: "Alice".into(),
            author_avatar_url: String::new(),
            content: "Hello".into(),
            attachments: vec![],
            revision: 1,
        });
        model.apply_event(&event);
        model.apply_event(&event);
        assert_eq!(model.messages_for("ch1").len(), 1);
    }

    #[test]
    fn apply_event_message_created_separates_channels() {
        let transport = MockTransport::new();
        let model = build_model(transport);
        model.apply_event(&EchoEvent::MessageCreated(
            echo_proto::echo::gateway::v1::MessageCreated {
                message_id: "m1".into(),
                channel_id: "ch1".into(),
                author_identity_id: "alice".into(),
                author_display_name: "Alice".into(),
                author_avatar_url: String::new(),
                content: "to ch1".into(),
                attachments: vec![],
                revision: 1,
            },
        ));
        model.apply_event(&EchoEvent::MessageCreated(
            echo_proto::echo::gateway::v1::MessageCreated {
                message_id: "m2".into(),
                channel_id: "ch2".into(),
                author_identity_id: "bob".into(),
                author_display_name: "Bob".into(),
                author_avatar_url: String::new(),
                content: "to ch2".into(),
                attachments: vec![],
                revision: 1,
            },
        ));
        assert_eq!(model.messages_for("ch1").len(), 1);
        assert_eq!(model.messages_for("ch2").len(), 1);
        assert_eq!(model.messages_for("ch1")[0].content, "to ch1");
        assert_eq!(model.messages_for("ch2")[0].content, "to ch2");
    }

    // ── apply_event: MessageEdited ──────────────────────────────────

    #[test]
    fn apply_event_message_edited_updates_content() {
        let transport = MockTransport::new();
        let model = build_model(transport);
        // Seed a message
        model.apply_event(&EchoEvent::MessageCreated(
            echo_proto::echo::gateway::v1::MessageCreated {
                message_id: "m1".into(),
                channel_id: "ch1".into(),
                author_identity_id: "alice".into(),
                author_display_name: "Alice".into(),
                author_avatar_url: String::new(),
                content: "old content".into(),
                attachments: vec![],
                revision: 0,
            },
        ));
        // Edit it
        model.apply_event(&EchoEvent::MessageEdited(
            echo_proto::echo::gateway::v1::MessageEdited {
                message_id: "m1".into(),
                channel_id: "ch1".into(),
                content: "new content".into(),
                revision: 2,
                attachments: vec![],
            },
        ));
        let msgs = model.messages_for("ch1");
        assert_eq!(msgs.len(), 1);
        assert_eq!(msgs[0].content, "new content");
        assert_eq!(msgs[0].revision, 2);
    }

    #[test]
    fn apply_event_message_edited_noop_for_unknown_id() {
        let transport = MockTransport::new();
        let model = build_model(transport);
        model.apply_event(&EchoEvent::MessageEdited(
            echo_proto::echo::gateway::v1::MessageEdited {
                message_id: "nonexistent".into(),
                channel_id: "ch1".into(),
                content: "updated".into(),
                revision: 1,
                attachments: vec![],
            },
        ));
        // No panic, no messages created
        assert!(model.messages_for("ch1").is_empty());
    }

    // ── apply_event: MessageDeleted ─────────────────────────────────

    #[test]
    fn apply_event_message_deleted_marks_deleted() {
        let transport = MockTransport::new();
        let model = build_model(transport);
        // Seed a message
        model.apply_event(&EchoEvent::MessageCreated(
            echo_proto::echo::gateway::v1::MessageCreated {
                message_id: "m1".into(),
                channel_id: "ch1".into(),
                author_identity_id: "alice".into(),
                author_display_name: "Alice".into(),
                author_avatar_url: String::new(),
                content: "goodbye".into(),
                attachments: vec![],
                revision: 0,
            },
        ));
        // Delete it
        model.apply_event(&EchoEvent::MessageDeleted(
            echo_proto::echo::gateway::v1::MessageDeleted {
                message_id: "m1".into(),
                channel_id: "ch1".into(),
            },
        ));
        let msgs = model.messages_for("ch1");
        assert_eq!(msgs.len(), 1);
        assert!(msgs[0].deleted);
        assert!(msgs[0].content.is_empty());
    }

    #[test]
    fn apply_event_message_deleted_noop_for_unknown_id() {
        let transport = MockTransport::new();
        let model = build_model(transport);
        model.apply_event(&EchoEvent::MessageDeleted(
            echo_proto::echo::gateway::v1::MessageDeleted {
                message_id: "nonexistent".into(),
                channel_id: "ch1".into(),
            },
        ));
        assert!(model.messages_for("ch1").is_empty());
    }

    // ── apply_event: PresenceUpdated ────────────────────────────────

    #[test]
    fn apply_event_presence_updated_stores_status() {
        let transport = MockTransport::new();
        let model = build_model(transport);
        model.apply_event(&EchoEvent::PresenceUpdated(
            echo_proto::echo::gateway::v1::PresenceUpdated {
                identity_id: "alice".into(),
                status: 2, // DND
                activity: None,
            },
        ));
        assert_eq!(model.presence_of("alice"), Some(2));
    }

    #[test]
    fn apply_event_presence_updated_overwrites() {
        let transport = MockTransport::new();
        let model = build_model(transport);
        model.apply_event(&EchoEvent::PresenceUpdated(
            echo_proto::echo::gateway::v1::PresenceUpdated {
                identity_id: "alice".into(),
                status: 1,
                activity: None,
            },
        ));
        assert_eq!(model.presence_of("alice"), Some(1));
        model.apply_event(&EchoEvent::PresenceUpdated(
            echo_proto::echo::gateway::v1::PresenceUpdated {
                identity_id: "alice".into(),
                status: 3,
                activity: None,
            },
        ));
        assert_eq!(model.presence_of("alice"), Some(3));
    }

    // ── apply_event: ChannelCreated (DM) ────────────────────────────

    #[test]
    fn apply_event_channel_created_dm_adds_to_dm_list() {
        let transport = MockTransport::new();
        let model = build_model(transport);
        model.apply_event(&EchoEvent::ChannelCreated(
            echo_proto::echo::gateway::v1::ChannelCreated {
                channel_id: "dm-1".into(),
                guild_id: String::new(),
                channel_type: "CHANNEL_TYPE_DM".into(),
                name: "DM with Alice".into(),
                parent_channel_id: None,
            },
        ));
        let dms = model.dm_channels();
        assert_eq!(dms.len(), 1);
        assert_eq!(dms[0].channel_id, "dm-1");
        assert_eq!(dms[0].r#type, 1);
    }

    #[test]
    fn apply_event_channel_created_non_dm_ignored() {
        let transport = MockTransport::new();
        let model = build_model(transport);
        model.apply_event(&EchoEvent::ChannelCreated(
            echo_proto::echo::gateway::v1::ChannelCreated {
                channel_id: "ch-new".into(),
                guild_id: "g1".into(),
                channel_type: "CHANNEL_TYPE_TEXT".into(),
                name: "new-channel".into(),
                parent_channel_id: None,
            },
        ));
        assert!(model.dm_channels().is_empty());
    }

    // ── async: send_message ─────────────────────────────────────────

    #[tokio::test]
    async fn send_message_appends_to_local_state() {
        let transport = MockTransport::new();
        *transport.send_message_result.lock().unwrap() = Ok(make_msg("m1", "ch1", "hi"));
        let model = build_model(transport);
        // Login to set identity_id for the message
        model.login("alice", "hunter2").await.unwrap();

        model.send_message("ch1", "hi").await.unwrap();
        let msgs = model.messages_for("ch1");
        assert_eq!(msgs.len(), 1);
        assert_eq!(msgs[0].message_id, "m1");
        assert_eq!(msgs[0].content, "hi");
    }

    #[tokio::test]
    async fn send_message_dispatches_to_sdk() {
        let transport = MockTransport::new();
        *transport.send_message_result.lock().unwrap() = Ok(make_msg("m1", "ch1", "hi"));
        let model = build_model(transport);
        model.login("alice", "hunter2").await.unwrap();

        model.send_message("ch1", "hi").await.unwrap();
        // Message present in state proves send_message was dispatched to the mock
        assert!(!model.messages_for("ch1").is_empty());
    }

    // ── async: edit_message ─────────────────────────────────────────

    #[tokio::test]
    async fn edit_message_updates_local_content() {
        let transport = MockTransport::new();
        *transport.edit_message_result.lock().unwrap() =
            Ok(make_msg("m1", "ch1", "updated"));
        let model = build_model(transport);
        model.login("alice", "hunter2").await.unwrap();
        // Seed a message
        {
            let mut msgs = model.messages.borrow_mut();
            let channel_msgs = msgs.entry("ch1".into()).or_default();
            channel_msgs.push(make_msg("m1", "ch1", "old"));
        }

        model.edit_message("m1", "updated").await.unwrap();
        let msgs = model.messages_for("ch1");
        assert_eq!(msgs[0].content, "updated");
    }

    // ── async: load_guilds ──────────────────────────────────────────

    #[tokio::test]
    async fn load_guilds_populates_from_server() {
        let transport = MockTransport::new();
        let test_guild = echo_proto::echo::messaging::v1::Guild {
            guild_id: "g1".into(),
            name: "Test Guild".into(),
            description: String::new(),
            icon_url: String::new(),
            owner_identity_id: "owner1".into(),
            join_policy: 0,
            max_thread_depth: 3,
            max_message_length: 4000,
            max_file_size_bytes: 8_388_608,
            moderation_mode: 0,
        };
        *transport.list_guilds_result.lock().unwrap() =
            Ok((vec![test_guild], None));
        let model = build_model(transport);

        model.load_guilds().await.unwrap();
        let guilds = model.guilds();
        assert_eq!(guilds.len(), 1);
        assert_eq!(guilds[0].guild_id, "g1");
        assert_eq!(guilds[0].name, "Test Guild");
    }

    #[tokio::test]
    async fn load_guilds_falls_back_to_cache() {
        let transport = MockTransport::new();
        *transport.list_guilds_result.lock().unwrap() = Err(EchoError {
            code: "unavailable".into(),
            message: "server down".into(),
        });
        let mut model = build_model(transport);

        // Set up cache with test data
        let cache = MessageCache::open_in_memory().unwrap();
        let cached_guild = echo_proto::echo::messaging::v1::Guild {
            guild_id: "g_cached".into(),
            name: "Cached Guild".into(),
            description: String::new(),
            icon_url: String::new(),
            owner_identity_id: "owner1".into(),
            join_policy: 0,
            max_thread_depth: 3,
            max_message_length: 4000,
            max_file_size_bytes: 8_388_608,
            moderation_mode: 0,
        };
        cache.upsert_guild(&cached_guild).unwrap();
        model.set_cache(cache);

        model.load_guilds().await.unwrap();
        let guilds = model.guilds();
        assert_eq!(guilds.len(), 1);
        assert_eq!(guilds[0].guild_id, "g_cached");
    }

    // ── hydrate_from_cache ──────────────────────────────────────────

    #[test]
    fn hydrate_from_cache_loads_guilds_channels_personas() {
        let transport = MockTransport::new();
        let mut model = build_model(transport);

        let cache = MessageCache::open_in_memory().unwrap();
        let guild = echo_proto::echo::messaging::v1::Guild {
            guild_id: "g1".into(),
            name: "Test Guild".into(),
            description: String::new(),
            icon_url: String::new(),
            owner_identity_id: "owner1".into(),
            join_policy: 0,
            max_thread_depth: 3,
            max_message_length: 4000,
            max_file_size_bytes: 8_388_608,
            moderation_mode: 0,
        };
        cache.upsert_guild(&guild).unwrap();

        let channel = echo_proto::echo::messaging::v1::Channel {
            channel_id: "ch1".into(),
            guild_id: "g1".into(),
            r#type: 0,
            name: "general".into(),
            topic: String::new(),
            parent_channel_id: None,
            position: 0,
            is_archived: false,
        };
        cache.upsert_channel(&channel, "g1").unwrap();

        let persona = echo_proto::echo::messaging::v1::Persona {
            identity_id: "p1".into(),
            guild_id: "g1".into(),
            display_name: "Alice".into(),
            avatar_url: String::new(),
            role_ids: vec![],
            active: true,
        };
        cache.upsert_persona(&persona, "g1").unwrap();

        model.set_cache(cache);
        let hydration = model.hydrate_from_cache().unwrap();

        assert_eq!(hydration.guilds.len(), 1);
        assert_eq!(hydration.guilds[0].guild_id, "g1");
        assert_eq!(hydration.channels.len(), 1);
        assert_eq!(hydration.channels[0].1.len(), 1);
        assert_eq!(hydration.personas.len(), 1);
        assert_eq!(hydration.personas[0].1.len(), 1);
    }
}
