use echo_proto::echo::messaging::v1::{Channel, Guild, Message, Persona};
use rusqlite::{params, Connection};
use serde_json;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug)]
pub struct CacheError {
    pub message: String,
}

impl std::fmt::Display for CacheError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "CacheError: {}", self.message)
    }
}

impl std::error::Error for CacheError {}

impl From<rusqlite::Error> for CacheError {
    fn from(e: rusqlite::Error) -> Self {
        Self {
            message: e.to_string(),
        }
    }
}

impl From<serde_json::Error> for CacheError {
    fn from(e: serde_json::Error) -> Self {
        Self {
            message: format!("JSON error: {e}"),
        }
    }
}

/// SQLite-backed cache for Echo data: Guilds, Channels, Messages, Personas, Preferences.
///
/// Stores protobuf types as JSON text blobs. Provides startup hydration for EchoModel.
pub struct MessageCache {
    conn: Connection,
}

impl MessageCache {
    /// Open or create the SQLite database at the given path.
    /// Creates tables and indexes if they don't exist.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, CacheError> {
        let conn = Connection::open(path)?;
        let cache = Self { conn };
        cache.run_migrations()?;
        Ok(cache)
    }

    /// Open an in-memory database (for testing).
    pub fn open_in_memory() -> Result<Self, CacheError> {
        let conn = Connection::open_in_memory()?;
        let cache = Self { conn };
        cache.run_migrations()?;
        Ok(cache)
    }

    fn run_migrations(&self) -> Result<(), CacheError> {
        self.conn.execute_batch(
            "
            CREATE TABLE IF NOT EXISTS guilds (
                guild_id TEXT PRIMARY KEY,
                data TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS channels (
                channel_id TEXT NOT NULL,
                guild_id TEXT NOT NULL,
                data TEXT NOT NULL,
                PRIMARY KEY (channel_id, guild_id)
            );

            CREATE TABLE IF NOT EXISTS messages (
                message_id TEXT NOT NULL,
                channel_id TEXT NOT NULL,
                data TEXT NOT NULL,
                epoch_ms INTEGER NOT NULL,
                PRIMARY KEY (message_id, channel_id)
            );

            CREATE INDEX IF NOT EXISTS idx_messages_channel_epoch
                ON messages(channel_id, epoch_ms);

            CREATE TABLE IF NOT EXISTS personas (
                persona_id TEXT NOT NULL,
                guild_id TEXT NOT NULL,
                data TEXT NOT NULL,
                PRIMARY KEY (persona_id, guild_id)
            );

            CREATE TABLE IF NOT EXISTS preferences (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL
            );
            ",
        )?;
        Ok(())
    }

    fn now_ms() -> i64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as i64
    }

    // -- Guilds --

    pub fn upsert_guild(&self, guild: &Guild) -> Result<(), CacheError> {
        let data = serde_json::to_string(guild)?;
        self.conn.execute(
            "INSERT OR REPLACE INTO guilds (guild_id, data) VALUES (?1, ?2)",
            params![guild.guild_id, data],
        )?;
        Ok(())
    }

    pub fn load_guilds(&self) -> Result<Vec<Guild>, CacheError> {
        let mut stmt = self.conn.prepare("SELECT data FROM guilds")?;
        let rows = stmt.query_map([], |row| {
            let data: String = row.get(0)?;
            Ok(data)
        })?;

        let mut guilds = Vec::new();
        for row in rows {
            let data = row?;
            let guild: Guild = serde_json::from_str(&data)?;
            guilds.push(guild);
        }
        Ok(guilds)
    }

    // -- Channels --

    pub fn upsert_channel(&self, channel: &Channel, guild_id: &str) -> Result<(), CacheError> {
        let data = serde_json::to_string(channel)?;
        self.conn.execute(
            "INSERT OR REPLACE INTO channels (channel_id, guild_id, data) VALUES (?1, ?2, ?3)",
            params![channel.channel_id, guild_id, data],
        )?;
        Ok(())
    }

    pub fn load_channels(&self, guild_id: &str) -> Result<Vec<Channel>, CacheError> {
        let mut stmt = self
            .conn
            .prepare("SELECT data FROM channels WHERE guild_id = ?1")?;
        let rows = stmt.query_map(params![guild_id], |row| {
            let data: String = row.get(0)?;
            Ok(data)
        })?;

        let mut channels = Vec::new();
        for row in rows {
            let data = row?;
            let channel: Channel = serde_json::from_str(&data)?;
            channels.push(channel);
        }
        Ok(channels)
    }

    // -- Messages --

    pub fn insert_message(&self, message: &Message, channel_id: &str) -> Result<(), CacheError> {
        let data = serde_json::to_string(message)?;
        let epoch_ms = Self::now_ms();
        self.conn.execute(
            "INSERT OR IGNORE INTO messages (message_id, channel_id, data, epoch_ms) VALUES (?1, ?2, ?3, ?4)",
            params![message.message_id, channel_id, data, epoch_ms],
        )?;
        Ok(())
    }

    pub fn load_messages(
        &self,
        channel_id: &str,
        cursor: Option<i64>,
        page_size: u32,
    ) -> Result<Vec<Message>, CacheError> {
        let mut stmt = self.conn.prepare(
            "SELECT data FROM messages WHERE channel_id = ?1 AND (?2 IS NULL OR epoch_ms > ?2) ORDER BY epoch_ms ASC LIMIT ?3",
        )?;

        let rows = stmt.query_map(params![channel_id, cursor, page_size], |row| {
            let data: String = row.get(0)?;
            Ok(data)
        })?;

        let mut messages = Vec::new();
        for row in rows {
            let data = row?;
            let message: Message = serde_json::from_str(&data)?;
            messages.push(message);
        }
        Ok(messages)
    }

    // -- Personas --

    pub fn upsert_persona(&self, persona: &Persona, guild_id: &str) -> Result<(), CacheError> {
        let data = serde_json::to_string(persona)?;
        self.conn.execute(
            "INSERT OR REPLACE INTO personas (persona_id, guild_id, data) VALUES (?1, ?2, ?3)",
            params![persona.identity_id, guild_id, data],
        )?;
        Ok(())
    }

    pub fn load_personas(&self, guild_id: &str) -> Result<Vec<Persona>, CacheError> {
        let mut stmt = self
            .conn
            .prepare("SELECT data FROM personas WHERE guild_id = ?1")?;
        let rows = stmt.query_map(params![guild_id], |row| {
            let data: String = row.get(0)?;
            Ok(data)
        })?;

        let mut personas = Vec::new();
        for row in rows {
            let data = row?;
            let persona: Persona = serde_json::from_str(&data)?;
            personas.push(persona);
        }
        Ok(personas)
    }

    // -- Preferences --

    pub fn get_preference(&self, key: &str) -> Result<Option<String>, CacheError> {
        let mut stmt = self
            .conn
            .prepare("SELECT value FROM preferences WHERE key = ?1")?;
        let mut rows = stmt.query_map(params![key], |row| {
            let value: String = row.get(0)?;
            Ok(value)
        })?;

        match rows.next() {
            Some(Ok(value)) => Ok(Some(value)),
            Some(Err(e)) => Err(CacheError::from(e)),
            None => Ok(None),
        }
    }

    pub fn set_preference(&self, key: &str, value: &str) -> Result<(), CacheError> {
        self.conn.execute(
            "INSERT OR REPLACE INTO preferences (key, value) VALUES (?1, ?2)",
            params![key, value],
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_test_guild(id: &str, name: &str) -> Guild {
        Guild {
            guild_id: id.to_string(),
            name: name.to_string(),
            description: String::new(),
            icon_url: String::new(),
            owner_identity_id: "owner1".to_string(),
            join_policy: 0,
            max_thread_depth: 3,
            max_message_length: 4000,
            max_file_size_bytes: 8_388_608,
            moderation_mode: 0,
        }
    }

    fn make_test_channel(id: &str, guild_id: &str, name: &str) -> Channel {
        Channel {
            channel_id: id.to_string(),
            guild_id: guild_id.to_string(),
            r#type: 0,
            name: name.to_string(),
            topic: String::new(),
            parent_channel_id: None,
            position: 0,
            is_archived: false,
        }
    }

    fn make_test_message(id: &str, channel_id: &str, content: &str) -> Message {
        Message {
            message_id: id.to_string(),
            channel_id: channel_id.to_string(),
            author_identity_id: "author1".to_string(),
            content: content.to_string(),
            attachments: vec![],
            revision: 1,
            deleted: false,
        }
    }

    fn make_test_persona(identity_id: &str, guild_id: &str, display_name: &str) -> Persona {
        Persona {
            identity_id: identity_id.to_string(),
            guild_id: guild_id.to_string(),
            display_name: display_name.to_string(),
            avatar_url: String::new(),
            role_ids: vec![],
            active: true,
        }
    }

    // ── Guilds ───────────────────────────────────────────────────────

    #[test]
    fn test_create_tables() {
        let cache = MessageCache::open_in_memory().unwrap();
        let count: i64 = cache
            .conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name IN ('guilds','channels','messages','personas','preferences')",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(count, 5, "all 5 tables should exist");
    }

    #[test]
    fn test_upsert_and_load_guilds() {
        let cache = MessageCache::open_in_memory().unwrap();
        let guild = make_test_guild("g1", "Test Guild");
        cache.upsert_guild(&guild).unwrap();

        let loaded = cache.load_guilds().unwrap();
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].guild_id, "g1");
        assert_eq!(loaded[0].name, "Test Guild");
    }

    #[test]
    fn test_upsert_guild_is_idempotent() {
        let cache = MessageCache::open_in_memory().unwrap();
        let guild = make_test_guild("g1", "First");
        cache.upsert_guild(&guild).unwrap();

        let guild2 = make_test_guild("g1", "Updated");
        cache.upsert_guild(&guild2).unwrap();

        let loaded = cache.load_guilds().unwrap();
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].name, "Updated");
    }

    // ── Channels ─────────────────────────────────────────────────────

    #[test]
    fn test_load_channels_by_guild() {
        let cache = MessageCache::open_in_memory().unwrap();
        let ch1 = make_test_channel("ch1", "guild_a", "general");
        let ch2 = make_test_channel("ch2", "guild_a", "random");
        let ch3 = make_test_channel("ch3", "guild_b", "lobby");

        cache.upsert_channel(&ch1, "guild_a").unwrap();
        cache.upsert_channel(&ch2, "guild_a").unwrap();
        cache.upsert_channel(&ch3, "guild_b").unwrap();

        let a_channels = cache.load_channels("guild_a").unwrap();
        assert_eq!(a_channels.len(), 2);

        let b_channels = cache.load_channels("guild_b").unwrap();
        assert_eq!(b_channels.len(), 1);
    }

    #[test]
    fn test_upsert_channel_is_idempotent() {
        let cache = MessageCache::open_in_memory().unwrap();
        let ch = make_test_channel("ch1", "g1", "general");
        cache.upsert_channel(&ch, "g1").unwrap();

        let ch2 = make_test_channel("ch1", "g1", "general-changed");
        cache.upsert_channel(&ch2, "g1").unwrap();

        let loaded = cache.load_channels("g1").unwrap();
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].name, "general-changed");
    }

    // ── Messages ─────────────────────────────────────────────────────

    #[test]
    fn test_insert_and_load_messages() {
        let cache = MessageCache::open_in_memory().unwrap();
        let msg1 = make_test_message("m1", "ch1", "Hello");
        let msg2 = make_test_message("m2", "ch1", "World");

        cache.insert_message(&msg1, "ch1").unwrap();
        cache.insert_message(&msg2, "ch1").unwrap();

        let loaded = cache.load_messages("ch1", None, 50).unwrap();
        assert_eq!(loaded.len(), 2);
        assert_eq!(loaded[0].content, "Hello");
        assert_eq!(loaded[1].content, "World");
    }

    #[test]
    fn test_message_deduplication() {
        let cache = MessageCache::open_in_memory().unwrap();
        let msg = make_test_message("m1", "ch1", "Hello");

        cache.insert_message(&msg, "ch1").unwrap();
        cache.insert_message(&msg, "ch1").unwrap();
        cache.insert_message(&msg, "ch1").unwrap();

        let loaded = cache.load_messages("ch1", None, 50).unwrap();
        assert_eq!(loaded.len(), 1);
    }

    #[test]
    fn test_message_pagination_cursor() {
        let cache = MessageCache::open_in_memory().unwrap();

        // Insert 5 messages with sleeps to ensure distinct timestamps
        for i in 0..5 {
            let msg = make_test_message(&format!("m{i}"), "ch1", &format!("msg{i}"));
            cache.insert_message(&msg, "ch1").unwrap();
            std::thread::sleep(std::time::Duration::from_millis(2));
        }

        let all = cache.load_messages("ch1", None, 50).unwrap();
        assert_eq!(all.len(), 5);

        // Get the epoch_ms of the 2nd message (index 1) to use as cursor.
        let cursor: i64 = cache
            .conn
            .query_row(
                "SELECT epoch_ms FROM messages WHERE channel_id = ?1 AND message_id = ?2",
                params!["ch1", "m1"],
                |row| row.get(0),
            )
            .unwrap();

        let remaining = cache.load_messages("ch1", Some(cursor), 50).unwrap();
        assert!(
            remaining.len() >= 3,
            "expected at least 3 messages after cursor (m1), got {}",
            remaining.len()
        );
    }

    #[test]
    fn test_message_chronological_order() {
        let cache = MessageCache::open_in_memory().unwrap();

        // Insert messages, pausing slightly between to ensure timestamp ordering
        let msgs = vec![
            make_test_message("m0", "ch1", "first"),
            make_test_message("m1", "ch1", "second"),
            make_test_message("m2", "ch1", "third"),
        ];

        for msg in &msgs {
            cache.insert_message(msg, "ch1").unwrap();
            std::thread::sleep(std::time::Duration::from_millis(5));
        }

        let loaded = cache.load_messages("ch1", None, 50).unwrap();
        assert_eq!(loaded.len(), 3);
        // Verify ASC order (inserted in order, so this should hold)
        assert_eq!(loaded[0].message_id, "m0");
        assert_eq!(loaded[1].message_id, "m1");
        assert_eq!(loaded[2].message_id, "m2");
    }

    #[test]
    fn test_load_messages_empty_channel() {
        let cache = MessageCache::open_in_memory().unwrap();
        let loaded = cache.load_messages("nonexistent", None, 50).unwrap();
        assert!(loaded.is_empty());
    }

    // ── Personas ─────────────────────────────────────────────────────

    #[test]
    fn test_upsert_and_load_personas() {
        let cache = MessageCache::open_in_memory().unwrap();
        let p1 = make_test_persona("uid1", "g1", "Alice");
        let p2 = make_test_persona("uid2", "g1", "Bob");
        let p3 = make_test_persona("uid3", "g2", "Charlie");

        cache.upsert_persona(&p1, "g1").unwrap();
        cache.upsert_persona(&p2, "g1").unwrap();
        cache.upsert_persona(&p3, "g2").unwrap();

        let g1_personas = cache.load_personas("g1").unwrap();
        assert_eq!(g1_personas.len(), 2);

        let g2_personas = cache.load_personas("g2").unwrap();
        assert_eq!(g2_personas.len(), 1);
        assert_eq!(g2_personas[0].display_name, "Charlie");
    }

    #[test]
    fn test_upsert_persona_is_idempotent() {
        let cache = MessageCache::open_in_memory().unwrap();
        let p = make_test_persona("uid1", "g1", "Alice");
        cache.upsert_persona(&p, "g1").unwrap();

        let p2 = make_test_persona("uid1", "g1", "AliceUpdated");
        cache.upsert_persona(&p2, "g1").unwrap();

        let loaded = cache.load_personas("g1").unwrap();
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].display_name, "AliceUpdated");
    }

    // ── Preferences ──────────────────────────────────────────────────

    #[test]
    fn test_preferences_roundtrip() {
        let cache = MessageCache::open_in_memory().unwrap();
        cache.set_preference("theme", "dark").unwrap();
        let value = cache.get_preference("theme").unwrap();
        assert_eq!(value, Some("dark".to_string()));
    }

    #[test]
    fn test_preference_overwrite() {
        let cache = MessageCache::open_in_memory().unwrap();
        cache.set_preference("theme", "dark").unwrap();
        cache.set_preference("theme", "light").unwrap();
        let value = cache.get_preference("theme").unwrap();
        assert_eq!(value, Some("light".to_string()));
    }

    #[test]
    fn test_preference_missing_key() {
        let cache = MessageCache::open_in_memory().unwrap();
        let value = cache.get_preference("nonexistent").unwrap();
        assert_eq!(value, None);
    }

    #[test]
    fn test_multiple_preferences() {
        let cache = MessageCache::open_in_memory().unwrap();
        cache.set_preference("theme", "dark").unwrap();
        cache.set_preference("last_guild", "g1").unwrap();
        cache.set_preference("last_channel", "ch1").unwrap();

        assert_eq!(
            cache.get_preference("theme").unwrap(),
            Some("dark".to_string())
        );
        assert_eq!(
            cache.get_preference("last_guild").unwrap(),
            Some("g1".to_string())
        );
        assert_eq!(
            cache.get_preference("last_channel").unwrap(),
            Some("ch1".to_string())
        );
    }

    // ── Edge cases ───────────────────────────────────────────────────

    #[test]
    fn test_load_messages_respects_page_size() {
        let cache = MessageCache::open_in_memory().unwrap();

        for i in 0..10 {
            let msg = make_test_message(&format!("m{i}"), "ch1", &format!("msg{i}"));
            cache.insert_message(&msg, "ch1").unwrap();
            std::thread::sleep(std::time::Duration::from_millis(1));
        }

        let page = cache.load_messages("ch1", None, 3).unwrap();
        assert_eq!(page.len(), 3);
    }

    #[test]
    fn test_cache_error_display() {
        let err = CacheError {
            message: "test error".into(),
        };
        assert_eq!(format!("{err}"), "CacheError: test error");
    }
}
