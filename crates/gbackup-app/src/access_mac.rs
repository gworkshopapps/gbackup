//! The parts of the Full Disk Access helper that only macOS can do: finding
//! where the System Settings window is, and letting the person drag GBackup
//! itself out of our window and into Apple's list.

use std::cell::RefCell;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use eframe::egui;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{define_class, msg_send, AllocAnyThread, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSApplication, NSDragOperation, NSDraggingContext, NSDraggingItem, NSDraggingSession, NSDraggingSource, NSEvent, NSEventModifierFlags, NSEventType, NSRunningApplication, NSScreen, NSWorkspace,
};
use objc2_foundation::{NSArray, NSDictionary, NSPoint, NSProcessInfo, NSRect, NSSize, NSString, NSURL};

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGWindowListCopyWindowInfo(option: u32, relative_to: u32) -> *mut NSArray<NSDictionary<NSString, AnyObject>>;
}

/// Where the System Settings window is and the usable part of the screen it
/// is on, both measured from the top left of the main screen.
pub(crate) fn settings_window() -> Option<(egui::Rect, egui::Rect)> {
    let mtm = MainThreadMarker::new()?;
    let apps = NSRunningApplication::runningApplicationsWithBundleIdentifier(&NSString::from_str("com.apple.systempreferences"));
    let pid = apps.iter().next()?.processIdentifier();
    // On-screen windows only (1), front to back. Places need no permission.
    let list = unsafe { Retained::from_raw(CGWindowListCopyWindowInfo(1, 0)) }?;
    let number = |d: &NSDictionary<NSString, AnyObject>, key: &str| -> Option<f64> {
        let value = d.objectForKey(&NSString::from_str(key))?;
        Some(unsafe { msg_send![&*value, doubleValue] })
    };
    let window = list.iter().filter(|w| number(w, "kCGWindowOwnerPID") == Some(f64::from(pid))).find_map(|w| {
        let bounds = w.objectForKey(&NSString::from_str("kCGWindowBounds"))?;
        let bounds: &NSDictionary<NSString, AnyObject> = unsafe { &*(Retained::as_ptr(&bounds).cast()) };
        let (x, y, width, height) = (number(bounds, "X")?, number(bounds, "Y")?, number(bounds, "Width")?, number(bounds, "Height")?);
        (width > 400.0 && height > 300.0).then(|| egui::Rect::from_min_size(egui::pos2(x as f32, y as f32), egui::vec2(width as f32, height as f32)))
    })?;
    // Screens are measured from the bottom left of the main one: turn them over.
    let screens = NSScreen::screens(mtm);
    let main_height = screens.iter().next()?.frame().size.height;
    let usable = |s: &NSScreen| {
        let f = s.visibleFrame();
        egui::Rect::from_min_size(egui::pos2(f.origin.x as f32, (main_height - f.origin.y - f.size.height) as f32), egui::vec2(f.size.width as f32, f.size.height as f32))
    };
    let screen = screens.iter().map(|s| usable(&s)).find(|r| r.contains(window.center())).or_else(|| screens.iter().next().map(|s| usable(&s)))?;
    Some((window, screen))
}

static ENDED: AtomicBool = AtomicBool::new(false);

/// True once after a drag has ended. The system takes the mouse over during a
/// drag, so the window never hears the button come up and has to be told.
pub(crate) fn drag_ended() -> bool {
    ENDED.swap(false, Ordering::SeqCst)
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "GBackupDragSource"]
    struct DragSource;

    unsafe impl NSObjectProtocol for DragSource {}

    unsafe impl NSDraggingSource for DragSource {
        #[unsafe(method(draggingSession:sourceOperationMaskForDraggingContext:))]
        fn operations(&self, _session: &NSDraggingSession, _context: NSDraggingContext) -> NSDragOperation {
            // Never "move": GBackup must stay where it is.
            NSDragOperation::Copy | NSDragOperation::Link | NSDragOperation::Generic
        }

        #[unsafe(method(draggingSession:endedAtPoint:operation:))]
        fn ended(&self, _session: &NSDraggingSession, _at: NSPoint, operation: NSDragOperation) {
            gbackup_core::logfile::write(if operation.is_empty() { "GBackup icon let go outside the list" } else { "GBackup icon dropped into the list" });
            ENDED.store(true, Ordering::SeqCst);
        }
    }
);

