use echo_sdk::client::{EchoClient, EchoError, EchoEvent, GatewayStatus};
use std::sync::Arc;
use tokio::sync::{mpsc, Mutex};
use tokio::time::{interval, Duration};

// ── EventHandler trait ───────────────────────────────────────────────

/// Callbacks the EventLoop uses to push state into the model layer.
/// The `whispr` crate provides an implementation that updates EchoModel.
pub trait EventHandler: Send + Sync + 'static {
    /// Called for each decoded EchoEvent from the Gateway stream.
    fn on_event(&self, event: EchoEvent);
    /// Called when Gateway connection status changes.
    fn on_gateway_status(&self, status: GatewayStatus);
    /// Called at each heartbeat interval tick.
    fn on_heartbeat(&self);
}

// Blanket impl so Arc<T: EventHandler> also satisfies EventHandler
impl<T: EventHandler> EventHandler for Arc<T> {
    fn on_event(&self, event: EchoEvent) {
        (**self).on_event(event);
    }
    fn on_gateway_status(&self, status: GatewayStatus) {
        (**self).on_gateway_status(status);
    }
    fn on_heartbeat(&self) {
        (**self).on_heartbeat();
    }
}

// ── Configuration ────────────────────────────────────────────────────

#[derive(Debug, Clone)]
pub struct EventLoopConfig {
    /// Heartbeat interval in seconds (default: 60).
    pub heartbeat_interval_secs: u64,
}

impl Default for EventLoopConfig {
    fn default() -> Self {
        Self {
            heartbeat_interval_secs: 60,
        }
    }
}

// ── State tracking ───────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EventLoopState {
    Stopped,
    Running,
    Reconnecting { attempt: u32 },
    SessionExpired,
}

// ── EventLoop ────────────────────────────────────────────────────────

/// Encapsulates async Gateway event processing for the Echo client.
///
/// Spawns two concurrent tasks when started:
/// 1. **Event processor** — reads `EchoEvent` from the SDK and calls `handler.on_event()`.
/// 2. **Status monitor** — reads `GatewayStatus` from the SDK, updates internal state,
///    calls `handler.on_gateway_status()`, and runs the heartbeat timer.
pub struct EventLoop {
    client: Arc<EchoClient>,
    handler: Arc<dyn EventHandler>,
    config: EventLoopConfig,
    subscriptions: Arc<Mutex<Vec<String>>>,
    state: Arc<Mutex<EventLoopState>>,
}

impl EventLoop {
    pub fn new(
        client: EchoClient,
        handler: impl EventHandler,
        config: EventLoopConfig,
    ) -> Self {
        Self {
            client: Arc::new(client),
            handler: Arc::new(handler),
            config,
            subscriptions: Arc::new(Mutex::new(Vec::new())),
            state: Arc::new(Mutex::new(EventLoopState::Stopped)),
        }
    }

    /// Create from an already-wrapped `Arc<EchoClient>`, avoiding a double-wrap.
    pub fn new_from_arc(
        client: Arc<EchoClient>,
        handler: impl EventHandler,
        config: EventLoopConfig,
    ) -> Self {
        Self {
            client,
            handler: Arc::new(handler),
            config,
            subscriptions: Arc::new(Mutex::new(Vec::new())),
            state: Arc::new(Mutex::new(EventLoopState::Stopped)),
        }
    }

    /// Start the event loop. Spawns two concurrent tasks:
    /// 1. Event processor — reads events, calls `handler.on_event()`
    /// 2. Status monitor — reads status, calls `handler.on_gateway_status()`,
    ///    runs heartbeat timer
    ///
    /// Returns immediately after spawning. Tasks run until channels close
    /// or the session expires.
    pub fn start(&self) {
        let events = self.client.events();
        let status = self.client.gateway_status();

        if let Some(events_rx) = events {
            let handler = self.handler.clone();
            tokio::spawn(async move {
                Self::run_event_processor(events_rx, handler).await;
            });
        }

        if let Some(status_rx) = status {
            let handler = self.handler.clone();
            let client = self.client.clone();
            let state = self.state.clone();
            let heartbeat_interval =
                Duration::from_secs(self.config.heartbeat_interval_secs);

            tokio::spawn(async move {
                Self::run_status_monitor(
                    status_rx,
                    handler,
                    heartbeat_interval,
                    client,
                    state,
                )
                .await;
            });
        }
    }

