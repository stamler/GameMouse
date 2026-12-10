//! The settings app: one window showing the config UI in a system web view.
//! It talks to the background task over localhost, and starts or stops that
//! task through launchd when the UI asks.

use crate::{PORT, launchd};
use objc2::rc::Retained;
use objc2::runtime::{NSObject, ProtocolObject};
use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSApplicationDelegate, NSBackingStoreType, NSMenu,
    NSMenuItem, NSWindow, NSWindowStyleMask,
};
use objc2_foundation::{
    NSObjectProtocol, NSPoint, NSRect, NSSize, NSString, NSURL, ns_string,
};
use objc2_web_kit::{
    WKScriptMessage, WKScriptMessageHandler, WKUserContentController, WKWebView,
    WKWebViewConfiguration,
};

const PAGE: &str = include_str!("ui.html");

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and this type is only
    // used on the main thread.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "GameMouseApp"]
    struct Delegate;

    unsafe impl NSObjectProtocol for Delegate {}

    unsafe impl NSApplicationDelegate for Delegate {
        #[unsafe(method(applicationShouldTerminateAfterLastWindowClosed:))]
        fn quit_with_window(&self, _app: &NSApplication) -> bool {
            true
        }
    }

    // Commands from the page: window.webkit.messageHandlers.gamemouse.postMessage("start").
    unsafe impl WKScriptMessageHandler for Delegate {
        #[unsafe(method(userContentController:didReceiveScriptMessage:))]
        fn message(&self, _controller: &WKUserContentController, message: &WKScriptMessage) {
            let Ok(text) = unsafe { message.body() }.downcast::<NSString>() else { return };
            match text.to_string().as_str() {
                "start" => launchd::start(),
                "stop" => launchd::stop(),
                "login:on" => drop(launchd::set_login(true)),
                "login:off" => drop(launchd::set_login(false)),
                _ => {}
            }
        }
    }
);

fn menu_item(mtm: MainThreadMarker, title: &str, action: objc2::runtime::Sel, key: &str) -> Retained<NSMenuItem> {
    unsafe {
        NSMenuItem::initWithTitle_action_keyEquivalent(
            NSMenuItem::alloc(mtm),
            &NSString::from_str(title),
            Some(action),
            &NSString::from_str(key),
        )
    }
}

/// Shows the settings window and runs until it is closed. Never returns.
pub fn run() -> ! {
    let mtm = MainThreadMarker::new().expect("the settings window must start on the main thread");
    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(NSApplicationActivationPolicy::Regular);

    // First run on this Mac: switch the background task on.
    if !launchd::installed() {
        launchd::start();
    }

    let delegate: Retained<Delegate> = unsafe { msg_send![super(Delegate::alloc(mtm).set_ivars(())), init] };
    app.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));

    // A minimal menu, so Cmd+Q, Cmd+W and copy/paste work as expected.
    let bar = NSMenu::new(mtm);
    let app_menu = NSMenu::new(mtm);
    app_menu.addItem(&menu_item(mtm, "Close Window", sel!(performClose:), "w"));
    app_menu.addItem(&menu_item(mtm, "Quit GameMouse Settings", sel!(terminate:), "q"));
    let app_item = NSMenuItem::new(mtm);
    app_item.setSubmenu(Some(&app_menu));
    bar.addItem(&app_item);
    app.setMainMenu(Some(&bar));

    let frame = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(900.0, 760.0));
    let style = NSWindowStyleMask::Titled
        | NSWindowStyleMask::Closable
        | NSWindowStyleMask::Miniaturizable
        | NSWindowStyleMask::Resizable;
    let window = unsafe {
        NSWindow::initWithContentRect_styleMask_backing_defer(
            NSWindow::alloc(mtm),
            frame,
            style,
            NSBackingStoreType::Buffered,
            false,
        )
    };
    // We hold the only reference; AppKit must not free the window on close.
    unsafe { window.setReleasedWhenClosed(false) };
    window.setTitle(ns_string!("GameMouse"));
    window.setContentMinSize(NSSize::new(420.0, 400.0));

    // The page is loaded from memory, so it appears even while the background
    // task is off. Its base URL is the task's address, so its requests reach it.
    let state = format!("{{\"native\":true,\"login\":{}}}", launchd::login_enabled());
    let html = PAGE.replace("{\"native\":false,\"login\":false}", &state);
    unsafe {
        let config = WKWebViewConfiguration::new(mtm);
        config
            .userContentController()
            .addScriptMessageHandler_name(ProtocolObject::from_ref(&*delegate), ns_string!("gamemouse"));
        let web = WKWebView::initWithFrame_configuration(WKWebView::alloc(mtm), frame, &config);
        let base = NSURL::URLWithString(&NSString::from_str(&format!("http://127.0.0.1:{PORT}/")));
        web.loadHTMLString_baseURL(&NSString::from_str(&html), base.as_deref());
        window.setContentView(Some(&web));
    }

    window.center();
    window.makeKeyAndOrderFront(None);
    #[allow(deprecated)]
    app.activateIgnoringOtherApps(true);
    app.run();
    std::process::exit(0)
}
