//! Native adapters for page health, notification delivery and desktop counters.
use crate::{
    account_runtime::{AccountRuntime, NotificationDelivery, PageState},
    desktop_notifications::DesktopNotifications,
    notification_content::{NotificationDetail, NotificationText},
};
#[cfg(target_os = "linux")]
use dbus::{
    arg::{PropMap, Variant},
    channel::Sender,
};
use std::sync::{
    atomic::{AtomicU64, Ordering},
    mpsc, Arc, Mutex,
};
use tauri::{Emitter, Manager};

// AppImage managers may rename the desktop entry; include the launched identity.
#[cfg(target_os = "linux")]
fn desktop_ids() -> Vec<String> {
    let mut ids = vec![
        "dev.anuness.elotalks.desktop".into(),
        "Elo Talks.desktop".into(),
        "elo_talks.desktop".into(),
    ];
    if let Some(path) = std::env::var_os("GIO_LAUNCHED_DESKTOP_FILE") {
        if let Some(name) = std::path::Path::new(&path)
            .file_name()
            .and_then(|name| name.to_str())
        {
            if name.ends_with(".desktop") && !ids.iter().any(|id| id == name) {
                ids.push(name.to_owned());
            }
        }
    }
    ids
}

#[cfg(target_os = "linux")]
fn send_badge(connection: &dbus::blocking::Connection, total: u64) {
    for id in desktop_ids() {
        let mut properties = PropMap::new();
        properties.insert("count".into(), Variant(Box::new(total as i64)));
        properties.insert("count-visible".into(), Variant(Box::new(total > 0)));
        if let Ok(message) = dbus::Message::new_signal(
            "/dev/anuness/elotalks",
            "com.canonical.Unity.LauncherEntry",
            "Update",
        ) {
            let _ = connection.send(message.append2(format!("application://{id}"), properties));
        }
    }
}

pub fn clear_desktop_badge() {
    #[cfg(target_os = "linux")]
    if let Ok(connection) = dbus::blocking::Connection::new_session() {
        send_badge(&connection, 0);
    }
}

pub struct AccountEvents {
    pub scripts: Mutex<std::collections::BTreeMap<String, Arc<crate::account_script::Script>>>,
    pub runtime: Mutex<AccountRuntime>,
    pub avatars: Mutex<std::collections::BTreeMap<String, crate::account_avatar::Avatar>>,
    pub avatar_cache_paths: Mutex<std::collections::BTreeMap<String, std::path::PathBuf>>,
    pub avatar_resources:
        Mutex<std::collections::BTreeMap<String, Arc<crate::account_avatar::Resources>>>,
    photo_inflight: Arc<Mutex<std::collections::BTreeSet<String>>>,
    badge_count: Arc<AtomicU64>,
    badge_wake: mpsc::SyncSender<()>,
    desktop: DesktopNotifications,
}

impl Default for AccountEvents {
    fn default() -> Self {
        let badge_count = Arc::new(AtomicU64::new(u64::MAX));
        let count = badge_count.clone();
        let (badge_wake, receiver) = mpsc::sync_channel(1);
        #[cfg(target_os = "linux")]
        std::thread::spawn(move || {
            let connection = dbus::blocking::Connection::new_session().ok();
            while receiver.recv().is_ok() {
                if let Some(connection) = &connection {
                    let total = count.load(Ordering::Relaxed);
                    send_badge(connection, total);
                }
            }
        });
        #[cfg(windows)]
        std::thread::spawn(move || {
            while receiver.recv().is_ok() {
                let _ = count.load(Ordering::Relaxed);
            }
        });
        Self {
            runtime: Mutex::new(AccountRuntime::default()),
            scripts: Mutex::default(),
            avatars: Mutex::default(),
            avatar_cache_paths: Mutex::default(),
            avatar_resources: Mutex::default(),
            photo_inflight: Arc::default(),
            badge_count,
            badge_wake,
            desktop: DesktopNotifications::default(),
        }
    }
}

