//! The macOS app menu. winit titles it with the process name, and its About item opens
//! AppKit's standard panel, which outside an `.app` shows the Finder icon of the binary's folder
//! rather than the icon eframe sets at runtime. The About item is routed here to pass that
//! icon explicitly; in the `.app` the panel still reads Credits.html and the copyright.
#![expect(
    unsafe_code,
    reason = "AppKit calls that objc2-app-kit marks unsafe; each block states why it holds"
)]

use std::cell::OnceCell;

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject};
use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{NSAboutPanelOptionApplicationIcon, NSApplication};
use objc2_foundation::{NSDictionary, NSProcessInfo, NSString};

use crate::identity::APP_NAME;

/// winit names the app menu's About, Hide and Quit items after the process, which is the
/// binary's file name unless set before the event loop starts.
pub fn set_process_name() {
    NSProcessInfo::processInfo().setProcessName(&NSString::from_str(APP_NAME));
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and AboutTarget implements no Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "StrangeAttractorsAboutTarget"]
    struct AboutTarget;

    impl AboutTarget {
        // SAFETY: the signature of an action method: the sender in, nothing out.
        #[unsafe(method(showAbout:))]
        fn show_about(&self, _sender: Option<&AnyObject>) {
            let app = NSApplication::sharedApplication(self.mtm());
            let Some(icon) = app.applicationIconImage() else {
                app.orderFrontStandardAboutPanel(None);
                return;
            };
            // SAFETY: an AppKit constant, initialised before `main` runs.
            let key = unsafe { NSAboutPanelOptionApplicationIcon };
            let value: &AnyObject = &icon;
            let options = NSDictionary::from_slices(&[key], &[value]);
            // SAFETY: the ApplicationIcon option takes an NSImage, which `value` is.
            unsafe { app.orderFrontStandardAboutPanelWithOptions(&options) };
        }
    }
);

impl AboutTarget {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(());
        // SAFETY: `init` is NSObject's designated initialiser and AboutTarget adds no state.
        unsafe { msg_send![super(this), init] }
    }
}

thread_local! {
    /// Menu items hold their target weakly; this keeps it alive for the rest of the process.
    static ABOUT_TARGET: OnceCell<Retained<AboutTarget>> = const { OnceCell::new() };
}

/// Points the app menu's About item at [`AboutTarget`]. Call after the event loop has built the
/// menu; does nothing if the menu is not the one winit builds.
pub fn route_about_item() {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let app = NSApplication::sharedApplication(mtm);
    let Some(app_menu) = app
        .mainMenu()
        .and_then(|bar| bar.itemAtIndex(0))
        .and_then(|item| item.submenu())
    else {
        return;
    };
    let standard = sel!(orderFrontStandardAboutPanel:);
    let Some(about) = app_menu
        .itemArray()
        .iter()
        .find(|item| item.action() == Some(standard))
    else {
        return;
    };
    ABOUT_TARGET.with(|cell| {
        let target: &AnyObject = cell.get_or_init(|| AboutTarget::new(mtm));
        // SAFETY: both setters only need correctly typed arguments: the target is any object
        // (a weak property, kept alive by ABOUT_TARGET), and `sel!` yields a valid selector,
        // one that AboutTarget implements.
        unsafe {
            about.setTarget(Some(target));
            about.setAction(Some(sel!(showAbout:)));
        }
    });
}
