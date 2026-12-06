//! Windows toast adapter. Privacy, muting and DND are checked by the shared runtime.
use crate::notification_content::NotificationText;
use ::windows::{
    core::HSTRING,
    Data::Xml::Dom::XmlDocument,
    Foundation::TypedEventHandler,
    UI::Notifications::{ToastNotification, ToastNotificationManager},
};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
#[derive(Default)]
pub struct DesktopNotifications {
    pending: Mutex<BTreeMap<String, Option<NotificationText>>>,
}
fn xml(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}
impl DesktopNotifications {
    pub async fn show(
        &self,
        key: &str,
        text: NotificationText,
        on_open: impl Fn(&str) + Send + Sync + 'static,
    ) -> Result<bool, &'static str> {
        self.show_checked(key, text, on_open, Some).await
    }
    pub async fn show_checked(
        &self,
        key: &str,
        text: NotificationText,
        on_open: impl Fn(&str) + Send + Sync + 'static,
        filter: impl Fn(NotificationText) -> Option<NotificationText>,
    ) -> Result<bool, &'static str> {
        {
            let mut pending = self.pending.lock().unwrap();
            if let Some(latest) = pending.get_mut(key) {
                *latest = Some(text);
                return Ok(false);
            }
            if pending.len() >= 21 {
                return Err("Too many notification requests are pending. Try again shortly.");
            }
            pending.insert(key.to_owned(), None);
        }
        let on_open = Arc::new(on_open);
        let result = (|| {
            let mut next = Some(text);
            let mut delivered = false;
            while let Some(text) = next.take() {
                if let Some(text) = filter(text) {
                    let document =
                        XmlDocument::new().map_err(|_| "Windows notifications unavailable")?;
                    document.LoadXml(&HSTRING::from(format!("<toast><visual><binding template=\"ToastGeneric\"><text>{}</text><text>{}</text></binding></visual></toast>", xml(&text.summary), xml(&text.body)))).map_err(|_| "Notification text was rejected")?;
                    let toast = ToastNotification::CreateToastNotification(&document)
                        .map_err(|_| "Windows notifications unavailable")?;
                    use sha2::{Digest, Sha256};
                    let tag = hex::encode(Sha256::digest(key.as_bytes()));
                    toast
                        .SetTag(&HSTRING::from(&tag[..16]))
                        .map_err(|_| "Windows notification identity unavailable")?;
                    toast
                        .SetGroup(&HSTRING::from("elo-talks"))
                        .map_err(|_| "Windows notification group unavailable")?;
                    let target = key.to_owned();
                    let on_open = on_open.clone();
                    if text.actionable {
                        toast
                            .Activated(&TypedEventHandler::new(move |_, _| {
                                on_open(&target);
                                Ok(())
                            }))
                            .map_err(|_| "Windows notification actions unavailable")?;
                    }
                    let notifier = ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(crate::desktop_identity::APP_ID)).map_err(|_| "Windows notifications unavailable. Reinstall Elo Talks to register the desktop shortcut.")?;
                    notifier.Show(&toast).map_err(|_| "Windows could not accept the notification. Check Windows notification settings.")?;
                    delivered = true;
                }
                let mut pending = self.pending.lock().unwrap();
                next = pending.get_mut(key).and_then(Option::take);
                if next.is_none() {
                    pending.remove(key);
                }
            }
            Ok(delivered)
        })();
        if result.is_err() {
            self.pending.lock().unwrap().remove(key);
        }
        result
    }
}
