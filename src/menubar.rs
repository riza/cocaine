//! cocaine in the macOS menu bar: a bolt whose menu keeps the machine awake
//! indefinitely or for a fixed time, with the time left beside the icon.
//! The power assertion lives exactly as long as "awake" is on, and the OS
//! releases it if the process dies.

use std::cell::{Cell, RefCell};
use std::time::{Duration, Instant};

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Sel};
use objc2::{DefinedClass, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSCellImagePosition, NSControlStateValueOff,
    NSControlStateValueOn, NSImage, NSMenu, NSMenuItem, NSStatusBar, NSStatusItem,
    NSVariableStatusItemLength,
};
use objc2_foundation::{
    MainThreadMarker, NSObject, NSObjectProtocol, NSRunLoop, NSRunLoopCommonModes, NSString,
    NSTimer,
};

use crate::format_duration;
use crate::power::{AssertionType, PowerAssertion};

/// The fixed durations offered under "Keep Awake For", in seconds.
const DURATIONS: [(isize, &str); 5] = [
    (15 * 60, "15 Minutes"),
    (30 * 60, "30 Minutes"),
    (60 * 60, "1 Hour"),
    (2 * 60 * 60, "2 Hours"),
    (5 * 60 * 60, "5 Hours"),
];

/// A running keep-awake: the held assertion and its time window.
struct Awake {
    assertion: PowerAssertion,
    since: Instant,
    until: Option<Instant>,
}

struct Ivars {
    /// What to prevent while "Keep Display Awake" is off.
    base: AssertionType,
    display: Cell<bool>,
    awake: RefCell<Option<Awake>>,
    timer: RefCell<Option<Retained<NSTimer>>>,
    status_item: Retained<NSStatusItem>,
    status_line: Retained<NSMenuItem>,
    turn_off: Retained<NSMenuItem>,
    display_toggle: Retained<NSMenuItem>,
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements; Menubar has no Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Ivars]
    struct Menubar;

    unsafe impl NSObjectProtocol for Menubar {}

    impl Menubar {
        /// A "Keep Awake" item; its tag is the duration in seconds, 0 for no limit.
        #[unsafe(method(keepAwake:))]
        fn keep_awake(&self, sender: &NSMenuItem) {
            self.start(u64::try_from(sender.tag()).unwrap_or(0));
        }

        #[unsafe(method(turnOff:))]
        fn turn_off(&self, _sender: &AnyObject) {
            self.stop();
        }

        #[unsafe(method(toggleDisplay:))]
        fn toggle_display(&self, _sender: &AnyObject) {
            let ivars = self.ivars();
            ivars.display.set(!ivars.display.get());
            let swapped = self.swap_assertion();
            self.refresh();
            if let Err(e) = swapped {
                self.show_error(&e);
            }
        }

        #[unsafe(method(tick:))]
        fn tick(&self, _timer: &NSTimer) {
            let expired = self
                .ivars()
                .awake
                .borrow()
                .as_ref()
                .and_then(|a| a.until)
                .is_some_and(|until| Instant::now() >= until);
            if expired {
                self.stop();
            } else {
                self.refresh();
            }
        }
    }
);