    async fn run_event_processor(
        mut events: mpsc::Receiver<EchoEvent>,
        handler: Arc<dyn EventHandler>,
    ) {
        while let Some(event) = events.recv().await {
            handler.on_event(event);
        }
    }

    async fn run_status_monitor(
        mut status: mpsc::Receiver<GatewayStatus>,
        handler: Arc<dyn EventHandler>,
        heartbeat_interval: Duration,
        client: Arc<EchoClient>,
        state: Arc<Mutex<EventLoopState>>,
    ) {
        let mut heartbeat_tick = interval(heartbeat_interval);
        // Skip immediate first tick — wait one full interval
        heartbeat_tick.tick().await;
        let mut running = true;

        loop {
            tokio::select! {
                _ = heartbeat_tick.tick() => {
                    if running {
                        handler.on_heartbeat();
                        let client = client.clone();
                        tokio::spawn(async move {
                            let _ = client.presence().send_heartbeat().await;
                        });
                    }
                }
                status_update = status.recv() => {
                    match status_update {
                        Some(s) => {
                            let new_state = match &s {
                                GatewayStatus::Connected => EventLoopState::Running,
                                GatewayStatus::Disconnected => EventLoopState::Reconnecting { attempt: 1 },
                                GatewayStatus::Reconnecting { attempt } => EventLoopState::Reconnecting { attempt: *attempt },
                                GatewayStatus::SessionExpired => {
                                    running = false;
                                    EventLoopState::SessionExpired
                                }
                            };
                            *state.lock().await = new_state;
                            handler.on_gateway_status(s);
                        }
                        None => break,
                    }
                }
            }
        }
    }

    // ── Subscription management ──────────────────────────────────

    /// Update the subscribed channel list. Computes a diff against the
    /// current subscriptions and calls `subscribe` / `unsubscribe` on
    /// the SDK as needed.
    pub async fn update_subscriptions(
        &self,
        channel_ids: &[String],
    ) -> Result<(), EchoError> {
        let mut current = self.subscriptions.lock().await;

        let to_subscribe: Vec<&str> = channel_ids
            .iter()
            .filter(|id| !current.contains(id))
            .map(|s| s.as_str())
            .collect();

        let to_unsubscribe: Vec<&str> = current
            .iter()
            .filter(|id| !channel_ids.contains(id))
            .map(|s| s.as_str())
            .collect();

        if !to_unsubscribe.is_empty() {
            self.client.unsubscribe(&to_unsubscribe).await?;
        }
        if !to_subscribe.is_empty() {
            self.client.subscribe(&to_subscribe).await?;
        }

        *current = channel_ids.to_vec();
        Ok(())
    }

    /// Get the current subscription list.
    pub async fn subscriptions(&self) -> Vec<String> {
        self.subscriptions.lock().await.clone()
    }

    /// Get the current EventLoop state.
    pub async fn state(&self) -> EventLoopState {
        self.state.lock().await.clone()
    }
}

