//! The mouse of a machine that has one: a click in the window captures the host pointer (hidden, kept inside the window), the
//! `release_mouse` hotkey or a loss of focus gives it back, and its travel is scaled so that the machine's pointer moves about
//! as far on the screen as the host's would.

use winit::dpi::PhysicalPosition;
use winit::event_loop::ActiveEventLoop;
use winit::window::{CursorGrabMode, CursorIcon, CustomCursor, Window};

/// Windows: travel is read from the pointer itself, so the system's pointer speed applies. Elsewhere it is the raw counts
/// (warping the pointer back is not possible everywhere, on Wayland for one).
pub(super) const FROM_POINTER: bool = cfg!(windows);

/// Machine mouse counts for one physical pixel of host travel: one count moves a low-resolution machine pointer by one of its
/// pixels, which is two pixels of the frame (`frame` wide or high), shown `shown` physical pixels wide or high.
pub(super) fn counts_per_pixel(frame: u32, shown: f32) -> f64 {
    f64::from(frame) / 2.0 / f64::from(shown.max(1.0))
}

/// Takes the whole counts out of `travel` (at most what one event holds) and leaves the fraction for later.
pub(super) fn take_counts(travel: &mut f64) -> i8 {
    let whole = travel.trunc();
    *travel -= whole;
    whole.clamp(f64::from(i8::MIN), f64::from(i8::MAX)) as i8
}

fn centre(window: &Window) -> PhysicalPosition<f64> {
    let size = window.inner_size();
    PhysicalPosition::new(f64::from(size.width / 2), f64::from(size.height / 2))
}

/// A pointer image with nothing in it. Not `set_cursor_visible(false)`: on Windows winit holds a hidden, grabbed pointer on
/// the one pixel in the middle of the window, where it can never move.
pub(super) fn blank_cursor(event_loop: &ActiveEventLoop) -> Option<CustomCursor> {
    const SIDE: u16 = 16;
    let clear = vec![0; usize::from(SIDE) * usize::from(SIDE) * 4];
    match CustomCursor::from_rgba(clear, SIDE, SIDE, 0, 0) {
        Ok(source) => Some(event_loop.create_custom_cursor(source)),
        Err(e) => {
            tracing::warn!("cannot make a blank pointer: {e}");
            None
        }
    }
}

/// Blanks the pointer and keeps it in the window; `false` when the window system allows neither way of holding it.
pub(super) fn capture(window: &Window, blank: Option<&CustomCursor>) -> bool {
    if let Err(e) = window
        .set_cursor_grab(CursorGrabMode::Confined)
        .or_else(|_| window.set_cursor_grab(CursorGrabMode::Locked))
    {
        tracing::warn!("cannot capture the mouse: {e}");
        return false;
    }
    if let Some(blank) = blank {
        window.set_cursor(blank.clone());
    }
    if FROM_POINTER {
        let _ = window.set_cursor_position(centre(window));
    }
    true
}

pub(super) fn release(window: &Window) {
    let _ = window.set_cursor_grab(CursorGrabMode::None);
    window.set_cursor(CursorIcon::Default);
}

/// How far a captured pointer now at `position` has travelled, and puts it back in the middle.
pub(super) fn pointer_travel(window: &Window, position: PhysicalPosition<f64>) -> (f64, f64) {
    let centre = centre(window);
    let travel = (position.x - centre.x, position.y - centre.y);
    if travel != (0.0, 0.0) {
        let _ = window.set_cursor_position(centre);
    }
    travel
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn travel_is_scaled_by_the_size_of_the_picture() {
        // an ST frame shown three times its size: six host pixels move the low-resolution pointer by one
        assert!((counts_per_pixel(640, 1920.0) * 6.0 - 1.0).abs() < 1e-9);
    }

    #[test]
    fn fractions_of_a_count_add_up_and_one_event_stays_in_range() {
        let mut travel = 0.0;
        let mut sent = 0;
        for _ in 0..8 {
            travel += 0.25;
            sent += i32::from(take_counts(&mut travel));
        }
        assert_eq!(sent, 2);
        travel = -500.5;
        assert_eq!(take_counts(&mut travel), i8::MIN);
        assert!(travel.abs() < 1.0);
    }
}