impl Menubar {
    fn new(mtm: MainThreadMarker, app: &NSApplication, display: bool, system: bool) -> Retained<Self> {
        let status_item =
            NSStatusBar::systemStatusBar().statusItemWithLength(NSVariableStatusItemLength);
        let menu = NSMenu::new(mtm);
        menu.setAutoenablesItems(false);

        let status_line = menu_item(mtm, "", None, "");
        status_line.setEnabled(false);
        menu.addItem(&status_line);
        menu.addItem(&NSMenuItem::separatorItem(mtm));

        let forever = menu_item(mtm, "Keep Awake", Some(sel!(keepAwake:)), "");
        menu.addItem(&forever);

        let for_menu = NSMenu::new(mtm);
        for_menu.setAutoenablesItems(false);
        let timed: Vec<_> = DURATIONS
            .iter()
            .map(|&(secs, title)| {
                let item = menu_item(mtm, title, Some(sel!(keepAwake:)), "");
                item.setTag(secs);
                for_menu.addItem(&item);
                item
            })
            .collect();
        let keep_for = menu_item(mtm, "Keep Awake For", None, "");
        keep_for.setSubmenu(Some(&for_menu));
        menu.addItem(&keep_for);

        let turn_off = menu_item(mtm, "Turn Off", Some(sel!(turnOff:)), "");
        menu.addItem(&turn_off);
        menu.addItem(&NSMenuItem::separatorItem(mtm));

        let display_toggle = menu_item(mtm, "Keep Display Awake", Some(sel!(toggleDisplay:)), "");
        menu.addItem(&display_toggle);
        menu.addItem(&NSMenuItem::separatorItem(mtm));

        let quit = menu_item(mtm, "Quit cocaine", Some(sel!(terminate:)), "q");
        let app_target: &AnyObject = app;
        // SAFETY: NSApplication responds to terminate:.
        unsafe { quit.setTarget(Some(app_target)) };
        menu.addItem(&quit);

        status_item.setMenu(Some(&menu));
        if let Some(button) = status_item.button(mtm) {
            button.setImagePosition(NSCellImagePosition::ImageLeading);
        }

        let this = Self::alloc(mtm).set_ivars(Ivars {
            base: if system {
                AssertionType::System
            } else {
                AssertionType::IdleSystem
            },
            display: Cell::new(display),
            awake: RefCell::new(None),
            timer: RefCell::new(None),
            status_item,
            status_line,
            turn_off,
            display_toggle,
        });
        // SAFETY: NSObject's init has this signature.
        let this: Retained<Self> = unsafe { msg_send![super(this), init] };

        let target: &AnyObject = &this;
        let ivars = this.ivars();
        for item in timed
            .iter()
            .chain([&forever, &ivars.turn_off, &ivars.display_toggle])
        {
            // SAFETY: Menubar implements every action these items send; menu
            // items hold their target weakly and `run` keeps Menubar alive.
            unsafe { item.setTarget(Some(target)) };
        }
        this.refresh();
        this
    }

    fn assertion_type(&self) -> AssertionType {
        if self.ivars().display.get() {
            AssertionType::IdleDisplay
        } else {
            self.ivars().base
        }
    }

    fn hold(&self) -> Result<PowerAssertion, String> {
        PowerAssertion::new(self.assertion_type(), "cocaine: keeping your machine awake")
    }

    /// Keeps awake for `secs` seconds from now, or until turned off when 0.
    /// Already awake, only the deadline changes.
    fn start(&self, secs: u64) {
        let ivars = self.ivars();
        let until = (secs > 0).then(|| Instant::now() + Duration::from_secs(secs));
        let mut awake = ivars.awake.borrow_mut();
        if let Some(a) = awake.as_mut() {
            a.until = until;
        } else {
            match self.hold() {
                Ok(assertion) => {
                    *awake = Some(Awake {
                        assertion,
                        since: Instant::now(),
                        until,
                    });
                }
                Err(e) => {
                    drop(awake);
                    self.show_error(&e);
                    return;
                }
            }
        }
        drop(awake);
        self.start_timer();
        self.refresh();
    }

    fn stop(&self) {
        let ivars = self.ivars();
        if let Some(timer) = ivars.timer.borrow_mut().take() {
            timer.invalidate();
        }
        ivars.awake.borrow_mut().take();
        self.refresh();
    }

    /// Re-takes the assertion after the display toggle changed its type.
    /// The new one is held before the old one goes, so sleep never slips in.
    fn swap_assertion(&self) -> Result<(), String> {
        let mut awake = self.ivars().awake.borrow_mut();
        if let Some(a) = awake.as_mut() {
            a.assertion = self.hold()?;
        }
        Ok(())
    }

    fn start_timer(&self) {
        let mut timer = self.ivars().timer.borrow_mut();
        if timer.is_some() {
            return;
        }
        let target: &AnyObject = self;
        // SAFETY: Menubar implements tick: taking the timer; the timer retains
        // its target until invalidated in `stop`.
        let t = unsafe {
            NSTimer::timerWithTimeInterval_target_selector_userInfo_repeats(
                1.0,
                target,
                sel!(tick:),
                None,
                true,
            )
        };
        // Common modes keep it ticking while the menu is open.
        // SAFETY: NSRunLoopCommonModes is a valid run loop mode.
        unsafe { NSRunLoop::currentRunLoop().addTimer_forMode(&t, NSRunLoopCommonModes) };
        *timer = Some(t);
    }

