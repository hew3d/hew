//! How the Mac Settings window changes height without showing a blank strip.
//!
//! WKWebView repaints a few frames behind a window that is resizing it, and
//! not at all while a blocking animation holds the main thread. So the web
//! view is first pinned by its top edge at the taller of the old and new
//! heights, hanging below the window where nothing shows it, and the window
//! is resized only once the page has drawn two frames like that. The resize
//! then reveals what is already painted.

#[cfg(target_os = "macos")]
pub(crate) use mac::*;

use std::sync::atomic::{AtomicU64, Ordering};

/// How long a fit waits for the web view to paint before it resizes anyway.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) const PAINT_TIMEOUT: std::time::Duration = std::time::Duration::from_millis(250);

/// The longest the Settings window takes to change height, in seconds.
/// AppKit's own time for a window resize grows with the distance, to about
/// 0.35 s.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
const LONGEST_RESIZE: f64 = 0.18;

/// How long a resize takes, given AppKit's own time for it.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn resize_seconds(appkit: f64) -> f64 {
    appkit.min(LONGEST_RESIZE)
}

/// The script that returns after the page has drawn two frames: the first
/// callback runs before the frame with the new size is drawn, the second
/// after it.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
const TWO_FRAMES: &str =
    "await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)))";

/// Whether a fit numbered `seq` is overtaken by the newest number `latest`
/// that has arrived. Numbers only grow, so an older fit that arrives late
/// is overtaken too; it is not an error.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn overtaken_by(latest: u64, seq: u64) -> bool {
    latest > seq
}

/// The newest fit number to have arrived. The page sends numbers that only
/// grow, so a fit that arrives late never takes the window back.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) struct Latest(AtomicU64);

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
impl Latest {
    pub(crate) const fn new() -> Self {
        Self(AtomicU64::new(0))
    }

    /// Records that a fit numbered `seq` has arrived.
    pub(crate) fn arrive(&self, seq: u64) {
        self.0.fetch_max(seq, Ordering::SeqCst);
    }

    /// Whether a newer fit has arrived than `seq`.
    pub(crate) fn overtaken(&self, seq: u64) -> bool {
        overtaken_by(self.0.load(Ordering::SeqCst), seq)
    }
}

/// Whether a resize waits for the web view to paint first. A window nobody
/// can see is resized at once: a hidden or covered web view may never answer.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn waits_for_paint(visible: bool, occluded: bool) -> bool {
    visible && !occluded
}

/// The `y` and height of the pinned web view in a superview `superview`
/// points tall, for a window about to change height by `change`. Its top
/// stays on the superview's top.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn pinned_span(superview: f64, change: f64, flipped: bool) -> (f64, f64) {
    let height = superview + change.max(0.0);
    let y = if flipped { 0.0 } else { superview - height };
    (y, height)
}

#[cfg(target_os = "macos")]
mod mac {
    use super::{pinned_span, resize_seconds, TWO_FRAMES};
    use objc2::rc::Retained;
    use objc2::runtime::{AnyObject, ProtocolObject};
    use objc2::{sel, AnyThread, MainThreadMarker};
    use objc2_app_kit::{
        NSAnimationBlockingMode, NSAutoresizingMaskOptions, NSView, NSViewAnimation,
        NSViewAnimationEndFrameKey, NSViewAnimationKey, NSViewAnimationStartFrameKey,
        NSViewAnimationTargetKey, NSWindow,
    };
    use objc2_foundation::{
        NSArray, NSDictionary, NSError, NSMutableDictionary, NSObjectProtocol, NSRect, NSString,
        NSValue,
    };
    use objc2_web_kit::{WKContentWorld, WKWebView};

    /// What [`unpin`] needs to put the web view back.
    pub(crate) struct Pin {
        mask: NSAutoresizingMaskOptions,
        frame: NSRect,
        superview_height: f64,
    }

    /// The web view somewhere under `view`.
    fn web_view_under(view: &NSView) -> Option<Retained<WKWebView>> {
        for child in view.subviews() {
            match child.downcast::<WKWebView>() {
                Ok(web) => return Some(web),
                Err(child) => {
                    if let Some(web) = web_view_under(&child) {
                        return Some(web);
                    }
                }
            }
        }
        None
    }

    fn web_view_of(window: &NSWindow) -> Option<Retained<WKWebView>> {
        web_view_under(&*window.contentView()?)
    }