pub fn publish(app: &tauri::AppHandle) {
    let events = app.state::<AccountEvents>();
    let (total, snapshot) = {
        let runtime = events.runtime.lock().unwrap();
        (
            runtime.total(),
            serde_json::to_value(&*runtime).expect("Account state serialization"),
        )
    };
    let _ = app.emit_to("main", "account-state", snapshot);
    // Page-state events do not need to rewrite the title or send duplicate dock updates.
    if events.badge_count.swap(total, Ordering::Relaxed) == total {
        return;
    }
    let _ = events.badge_wake.try_send(());
    if let Some(window) = app.get_window("main") {
        let title = if total == 0 {
            "Elo Talks".into()
        } else {
            format!("Elo Talks ({total})")
        };
        let _ = window.set_title(&title);
    }
    if let Some(tray) = app.tray_by_id("main-tray") {
        let _ = tray.set_tooltip(Some(format!(
            "Elo Talks · {total} unread items / pending notifications"
        )));
    }
}

pub fn page(app: &tauri::AppHandle, id: &str, page: PageState) {
    app.state::<AccountEvents>()
        .runtime
        .lock()
        .unwrap()
        .update_page(id, page);
    publish(app);
}

pub fn attach(
    view: &tauri::Webview,
    app: &tauri::AppHandle,
    id: &str,
    activity: mpsc::SyncSender<()>,
) -> tauri::Result<()> {
    // CEF registration can wait for the UI thread, whose load callbacks read
    // this shared map for other accounts. Do not hold its mutex while waiting.
    let script = crate::account_script::Script::attach(view)?;
    app.state::<AccountEvents>()
        .scripts
        .lock()
        .unwrap()
        .insert(id.to_owned(), script);
    crate::account_readiness::observe(view, app, id)?;
    use tauri_runtime_cef::{DevToolsProtocol, WebviewCefExt};
    let tls_handle = app.clone();
    let tls_account = id.to_owned();
    view.on_dev_tools_protocol(move |event| {
        if let DevToolsProtocol::Event { method, params } = event {
            if method != "Network.loadingFailed" || params.len() > 4096 {
                return;
            }
            let Ok(value) = serde_json::from_slice::<serde_json::Value>(&params) else {
                return;
            };
            if value["type"] == "Document"
                && value["errorText"].as_str().is_some_and(|error| {
                    error.starts_with("net::ERR_CERT_") || error.starts_with("net::ERR_SSL_")
                })
            {
                page(&tls_handle, &tls_account, PageState::TlsFailed);
            }
        }
    })?;
    let handle = app.clone();
    let account = id.to_owned();
    let failure_handle = app.clone();
    let failure_id = id.to_owned();
    let view_for_photo = view.clone();
    crate::cef_notifications::attach(
        view,
        "https://web.whatsapp.com",
        move |title, body, icon| {
            let events = handle.state::<AccountEvents>();
            let (allowed, detail, photo, workspace, channel, sequence) = {
                let mut runtime = events.runtime.lock().unwrap();
                let allowed = runtime.notification(&account);
                (
                    allowed,
                    runtime.preferences.detail,
                    runtime.preferences.sender_photo,
                    runtime
                        .workspace_names
                        .get(&account)
                        .cloned()
                        .unwrap_or_default(),
                    runtime
                        .channel_names
                        .get(&account)
                        .cloned()
                        .unwrap_or_default(),
                    runtime
                        .accounts
                        .get(&account)
                        .map(|health| health.native_notifications),
                )
            };
            publish(&handle);
            if !allowed {
                return;
            }
            let (sender, message) = if detail == NotificationDetail::Preview {
                (Some(title), Some(body))
            } else {
                (None, None)
            };
            let mut text = NotificationText::message(
                detail,
                &workspace,
                &channel,
                sender.as_deref(),
                message.as_deref(),
            );
            text.sequence = sequence;
            let resolve_photo = photo && detail == NotificationDetail::Preview && icon.is_some();
            let reserved = if resolve_photo {
                let mut active = events.photo_inflight.lock().unwrap();
                active.len() < 20 && active.insert(account.clone())
            } else {
                false
            };
            if reserved {
                let handle = handle.clone();
                let account = account.clone();
                let active = events.photo_inflight.clone();
                let view = view_for_photo.clone();
                std::thread::spawn(move || {
                    let script = handle
                        .state::<AccountEvents>()
                        .scripts
                        .lock()
                        .unwrap()
                        .get(&account)
                        .cloned();
                    if let (Some(script), Some(icon)) = (script, icon) {
                        text.image = crate::notification_photo::resolve(&view, &script, &icon);
                    }
                    active.lock().unwrap().remove(&account);
                    post_notification(&handle, &account, text);
                });
            } else {
                post_notification(&handle, &account, text);
            }
        },
        move || {
            let _ = activity.try_send(());
        },
        move || {
            page(&failure_handle, &failure_id, PageState::ProcessStopped);
            let _ = failure_handle.emit_to(
                "main",
                "account-error",
                "The account could not start securely. Lock and unlock the vault to retry.",
            );
        },
    )
}

