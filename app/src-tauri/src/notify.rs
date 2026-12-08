//! Notifications through macOS's UserNotifications framework. The user is asked to allow them when
//! the app starts rather than when the first alert arrives, each one plays the default sound, and a
//! click on one is passed on to the app. Only an app in a bundle may use the framework; `available`
//! says whether this one is.

use block2::{DynBlock, RcBlock};
use objc2::rc::Retained;
use objc2::runtime::{Bool, ProtocolObject};
use objc2::{AnyThread, DefinedClass, define_class, msg_send};
use objc2_foundation::{NSBundle, NSError, NSObject, NSObjectProtocol, NSString};
use objc2_user_notifications::{
    UNAuthorizationOptions, UNMutableNotificationContent, UNNotification,
    UNNotificationPresentationOptions, UNNotificationRequest, UNNotificationResponse,
    UNNotificationSound, UNUserNotificationCenter, UNUserNotificationCenterDelegate,
};

/// Starts the identifier of a notification about one app; the app's name follows it.
const APP_PREFIX: &str = "app:";

/// Called with the app a clicked notification was about, or `None` for one about all usage.
type OnClick = Box<dyn Fn(Option<String>) + Send + Sync>;

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and `Delegate` does not implement `Drop`.
    #[unsafe(super(NSObject))]
    #[name = "BandwiseNotificationDelegate"]
    #[ivars = OnClick]
    struct Delegate;

    unsafe impl NSObjectProtocol for Delegate {}

    unsafe impl UNUserNotificationCenterDelegate for Delegate {
        // Without this macOS shows nothing while the app is the active one.
        #[unsafe(method(userNotificationCenter:willPresentNotification:withCompletionHandler:))]
        fn will_present(
            &self,
            _center: &UNUserNotificationCenter,
            _notification: &UNNotification,
            done: &DynBlock<dyn Fn(UNNotificationPresentationOptions)>,
        ) {
            done.call((UNNotificationPresentationOptions::Banner
                | UNNotificationPresentationOptions::List
                | UNNotificationPresentationOptions::Sound,));
        }

        #[unsafe(method(userNotificationCenter:didReceiveNotificationResponse:withCompletionHandler:))]
        fn did_receive(
            &self,
            _center: &UNUserNotificationCenter,
            response: &UNNotificationResponse,
            done: &DynBlock<dyn Fn()>,
        ) {
            let identifier = response.notification().request().identifier().to_string();
            (self.ivars())(app_of(&identifier));
            done.call(());
        }
    }
);

/// True when the app runs from a bundle. A bare binary, as `tauri dev` starts, has no identity to
/// notify as, and the framework raises an exception when asked for its centre.
pub fn available() -> bool {
    NSBundle::mainBundle().bundleIdentifier().is_some()
}

/// Asks the user to allow notifications with sound, which macOS does the first time only, and calls
/// `on_click` whenever a notification is clicked. Call it once, and only when `available`.
pub fn start(on_click: impl Fn(Option<String>) + Send + Sync + 'static) {
    let center = UNUserNotificationCenter::currentNotificationCenter();
    let delegate = Delegate::alloc().set_ivars(Box::new(on_click) as OnClick);
    // SAFETY: `init` is NSObject's initializer, which the superclass requires and nothing else.
    let delegate: Retained<Delegate> = unsafe { msg_send![super(delegate), init] };
    center.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
    // The centre holds its delegate weakly and needs it for as long as the app runs.
    std::mem::forget(delegate);
    let answered = RcBlock::new(|_allowed: Bool, _error: *mut NSError| {});
    center.requestAuthorizationWithOptions_completionHandler(
        UNAuthorizationOptions::Alert | UNAuthorizationOptions::Sound,
        &answered,
    );
}

/// Shows a notification that plays the default sound. `app` is the app it is about, if it is about
/// one; a newer notification about the same app replaces the older.
pub fn send(text: &str, app: Option<&str>) {
    let content = UNMutableNotificationContent::new();
    content.setTitle(&NSString::from_str("Bandwise"));
    content.setBody(&NSString::from_str(text));
    content.setSound(Some(&UNNotificationSound::defaultSound()));
    let request = UNNotificationRequest::requestWithIdentifier_content_trigger(
        &NSString::from_str(&identifier(text, app)),
        &content,
        None,
    );
    UNUserNotificationCenter::currentNotificationCenter()
        .addNotificationRequest_withCompletionHandler(&request, None);
}

/// A notification's identifier, which carries the app it is about to the click.
fn identifier(text: &str, app: Option<&str>) -> String {
    match app {
        Some(app) => format!("{APP_PREFIX}{app}"),
        None => format!("usage:{text}"),
    }
}

/// The app a notification with this identifier is about.
fn app_of(identifier: &str) -> Option<String> {
    identifier.strip_prefix(APP_PREFIX).map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_identifier_carries_the_app_to_the_click() {
        let about_app = identifier("Mail used 11.0 MB.", Some("app: Mail/2"));
        assert_eq!(app_of(&about_app), Some("app: Mail/2".to_string()));
        let about_usage = identifier("Daily usage reached 3.0 GB.", None);
        assert_eq!(app_of(&about_usage), None);
        assert_ne!(
            about_usage,
            identifier("Monthly usage reached 10.0 GB.", None)
        );
    }
}
