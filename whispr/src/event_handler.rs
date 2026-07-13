use echo_sdk::client::{EchoEvent, GatewayStatus};
use tokio::sync::mpsc;
use whispr_core::event_loop::EventHandler;

// ── Events bridged from tokio → gpui ───────────────────────────────

/// Internal events sent from the `EventHandler` (tokio thread) through
/// the channel to the gpui thread.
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
