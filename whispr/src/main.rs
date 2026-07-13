mod app;
mod app_model;
mod event_handler;

use app::WhisprApp;
use echo_sdk::client::EchoClient;
use gpui::*;
use gpui_component::*;
use std::sync::Arc;
use whispr_core::model::CoreModel;
use whispr_core::session::{KeyringBackend, SessionStore};

/// Real platform keychain backend wrapping the `keyring` crate.
struct KeyringEntry {
    entry: keyring::Entry,
}

impl KeyringEntry {
    fn new() -> Self {
        let entry = keyring::Entry::new("whispr", "session")
            .expect("failed to create keyring entry");
        Self { entry }
    }
}

impl KeyringBackend for KeyringEntry {
    fn get_password(&self, _service: &str, _username: &str) -> Result<Option<String>, String> {
        match self.entry.get_password() {
            Ok(pw) => Ok(Some(pw)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(e.to_string()),
        }
    }

    fn set_password(&self, _service: &str, _username: &str, password: &str) -> Result<(), String> {
        self.entry.set_password(password).map_err(|e| e.to_string())
    }

    fn delete_password(&self, _service: &str, _username: &str) -> Result<(), String> {
        self.entry.delete_credential().map_err(|e| e.to_string())
    }
}

fn main() {
    // Build EchoClient inside a temporary tokio runtime since it needs one.
    let (model, session_store) = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("failed to create tokio runtime")
        .block_on(async {
            let keyring = KeyringEntry::new();
            let session_store = Arc::new(SessionStore::new(keyring));

            let client = EchoClient::builder()
                .server_url("http://localhost:50051")
                .build();
            let model = Arc::new(CoreModel::new(client));

            (model, session_store)
        });

    gpui_platform::application().run(move |cx| {
        gpui_component::init(cx);

        let model = model.clone();
        let session_store = session_store.clone();
        cx.spawn(async move |cx| {
            cx.open_window(
                WindowOptions::default(),
                |window, cx| {
                    let view = cx.new(|cx| WhisprApp::new(model, session_store, window, cx));
                    cx.new(|cx| Root::new(view, window, cx))
                },
            )
            .expect("Failed to open window");
        })
        .detach();
    });
}