    /// Pin the web view by its top edge, tall enough for a window about to
    /// change height by `change`, and call `painted` once the page has drawn
    /// like that. `None`, and nothing done, when there is no web view filling
    /// its superview (a docked inspector shares it), or before macOS 11,
    /// which cannot wait on a script. Main thread only.
    pub(crate) fn pin(window: &NSWindow, change: f64, painted: impl Fn() + 'static) -> Option<Pin> {
        let mtm = MainThreadMarker::new()?;
        let web = web_view_of(window)?;
        if !web.respondsToSelector(sel!(
            callAsyncJavaScript:arguments:inFrame:inContentWorld:completionHandler:
        )) {
            return None;
        }
        // SAFETY: reading the superview of a live view on the main thread.
        let superview = unsafe { web.superview() }?;
        let bounds = superview.bounds();
        let frame = web.frame();
        if frame != bounds {
            return None;
        }
        let pin = Pin {
            mask: web.autoresizingMask(),
            frame,
            superview_height: bounds.size.height,
        };
        let flipped = superview.isFlipped();
        let (y, height) = pinned_span(bounds.size.height, change, flipped);
        let below = if flipped {
            NSAutoresizingMaskOptions::ViewMaxYMargin
        } else {
            NSAutoresizingMaskOptions::ViewMinYMargin
        };
        web.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable | below);
        let mut pinned = frame;
        pinned.origin.y = y;
        pinned.size.height = height;
        web.setFrame(pinned);

        let done = block2::RcBlock::new(move |_: *mut AnyObject, _: *mut NSError| painted());
        // SAFETY: a public WebKit call on a live web view on the main
        // thread, with no arguments for the script.
        unsafe {
            web.callAsyncJavaScript_arguments_inFrame_inContentWorld_completionHandler(
                &NSString::from_str(TWO_FRAMES),
                None,
                None,
                &WKContentWorld::pageWorld(mtm),
                Some(&done),
            );
        }
        Some(pin)
    }

    /// Give the web view back to its superview's autoresizing, filling it at
    /// whatever height it now has. Main thread only.
    pub(crate) fn unpin(window: &NSWindow, pin: &Pin) {
        let Some(web) = web_view_of(window) else {
            return;
        };
        // SAFETY: reading the superview of a live view on the main thread.
        let Some(superview) = (unsafe { web.superview() }) else {
            return;
        };
        let mut frame = pin.frame;
        frame.size.height += superview.bounds().size.height - pin.superview_height;
        web.setAutoresizingMask(pin.mask);
        web.setFrame(frame);
    }

    /// Animate `window` to `frame`. The call returns when the animation is
    /// over.
    ///
    /// `setFrame:display:animate:` takes its length from an app-wide
    /// default, so the animation is an `NSViewAnimation`, whose length is
    /// its own.
    pub(crate) fn animate_frame(window: &NSWindow, frame: NSRect) {
        let seconds = resize_seconds(window.animationResizeTime(frame));
        let entries = NSMutableDictionary::<NSViewAnimationKey, AnyObject>::new();
        let from = NSValue::new(window.frame());
        let to = NSValue::new(frame);
        // SAFETY: the three keys AppKit documents for a view animation, with
        // a window as the target and rectangles for the frames.
        let animation = unsafe {
            entries.setObject_forKey(window, ProtocolObject::from_ref(NSViewAnimationTargetKey));
            entries.setObject_forKey(
                &from,
                ProtocolObject::from_ref(NSViewAnimationStartFrameKey),
            );
            entries.setObject_forKey(&to, ProtocolObject::from_ref(NSViewAnimationEndFrameKey));
            let entries: &NSDictionary<NSViewAnimationKey, AnyObject> = &entries;
            let animations = NSArray::from_slice(&[entries]);
            let animation =
                NSViewAnimation::initWithViewAnimations(NSViewAnimation::alloc(), &animations);
            animation.setAnimationBlockingMode(NSAnimationBlockingMode::Blocking);
            animation
        };
        animation.setDuration(seconds);
        animation.startAnimation();
        // Whole points at the end, whatever the last step left.
        window.setFrame_display(frame, true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_growing_window_pins_the_web_view_hanging_below_it() {
        assert_eq!(pinned_span(400.0, 300.0, false), (-300.0, 700.0));
        assert_eq!(pinned_span(400.0, 300.0, true), (0.0, 700.0));
    }

    #[test]
    fn a_shrinking_window_keeps_the_web_view_at_its_height() {
        assert_eq!(pinned_span(700.0, -300.0, false), (0.0, 700.0));
        assert_eq!(pinned_span(700.0, -300.0, true), (0.0, 700.0));
    }

    #[test]
    fn only_a_window_someone_can_see_waits_for_the_paint() {
        assert!(waits_for_paint(true, false));
        assert!(!waits_for_paint(false, false));
        assert!(!waits_for_paint(true, true));
        assert!(!waits_for_paint(false, true));
    }

    #[test]
    fn a_long_resize_is_shortened_and_a_short_one_is_left_alone() {
        assert_eq!(resize_seconds(0.35), LONGEST_RESIZE);
        assert_eq!(resize_seconds(0.1), 0.1);
    }

    #[test]
    fn a_fit_is_overtaken_only_by_a_newer_sequence() {
        assert!(overtaken_by(5, 4));
        assert!(!overtaken_by(5, 5));
        assert!(!overtaken_by(5, 6));
    }

    #[test]
    fn a_late_arrival_does_not_lower_the_latest() {
        let latest = Latest::new();
        latest.arrive(7);
        latest.arrive(6);
        assert!(latest.overtaken(6));
        assert!(!latest.overtaken(7));
    }
}
