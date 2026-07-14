use echo_sdk::client::{EchoEvent, GatewayStatus};
use tokio::sync::mpsc;
use whispr_core::event_loop::EventHandler;

// ── Events bridged from tokio → gpui ───────────────────────────────

/// Internal events sent from the `EventHandler` (tokio thread) through
/// the channel to the gpui thread.
#[derive(Debug)]
pub enum GuiBridgeEvent {
    GatewayEvent(EchoEvent),
    GatewayStatus(GatewayStatus),
    Heartbeat,
}

// ── GuiEventHandler ────────────────────────────────────────────────

/// Implements `EventHandler` by forwarding events through an unbounded
/// channel to the gpui thread.
///
/// The gpui side drains the receiver in a `cx.spawn()` task and calls
/// `AppModel::process_event()` via `cx.update_entity()`.
pub struct GuiEventHandler {
    tx: mpsc::UnboundedSender<GuiBridgeEvent>,
}

impl GuiEventHandler {
    pub fn new(tx: mpsc::UnboundedSender<GuiBridgeEvent>) -> Self {
        Self { tx }
    }

    /// Create a channel pair for the bridge.
    ///
    /// Returns `(handler, receiver)`. The handler is passed to `EventLoop::new()`.
    /// The receiver is consumed by a `cx.spawn()` task on the gpui thread.
    pub fn channel() -> (Self, mpsc::UnboundedReceiver<GuiBridgeEvent>) {
        let (tx, rx) = mpsc::unbounded_channel();
        (Self::new(tx), rx)
    }
}

impl EventHandler for GuiEventHandler {
    fn on_event(&self, event: EchoEvent) {
        // Best-effort send. If the gpui side is dropped, we just drop events.
        let _ = self.tx.send(GuiBridgeEvent::GatewayEvent(event));
    }

    fn on_gateway_status(&self, status: GatewayStatus) {
        let _ = self.tx.send(GuiBridgeEvent::GatewayStatus(status));
    }

    fn on_heartbeat(&self) {
        let _ = self.tx.send(GuiBridgeEvent::Heartbeat);
    }
}

// Verify EventHandler is Send + Sync (required by trait bound)
fn _assert_send_sync()
where
    GuiEventHandler: Send + Sync,
{
}

#[cfg(test)]
mod tests {
    use super::*;
    use echo_sdk::client::{EchoEvent, GatewayStatus};
    use echo_proto::echo::gateway::v1::PresenceUpdated as GwPresenceUpdated;

    #[test]
    fn on_event_forwards_gateway_event() {
        let (handler, mut rx) = GuiEventHandler::channel();
        let event = EchoEvent::PresenceUpdated(GwPresenceUpdated {
            identity_id: "alice".into(),
            status: 2,
            activity: None,
        });
        handler.on_event(event);
        let received = rx.try_recv().unwrap();
        assert!(matches!(received, GuiBridgeEvent::GatewayEvent(_)));
    }

    #[test]
    fn on_gateway_status_forwards_connected() {
        let (handler, mut rx) = GuiEventHandler::channel();
        handler.on_gateway_status(GatewayStatus::Connected);
        let received = rx.try_recv().unwrap();
        match received {
            GuiBridgeEvent::GatewayStatus(GatewayStatus::Connected) => {}
            other => panic!("expected GatewayStatus(Connected), got {other:?}"),
        }
    }

    #[test]
    fn on_gateway_status_forwards_disconnected() {
        let (handler, mut rx) = GuiEventHandler::channel();
        handler.on_gateway_status(GatewayStatus::Disconnected);
        let received = rx.try_recv().unwrap();
        match received {
            GuiBridgeEvent::GatewayStatus(GatewayStatus::Disconnected) => {}
            other => panic!("expected GatewayStatus(Disconnected), got {other:?}"),
        }
    }

    #[test]
    fn on_gateway_status_forwards_reconnecting() {
        let (handler, mut rx) = GuiEventHandler::channel();
        handler.on_gateway_status(GatewayStatus::Reconnecting { attempt: 3 });
        let received = rx.try_recv().unwrap();
        match received {
            GuiBridgeEvent::GatewayStatus(GatewayStatus::Reconnecting { attempt }) => {
                assert_eq!(attempt, 3);
            }
            other => panic!("expected GatewayStatus(Reconnecting), got {other:?}"),
        }
    }

    #[test]
    fn on_gateway_status_forwards_session_expired() {
        let (handler, mut rx) = GuiEventHandler::channel();
        handler.on_gateway_status(GatewayStatus::SessionExpired);
        let received = rx.try_recv().unwrap();
        match received {
            GuiBridgeEvent::GatewayStatus(GatewayStatus::SessionExpired) => {}
            other => panic!("expected GatewayStatus(SessionExpired), got {other:?}"),
        }
    }

    #[test]
    fn on_heartbeat_forwards_heartbeat() {
        let (handler, mut rx) = GuiEventHandler::channel();
        handler.on_heartbeat();
        let received = rx.try_recv().unwrap();
        assert!(matches!(received, GuiBridgeEvent::Heartbeat));
    }

    #[test]
    fn channel_returns_empty_when_no_events_sent() {
        let (_handler, mut rx) = GuiEventHandler::channel();
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn multiple_events_forwarded_in_order() {
        let (handler, mut rx) = GuiEventHandler::channel();
        handler.on_heartbeat();
        handler.on_gateway_status(GatewayStatus::Connected);
        handler.on_event(EchoEvent::PresenceUpdated(GwPresenceUpdated {
            identity_id: "bob".into(),
            status: 1,
            activity: None,
        }));

        assert!(matches!(rx.try_recv().unwrap(), GuiBridgeEvent::Heartbeat));
        assert!(matches!(
            rx.try_recv().unwrap(),
            GuiBridgeEvent::GatewayStatus(GatewayStatus::Connected)
        ));
        assert!(matches!(
            rx.try_recv().unwrap(),
            GuiBridgeEvent::GatewayEvent(_)
        ));
    }

    #[test]
    fn new_handler_starts_with_empty_channel() {
        let (_handler, mut rx) = GuiEventHandler::channel();
        assert!(rx.try_recv().is_err());
    }
}