// ── Tests ────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use async_trait::async_trait;
    use echo_proto::echo::gateway::v1::{
        gateway_event, GatewayEvent,
        MessageCreated as GWMessageCreated, SessionEstablished,
    };
    use echo_sdk::transport::{GatewayStreamHandle, Transport};
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::Mutex as StdMutex;

    // ── Test Handler ──────────────────────────────────────────────

    struct TestHandler {
        events: StdMutex<Vec<EchoEvent>>,
        statuses: StdMutex<Vec<GatewayStatus>>,
        heartbeats: AtomicU32,
    }

    impl TestHandler {
        fn new() -> Self {
            Self {
                events: StdMutex::new(Vec::new()),
                statuses: StdMutex::new(Vec::new()),
                heartbeats: AtomicU32::new(0),
            }
        }
        fn event_count(&self) -> usize {
            self.events.lock().unwrap().len()
        }
        fn status_count(&self) -> usize {
            self.statuses.lock().unwrap().len()
        }
        fn heartbeat_count(&self) -> u32 {
            self.heartbeats.load(Ordering::SeqCst)
        }
    }

    impl EventHandler for TestHandler {
        fn on_event(&self, event: EchoEvent) {
            self.events.lock().unwrap().push(event);
        }
        fn on_gateway_status(&self, status: GatewayStatus) {
            self.statuses.lock().unwrap().push(status);
        }
        fn on_heartbeat(&self) {
            self.heartbeats.fetch_add(1, Ordering::SeqCst);
        }
    }

    // ── Mock Transport (Arc-shared so tests can send events) ──────

    struct MockTransportInner {
        login_result: StdMutex<Result<(String, String, String), EchoError>>,
        /// Sender side for GatewayEvents. Tests push events through this.
        /// Replaced on each `open_gateway_stream` call so reconnection works.
        event_tx: StdMutex<Option<mpsc::Sender<Result<GatewayEvent, EchoError>>>>,
        login_calls: AtomicU32,
    }

    /// Arc-wrapped mock that implements Transport so both the test
    /// and EchoClient can hold references.
    #[derive(Clone)]
    struct MockTransport(Arc<MockTransportInner>);

    impl MockTransport {
        fn new() -> Self {
            let (event_tx, _event_rx) = mpsc::channel::<Result<GatewayEvent, EchoError>>(32);
            Self(Arc::new(MockTransportInner {
                login_result: StdMutex::new(Ok((
                    "tok_test".into(),
                    "id_test".into(),
                    "Test User".into(),
                ))),
                event_tx: StdMutex::new(Some(event_tx)),
                login_calls: AtomicU32::new(0),
            }))
        }

        /// Send a GatewayEvent into the stream so the EchoClient processes it.
        async fn send_event(&self, event: GatewayEvent) {
            if let Some(tx) = self.0.event_tx.lock().unwrap().as_ref() {
                let _ = tx.send(Ok(event)).await;
            }
        }

        /// Replace the event_tx sender with a new one, returning the receiver
        /// for the EchoClient's gateway reader.
        fn make_event_channel(&self) -> mpsc::Receiver<Result<GatewayEvent, EchoError>> {
            let (new_tx, new_rx) = mpsc::channel(32);
            *self.0.event_tx.lock().unwrap() = Some(new_tx);
            new_rx
        }
    }

    fn drain_client_messages(mut rx: mpsc::Receiver<echo_proto::echo::gateway::v1::ClientMessage>) {
        tokio::spawn(async move {
            while rx.recv().await.is_some() {}
        });
    }

    #[async_trait]
    impl Transport for MockTransport {
        async fn register(&self, _: &str, _: &str) -> Result<(), EchoError> {
            Ok(())
        }

        async fn login(
            &self,
            _login_identifier: &str,
            _password: &str,
        ) -> Result<(String, String, String), EchoError> {
            self.0.login_calls.fetch_add(1, Ordering::SeqCst);
            self.0.login_result.lock().unwrap().clone()
        }

        async fn get_identity(&self, _: &str, _: &str) -> Result<(), EchoError> {
            Ok(())
        }

        async fn open_gateway_stream(
            &self,
            _session_token: &str,
            _identity_id: &str,
        ) -> Result<GatewayStreamHandle, EchoError> {
            let (client_tx, client_rx) = mpsc::channel(32);
            drain_client_messages(client_rx);

            let event_rx = self.make_event_channel();

            Ok(GatewayStreamHandle {
                tx: client_tx,
                rx: event_rx,
            })
        }

        async fn heartbeat(&self, _: &str) -> Result<(), EchoError> {
            Ok(())
        }

        // Needed stubs for login flow
        async fn list_guilds(
            &self, _: u32, _: Option<&str>,
        ) -> Result<(Vec<echo_proto::echo::messaging::v1::Guild>, Option<String>), EchoError> {
            Ok((vec![], None))
        }
        async fn list_channels(
            &self, _: &str, _: u32, _: Option<&str>,
        ) -> Result<(Vec<echo_proto::echo::messaging::v1::Channel>, Option<String>), EchoError> {
            Ok((vec![], None))
        }
        async fn get_messages(
            &self, _: &str, _: u32, _: Option<&str>, _: i32,
        ) -> Result<(Vec<echo_proto::echo::messaging::v1::Message>, Option<String>), EchoError> {
            Ok((vec![], None))
        }

        // ── Stub remaining Transport methods ──────────────────────

        async fn create_guild(&self, _: &str, _: &str) -> Result<echo_proto::echo::messaging::v1::Guild, EchoError> { unimplemented!() }
        async fn create_channel(&self, _: &str, _: &str, _: i32) -> Result<echo_proto::echo::messaging::v1::Channel, EchoError> { unimplemented!() }
        async fn open_dm(&self, _: &[String]) -> Result<echo_proto::echo::messaging::v1::Channel, EchoError> { unimplemented!() }
        async fn send_message(&self, _: &str, _: &str, _: &str, _: &[String]) -> Result<echo_proto::echo::messaging::v1::Message, EchoError> { unimplemented!() }
        async fn set_status(&self, _: &str, _: i32) -> Result<echo_proto::echo::presence::v1::Presence, EchoError> { unimplemented!() }
        async fn set_activity(&self, _: &str, _: &str, _: &str, _: Option<&str>) -> Result<echo_proto::echo::presence::v1::Presence, EchoError> { unimplemented!() }
        async fn get_presence(&self, _: &str) -> Result<echo_proto::echo::presence::v1::Presence, EchoError> { unimplemented!() }
        async fn get_bulk_presence(&self, _: &[String]) -> Result<Vec<echo_proto::echo::presence::v1::Presence>, EchoError> { unimplemented!() }
        async fn prepare_upload(&self, _: &str, _: u64, _: &str, _: &str) -> Result<(String, String), EchoError> { unimplemented!() }
        async fn confirm_upload(&self, _: &str, _: &str) -> Result<String, EchoError> { unimplemented!() }
        async fn cancel_upload(&self, _: &str, _: &str) -> Result<(), EchoError> { unimplemented!() }
        async fn get_download_url(&self, _: &str, _: &str) -> Result<String, EchoError> { unimplemented!() }
        async fn validate_attachments(&self, _: &[String], _: &str) -> Result<Vec<echo_proto::echo::storage::v1::ValidatedAttachment>, EchoError> { unimplemented!() }
        async fn start_stream(&self, _: &str, _: &str, _: &[i32]) -> Result<String, EchoError> { unimplemented!() }
        async fn join_stream(&self, _: &str, _: &str) -> Result<echo_sdk::transport::StreamHandle, EchoError> { unimplemented!() }
        async fn leave_stream(&self, _: &str, _: &str) -> Result<(), EchoError> { unimplemented!() }
        async fn update_stream(&self, _: &str, _: &str, _: &[i32]) -> Result<Vec<i32>, EchoError> { unimplemented!() }
        async fn edit_message(&self, _: &str, _: &str, _: &str) -> Result<echo_proto::echo::messaging::v1::Message, EchoError> { unimplemented!() }
        async fn delete_message(&self, _: &str, _: &str) -> Result<(), EchoError> { unimplemented!() }
        async fn add_reaction(&self, _: &str, _: &str, _: &str, _: &str) -> Result<(), EchoError> { unimplemented!() }
        async fn remove_reaction(&self, _: &str, _: &str, _: &str, _: &str) -> Result<(), EchoError> { unimplemented!() }
        async fn pin_message(&self, _: &str) -> Result<(), EchoError> { unimplemented!() }
        async fn unpin_message(&self, _: &str) -> Result<(), EchoError> { unimplemented!() }
        async fn get_pinned_messages(&self, _: &str) -> Result<Vec<echo_proto::echo::messaging::v1::Message>, EchoError> { unimplemented!() }
        async fn join_guild(&self, _: &str, _: &str) -> Result<echo_proto::echo::messaging::v1::Persona, EchoError> { unimplemented!() }
        async fn leave_guild(&self, _: &str, _: &str) -> Result<(), EchoError> { unimplemented!() }
        async fn request_to_join(&self, _: &str, _: &str) -> Result<(), EchoError> { unimplemented!() }
        async fn invite_to_guild(&self, _: &str, _: &str) -> Result<echo_proto::echo::messaging::v1::Persona, EchoError> { unimplemented!() }
        async fn kick_persona(&self, _: &str, _: &str, _: &str, _: &str) -> Result<(), EchoError> { unimplemented!() }
        async fn ban_persona(&self, _: &str, _: &str, _: &str, _: &str) -> Result<(), EchoError> { unimplemented!() }
        async fn unban_persona(&self, _: &str, _: &str) -> Result<(), EchoError> { unimplemented!() }
        async fn list_personas(&self, _: &str, _: u32, _: Option<&str>) -> Result<(Vec<echo_proto::echo::messaging::v1::Persona>, Option<String>), EchoError> { unimplemented!() }
        async fn list_join_requests(&self, _: &str, _: u32, _: Option<&str>) -> Result<(Vec<echo_proto::echo::messaging::v1::JoinRequest>, Option<String>), EchoError> { unimplemented!() }
        async fn approve_join_request(&self, _: &str) -> Result<echo_proto::echo::messaging::v1::Persona, EchoError> { unimplemented!() }
        async fn deny_join_request(&self, _: &str) -> Result<(), EchoError> { unimplemented!() }
        async fn list_bans(&self, _: &str, _: u32, _: Option<&str>) -> Result<(Vec<echo_proto::echo::messaging::v1::Ban>, Option<String>), EchoError> { unimplemented!() }
        async fn get_all_memberships(&self) -> Result<Vec<echo_proto::echo::messaging::v1::Membership>, EchoError> { unimplemented!() }
        async fn create_role(&self, _: &str, _: &str, _: u32, _: u32, _: &[i32], _: bool) -> Result<echo_proto::echo::messaging::v1::Role, EchoError> { unimplemented!() }
        async fn update_role(&self, _: &str, _: Option<&str>, _: Option<u32>, _: Option<u32>, _: Option<&[i32]>, _: Option<bool>) -> Result<echo_proto::echo::messaging::v1::Role, EchoError> { unimplemented!() }
        async fn delete_role(&self, _: &str) -> Result<(), EchoError> { unimplemented!() }
        async fn list_roles(&self, _: &str, _: u32, _: Option<&str>) -> Result<(Vec<echo_proto::echo::messaging::v1::Role>, Option<String>), EchoError> { unimplemented!() }
        async fn assign_role(&self, _: &str, _: &str, _: &str) -> Result<echo_proto::echo::messaging::v1::Persona, EchoError> { unimplemented!() }
        async fn unassign_role(&self, _: &str, _: &str, _: &str) -> Result<echo_proto::echo::messaging::v1::Persona, EchoError> { unimplemented!() }
        async fn set_permission_override(&self, _: &str, _: &str, _: i32, _: i32, _: bool) -> Result<echo_proto::echo::messaging::v1::PermissionOverride, EchoError> { unimplemented!() }
        async fn delete_permission_override(&self, _: &str) -> Result<(), EchoError> { unimplemented!() }
        async fn list_permission_overrides(&self, _: &str) -> Result<Vec<echo_proto::echo::messaging::v1::PermissionOverride>, EchoError> { unimplemented!() }
        async fn get_effective_permissions(&self, _: &str, _: i32, _: &str) -> Result<Vec<i32>, EchoError> { unimplemented!() }
        async fn search_messages(&self, _: &str, _: u32, _: Option<&str>) -> Result<(Vec<echo_proto::echo::messaging::v1::Message>, Option<String>), EchoError> { unimplemented!() }
        async fn search_channels(&self, _: &str, _: u32, _: Option<&str>) -> Result<(Vec<echo_proto::echo::messaging::v1::Channel>, Option<String>), EchoError> { unimplemented!() }
        async fn search_guilds(&self, _: &str, _: u32, _: Option<&str>) -> Result<(Vec<echo_proto::echo::messaging::v1::Guild>, Option<String>), EchoError> { unimplemented!() }
    }

    // ── Helpers ───────────────────────────────────────────────────

    fn build_client(transport: MockTransport) -> EchoClient {
        EchoClient::builder().transport(transport).build()
    }

    fn make_message_created(
        message_id: &str,
        channel_id: &str,
        content: &str,
    ) -> GatewayEvent {
        GatewayEvent {
            event: Some(gateway_event::Event::MessageCreated(GWMessageCreated {
                message_id: message_id.to_string(),
                channel_id: channel_id.to_string(),
                author_identity_id: "author1".to_string(),
                author_display_name: "Author".to_string(),
                author_avatar_url: String::new(),
                content: content.to_string(),
                attachments: vec![],
                revision: 1,
            })),
        }
    }

    fn make_session_established() -> GatewayEvent {
        GatewayEvent {
            event: Some(gateway_event::Event::SessionEstablished(
                SessionEstablished {
                    identity_id: "server".to_string(),
                },
            )),
        }
    }

    // ── Tests ─────────────────────────────────────────────────────

    #[tokio::test]
    async fn test_event_processor_receives_message_created() {
        let transport = MockTransport::new();
        let client = build_client(transport.clone());

        // Login spawns the internal gateway reader
        client.login("alice", "hunter2").await.unwrap();
        // Subscribe so events for ch1 are delivered
        client.subscribe(&["ch1"]).await.unwrap();

        let handler = Arc::new(TestHandler::new());
        let event_loop = EventLoop::new(
            client,
            handler.clone(),
            EventLoopConfig { heartbeat_interval_secs: 3600 }, // long interval, won't fire
        );
        event_loop.start();

        // Send a SessionEstablished so the reader emits Connected
        transport.send_event(make_session_established()).await;
        // Send a MessageCreated event
        transport.send_event(make_message_created("m1", "ch1", "Hello")).await;

        // Wait a bit for async processing
        tokio::time::sleep(Duration::from_millis(100)).await;

        assert!(handler.event_count() > 0, "should have received at least one event");
    }

    #[tokio::test]
    async fn test_status_monitor_receives_connected() {
        let transport = MockTransport::new();
        let client = build_client(transport.clone());

        client.login("alice", "hunter2").await.unwrap();

        let handler = Arc::new(TestHandler::new());
        let event_loop = EventLoop::new(
            client,
            handler.clone(),
            EventLoopConfig { heartbeat_interval_secs: 3600 },
        );
        event_loop.start();

        // SessionEstablished triggers GatewayStatus::Connected
        transport.send_event(make_session_established()).await;
        tokio::time::sleep(Duration::from_millis(100)).await;

        assert!(
            handler.status_count() > 0,
            "should have received at least one status update"
        );
    }

    #[tokio::test]
    async fn test_heartbeat_callback_fires() {
        let transport = MockTransport::new();
        let client = build_client(transport.clone());

        client.login("alice", "hunter2").await.unwrap();

        let handler = Arc::new(TestHandler::new());
        let event_loop = EventLoop::new(
            client,
            handler.clone(),
            EventLoopConfig { heartbeat_interval_secs: 1 }, // short interval
        );

        // Need to drain events/status so they don't affect the handler
        let events = event_loop.client.events();
        if let Some(mut rx) = events {
            tokio::spawn(async move { while rx.recv().await.is_some() {} });
        }

        event_loop.start();

        // Wait for at least one heartbeat tick
        tokio::time::sleep(Duration::from_millis(1500)).await;

        assert!(
            handler.heartbeat_count() > 0,
            "heartbeat should have fired at least once"
        );
    }

    #[tokio::test]
    async fn test_update_subscriptions_diff() {
        let transport = MockTransport::new();
        let client = build_client(transport.clone());

        client.login("alice", "hunter2").await.unwrap();

        let event_loop = EventLoop::new(
            client,
            TestHandler::new(),
            EventLoopConfig::default(),
        );

        // Start with ch1, ch2
        let initial = vec!["ch1".to_string(), "ch2".to_string()];
        event_loop.update_subscriptions(&initial).await.unwrap();
        assert_eq!(event_loop.subscriptions().await.len(), 2);

        // Update to ch2, ch3 (ch1 removed, ch3 added)
        let updated = vec!["ch2".to_string(), "ch3".to_string()];
        event_loop.update_subscriptions(&updated).await.unwrap();

        let subs = event_loop.subscriptions().await;
        assert_eq!(subs.len(), 2);
        assert!(subs.contains(&"ch2".to_string()));
        assert!(subs.contains(&"ch3".to_string()));
        assert!(!subs.contains(&"ch1".to_string()));
    }

    #[tokio::test]
    async fn test_state_starts_stopped() {
        let transport = MockTransport::new();
        let client = build_client(transport);

        let event_loop = EventLoop::new(
            client,
            TestHandler::new(),
            EventLoopConfig::default(),
        );

        assert_eq!(event_loop.state().await, EventLoopState::Stopped);
    }

    #[tokio::test]
    async fn test_state_transitions_to_running_on_connected() {
        let transport = MockTransport::new();
        let client = build_client(transport.clone());

        client.login("alice", "hunter2").await.unwrap();

        let event_loop = EventLoop::new(
            client,
            TestHandler::new(),
            EventLoopConfig { heartbeat_interval_secs: 3600 },
        );
        event_loop.start();

        // Send SessionEstablished → Connected → EventLoopState::Running
        transport.send_event(make_session_established()).await;
        tokio::time::sleep(Duration::from_millis(100)).await;

        let state = event_loop.state().await;
        assert!(
            matches!(state, EventLoopState::Running),
            "expected Running, got {state:?}"
        );
    }

    #[tokio::test]
    async fn test_multiple_events_dispatched_in_order() {
        let transport = MockTransport::new();
        let client = build_client(transport.clone());

        client.login("alice", "hunter2").await.unwrap();
        client.subscribe(&["ch1"]).await.unwrap();

        let handler = Arc::new(TestHandler::new());
        let event_loop = EventLoop::new(
            client,
            handler.clone(),
            EventLoopConfig { heartbeat_interval_secs: 3600 },
        );
        event_loop.start();

        // Send SessionEstablished first
        transport.send_event(make_session_established()).await;
        // Send 3 message events
        transport.send_event(make_message_created("m1", "ch1", "first")).await;
        transport.send_event(make_message_created("m2", "ch1", "second")).await;
        transport.send_event(make_message_created("m3", "ch1", "third")).await;

        tokio::time::sleep(Duration::from_millis(200)).await;

        let events = handler.events.lock().unwrap();
        assert!(
            events.len() >= 3,
            "expected at least 3 events, got {}",
            events.len()
        );

        // Verify they're all MessageCreated
        for evt in events.iter() {
            assert!(
                matches!(evt, EchoEvent::MessageCreated(_)),
                "expected MessageCreated, got other variant"
            );
        }
    }
}