fn post_notification(app: &tauri::AppHandle, account: &str, text: NotificationText) {
    let handle = app.clone();
    let account = account.to_owned();
    let dispatcher = handle.clone();
    let _ = dispatcher.run_on_main_thread(move || {
        crate::platform::spawn_local(async move {
            let result = send_desktop_notification(&handle, &account, text).await;
            {
                let events = handle.state::<AccountEvents>();
                let mut runtime = events.runtime.lock().unwrap();
                if let Some(health) = runtime.accounts.get_mut(&account) {
                    if result != Ok(false)
                        && health.notification_delivery == NotificationDelivery::Pending
                    {
                        health.notification_delivery = if result.is_ok() {
                            NotificationDelivery::Submitted
                        } else {
                            NotificationDelivery::Failed
                        };
                    }
                }
            }
            publish(&handle);
        });
    });
}

/// Called on GTK's main context; D-Bus work and click handling are asynchronous.
pub async fn send_desktop_notification(
    app: &tauri::AppHandle,
    id: &str,
    text: NotificationText,
) -> Result<bool, &'static str> {
    let handle = app.clone();
    let on_open = move |account: &str| {
        if handle.get_webview(&format!("account-{account}")).is_none() {
            return;
        }
        if let Some(window) = handle.get_window("main") {
            let _ = window.show();
            let _ = window.set_focus();
        }
        let _ = handle.emit_to("main", "open-account", account);
    };
    let events = app.state::<AccountEvents>();
    if !text.actionable {
        return events.desktop.show(id, text, on_open).await;
    }
    events
        .desktop
        .show_checked(id, text, on_open, |text| {
            let mut runtime = events.runtime.lock().unwrap();
            let delivery = if runtime.preferences.do_not_disturb {
                NotificationDelivery::DoNotDisturb
            } else if runtime.preferences.muted_accounts.contains(id) {
                NotificationDelivery::Muted
            } else {
                NotificationDelivery::Pending
            };
            let health = runtime.accounts.get_mut(id)?;
            if delivery != NotificationDelivery::Pending {
                health.notification_delivery = delivery;
                return None;
            }
            if text
                .sequence
                .is_some_and(|sequence| sequence != health.native_notifications)
            {
                return None;
            }
            Some(
                text.restrict(
                    runtime.preferences.detail,
                    runtime
                        .workspace_names
                        .get(id)
                        .map(String::as_str)
                        .unwrap_or_default(),
                    runtime
                        .channel_names
                        .get(id)
                        .map(String::as_str)
                        .unwrap_or_default(),
                    runtime.preferences.sender_photo,
                ),
            )
        })
        .await
}