thread_local! {
    static SOURCE: RefCell<Option<Retained<DragSource>>> = const { RefCell::new(None) };
}

/// Start dragging `file` out of our window titled `title`, from where the
/// pointer is now. False when it could not be started.
pub(crate) fn drag_out(title: &str, file: &Path) -> bool {
    let (Some(mtm), Some(path)) = (MainThreadMarker::new(), file.to_str()) else { return false };
    let app = NSApplication::sharedApplication(mtm);
    let Some(window) = app.windows().iter().find(|w| w.title().to_string() == title) else { return false };
    let Some(view) = window.contentView() else { return false };
    let at = window.mouseLocationOutsideOfEventStream();
    let Some(event) = NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
        NSEventType::LeftMouseDragged,
        at,
        NSEventModifierFlags::empty(),
        NSProcessInfo::processInfo().systemUptime(),
        window.windowNumber(),
        None,
        0,
        1,
        1.0,
    ) else {
        return false;
    };
    let path = NSString::from_str(path);
    let url = NSURL::fileURLWithPath(&path);
    let item = NSDraggingItem::initWithPasteboardWriter(NSDraggingItem::alloc(), ProtocolObject::from_ref(&*url));
    let icon = NSWorkspace::sharedWorkspace().iconForFile(&path);
    let here = view.convertPoint_fromView(at, None);
    const SIDE: f64 = 64.0;
    let frame = NSRect::new(NSPoint::new(here.x - SIDE / 2.0, here.y - SIDE / 2.0), NSSize::new(SIDE, SIDE));
    unsafe { item.setDraggingFrame_contents(frame, Some(&icon)) };
    let source: Retained<DragSource> = unsafe { msg_send![DragSource::alloc(mtm), init] };
    view.beginDraggingSessionWithItems_event_source(&NSArray::from_retained_slice(&[item]), &event, ProtocolObject::from_ref(&*source));
    // Kept alive for as long as the drag may last.
    SOURCE.with(|s| *s.borrow_mut() = Some(source));
    true
}

#[link(name = "ServiceManagement", kind = "framework")]
extern "C" {}

/// Register the LaunchAgent inside the app (Contents/Library/LaunchAgents) with macOS, or take it back.
pub(crate) fn register_daily_check(on: bool) -> Result<(), String> {
    use objc2::{msg_send, rc::Retained, runtime::{AnyClass, AnyObject}};
    use objc2_foundation::{NSError, NSString};
    let class = AnyClass::get(c"SMAppService").ok_or("this needs macOS 13 or later")?;
    let name = NSString::from_str("io.gworkshop.gbackup.daily.plist");
    // Safe: the names and types are those of Apple's SMAppService (macOS 13).
    let (done, status) = unsafe {
        let service: Retained<AnyObject> = msg_send![class, agentServiceWithPlistName: &*name];
        let done: Result<(), Retained<NSError>> = if on { msg_send![&*service, registerAndReturnError: _] } else { msg_send![&*service, unregisterAndReturnError: _] };
        let status: isize = msg_send![&*service, status];
        (done, status)
    };
    // 1: on. 2: on, once the person allows it in System Settings. Asking twice is no fault.
    if done.is_ok() || (status == 1 || status == 2) == on {
        return Ok(());
    }
    Err(done.err().map(|e| e.localizedDescription().to_string()).unwrap_or_default())
}

/// GBackup puts its window up itself, so macOS has none to bring back. Without
/// this, a GBackup that ended while opening makes macOS ask at the next start
/// whether to "reopen its windows", and nothing opens until that is answered.
pub(crate) fn no_window_restoring() {
    use objc2_foundation::{NSString, NSUserDefaults};
    NSUserDefaults::standardUserDefaults().setBool_forKey(true, &NSString::from_str("ApplePersistenceIgnoreState"));
}
