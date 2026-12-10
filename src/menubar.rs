//! The menu bar icon and its popover. The popover hosts the config UI in a
//! system web view that exists only while the popover is open, so nothing
//! UI-related stays in memory the rest of the time.

use crate::PORT;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject, ProtocolObject};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSImage, NSPopover, NSPopoverBehavior,
    NSPopoverDelegate, NSStatusBar, NSStatusItem, NSViewController,
};
use objc2_foundation::{
    NSNotification, NSNumber, NSObjectProtocol, NSPoint, NSRect, NSRectEdge, NSSize, NSString, NSURL,
    NSURLRequest, ns_string,
};
use objc2_web_kit::{WKWebView, WKWebViewConfiguration};

const SIZE: NSSize = NSSize { width: 440.0, height: 640.0 };

struct Ivars {
    item: Retained<NSStatusItem>,
    popover: Retained<NSPopover>,
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and this type is only
    // used on the main thread.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "GameMouseMenuBar"]
    #[ivars = Ivars]
    struct MenuBar;

    impl MenuBar {
        #[unsafe(method(toggle:))]
        fn toggle(&self, _sender: Option<&AnyObject>) {
            let mtm = MainThreadMarker::from(self);
            let Ivars { item, popover } = self.ivars();
            if popover.isShown() {
                unsafe { popover.performClose(None) };
                return;
            }
            let Some(button) = item.button(mtm) else { return };
            let frame = NSRect::new(NSPoint::new(0.0, 0.0), SIZE);
            let url = NSString::from_str(&format!("http://127.0.0.1:{PORT}/"));
            unsafe {
                let web = WKWebView::initWithFrame_configuration(
                    WKWebView::alloc(mtm),
                    frame,
                    &WKWebViewConfiguration::new(mtm),
                );
                // Let the popover's own material show through instead of a white flash.
                let no = NSNumber::new_bool(false);
                let _: () = msg_send![&web, setValue: &*no, forKey: ns_string!("drawsBackground")];
                if let Some(url) = NSURL::URLWithString(&url) {
                    web.loadRequest(&NSURLRequest::requestWithURL(&url));
                }
                let host = NSViewController::new(mtm);
                host.setView(&web);
                popover.setContentViewController(Some(&host));
                popover.setContentSize(SIZE);
                popover.showRelativeToRect_ofView_preferredEdge(button.bounds(), &button, NSRectEdge::MinY);
            }
            // A background app must come forward for the popover to take clicks and keys.
            #[allow(deprecated)]
            NSApplication::sharedApplication(mtm).activateIgnoringOtherApps(true);
        }
    }

    unsafe impl NSObjectProtocol for MenuBar {}

    unsafe impl NSPopoverDelegate for MenuBar {
        #[unsafe(method(popoverDidClose:))]
        fn did_close(&self, _notification: &NSNotification) {
            // Drop the web view (and its helper process) until next time.
            self.ivars().popover.setContentViewController(None);
        }
    }
);

/// Shows the menu bar icon and runs the app's event loop. Never returns.
pub fn run() -> ! {
    let mtm = MainThreadMarker::new().expect("menu bar must start on the main thread");
    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);

    // -1 is NSVariableStatusItemLength: size the item to its icon.
    let item = NSStatusBar::systemStatusBar().statusItemWithLength(-1.0);
    let popover = NSPopover::new(mtm);
    popover.setBehavior(NSPopoverBehavior::Transient);

    let this = MenuBar::alloc(mtm).set_ivars(Ivars { item: item.clone(), popover: popover.clone() });
    let this: Retained<MenuBar> = unsafe { msg_send![super(this), init] };
    popover.setDelegate(Some(ProtocolObject::from_ref(&*this)));

    if let Some(button) = item.button(mtm) {
        let icon = NSImage::imageWithSystemSymbolName_accessibilityDescription(
            ns_string!("gamecontroller.fill"),
            Some(ns_string!("GameMouse")),
        );
        match icon {
            Some(icon) => button.setImage(Some(&icon)),
            None => button.setTitle(ns_string!("GM")),
        }
        unsafe {
            button.setTarget(Some(&this));
            button.setAction(Some(sel!(toggle:)));
        }
    }

    // `--show` opens the popover right after launch.
    if std::env::args().any(|a| a == "--show") {
        let _: () = unsafe {
            msg_send![&this, performSelector: sel!(toggle:), withObject: None::<&AnyObject>, afterDelay: 0.5f64]
        };
    }

    app.run();
    std::process::exit(0)
}