    /// Redraws the icon, the time beside it and the menu from the state.
    fn refresh(&self) {
        let ivars = self.ivars();
        let mtm = self.mtm();
        let awake = ivars.awake.borrow();
        let now = Instant::now();

        let (symbol, clock, status) = match awake.as_ref() {
            None => ("bolt.slash", String::new(), "Sleep allowed".to_string()),
            Some(Awake { until: None, since, .. }) => (
                "bolt.fill",
                String::new(),
                format!("Awake for {}", format_duration(now - *since)),
            ),
            Some(Awake { until: Some(until), .. }) => {
                let left = until.saturating_duration_since(now);
                (
                    "bolt.fill",
                    countdown(left),
                    format!("Awake · {} left", format_duration(round_up(left))),
                )
            }
        };
        let tooltip = match awake.as_ref() {
            Some(a) => format!("cocaine: preventing {}", a.assertion.assertion_type()),
            None => "cocaine".to_string(),
        };

        if let Some(button) = ivars.status_item.button(mtm) {
            let image = NSImage::imageWithSystemSymbolName_accessibilityDescription(
                &NSString::from_str(symbol),
                Some(&NSString::from_str("cocaine")),
            );
            match image {
                Some(image) => {
                    image.setTemplate(true);
                    button.setImage(Some(&image));
                    button.setTitle(&NSString::from_str(&clock));
                }
                None => {
                    let mark = if awake.is_some() { "⚡︎" } else { "z" };
                    button.setTitle(&NSString::from_str(&format!("{mark}{clock}")));
                }
            }
            button.setToolTip(Some(&NSString::from_str(&tooltip)));
        }
        ivars.status_line.setTitle(&NSString::from_str(&status));
        ivars.turn_off.setEnabled(awake.is_some());
        ivars.display_toggle.setState(if ivars.display.get() {
            NSControlStateValueOn
        } else {
            NSControlStateValueOff
        });
    }

    /// Shows why keeping awake failed where the status line usually is.
    fn show_error(&self, error: &str) {
        self.ivars()
            .status_line
            .setTitle(&NSString::from_str(&format!("Could not keep awake: {error}")));
    }
}

fn menu_item(mtm: MainThreadMarker, title: &str, action: Option<Sel>, key: &str) -> Retained<NSMenuItem> {
    // SAFETY: every action passed in is implemented by the item's target.
    unsafe {
        NSMenuItem::initWithTitle_action_keyEquivalent(
            NSMenuItem::alloc(mtm),
            &NSString::from_str(title),
            action,
            &NSString::from_str(key),
        )
    }
}

/// Whole seconds, rounded up so a running timer never reads zero.
fn round_up(d: Duration) -> Duration {
    Duration::from_secs(d.as_secs() + u64::from(d.subsec_nanos() > 0))
}

/// The compact countdown beside the icon: `1:02:05` or `4:59`.
fn countdown(left: Duration) -> String {
    let secs = round_up(left).as_secs();
    let (h, m, s) = (secs / 3600, (secs % 3600) / 60, secs % 60);
    if h > 0 {
        format!(" {h}:{m:02}:{s:02}")
    } else {
        format!(" {m}:{s:02}")
    }
}

/// Runs the menu bar app on the main thread until Quit. `display` and
/// `system` preset what to prevent; a nonzero `timeout` starts awake for that
/// many seconds.
pub fn run(display: bool, system: bool, timeout: u64) {
    let Some(mtm) = MainThreadMarker::new() else {
        eprintln!("cocaine: the menu bar must run on the main thread");
        std::process::exit(1);
    };
    let app = NSApplication::sharedApplication(mtm);
    // A menu bar extra: no Dock icon, no app menu.
    app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    let menubar = Menubar::new(mtm, &app, display, system);
    if timeout > 0 {
        menubar.start(timeout);
    }
    app.run();
}
