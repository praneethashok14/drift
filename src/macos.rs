//! macOS glue. Links from other apps reach a running Mac app as a "get URL" Apple
//! Event, not as a command-line argument, so Drift listens for that event and hands
//! the link to the browser the same way a second launch would.

use objc2::rc::Retained;
use objc2::runtime::NSObject;
use objc2::{define_class, msg_send, sel, AllocAnyThread};
use objc2_foundation::{NSAppleEventDescriptor, NSAppleEventManager};
use std::sync::OnceLock;

/// 'GURL': both the event class and the event ID of "open this URL".
const GURL: u32 = u32::from_be_bytes(*b"GURL");
/// '----': the event's direct object, which holds the URL.
const DIRECT_OBJECT: u32 = u32::from_be_bytes(*b"----");

type Sink = Box<dyn Fn(String) + Send + Sync>;
static SINK: OnceLock<Sink> = OnceLock::new();

define_class!(
    #[unsafe(super(NSObject))]
    #[name = "DriftURLEventHandler"]
    struct UrlHandler;

    impl UrlHandler {
        #[unsafe(method(handleGetURL:withReplyEvent:))]
        fn handle_get_url(&self, event: &NSAppleEventDescriptor, _reply: &NSAppleEventDescriptor) {
            // AEKeyword is a FourCharCode (u32); called directly so no CoreServices bindings are needed.
            let param: Option<Retained<NSAppleEventDescriptor>> = unsafe { msg_send![event, paramDescriptorForKeyword: DIRECT_OBJECT] };
            let url = param.and_then(|d| d.stringValue());
            if let (Some(url), Some(sink)) = (url, SINK.get()) {
                sink(url.to_string());
            }
        }
    }
);

/// Calls `f` with every URL macOS asks Drift to open. Call once, before the event loop runs.
pub fn listen_for_urls(f: impl Fn(String) + Send + Sync + 'static) {
    if SINK.set(Box::new(f)).is_err() {
        return;
    }
    let handler: Retained<UrlHandler> = unsafe { msg_send![UrlHandler::alloc(), init] };
    let manager = NSAppleEventManager::sharedAppleEventManager();
    let _: () = unsafe { msg_send![&manager, setEventHandler: &*handler, andSelector: sel!(handleGetURL:withReplyEvent:), forEventClass: GURL, andEventID: GURL] };
    // The event manager doesn't keep the handler alive; it lives as long as Drift.
    std::mem::forget(handler);
}
