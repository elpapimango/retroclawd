use std::collections::HashSet;
use std::hash::Hash;

/// Which buttons are down, went down or went up since the last [`clear`](ButtonInput::clear): the same contract as Bevy's
/// `ButtonInput`, so the key-routing code that was written against it did not have to change. A front end calls
/// [`press`](ButtonInput::press) / [`release`](ButtonInput::release) as its events arrive and `clear` once per frame
/// after the frame has been handled.
#[derive(Debug, Clone)]
pub struct ButtonInput<T: Copy + Eq + Hash> {
    pressed: HashSet<T>,
    just_pressed: HashSet<T>,
    just_released: HashSet<T>,
}

impl<T: Copy + Eq + Hash> Default for ButtonInput<T> {
    fn default() -> Self {
        Self {
            pressed: HashSet::new(),
            just_pressed: HashSet::new(),
            just_released: HashSet::new(),
        }
    }
}

impl<T: Copy + Eq + Hash> ButtonInput<T> {
    /// Registers a press. Pressing a button that is already down does nothing.
    pub fn press(&mut self, input: T) {
        if self.pressed.insert(input) {
            self.just_pressed.insert(input);
        }
    }

    /// Registers a release. Releasing a button that is not down does nothing.
    pub fn release(&mut self, input: T) {
        if self.pressed.remove(&input) {
            self.just_released.insert(input);
        }
    }

    /// Releases every button that is down.
    pub fn release_all(&mut self) {
        self.just_released.extend(self.pressed.drain());
    }

    /// Whether the button is down.
    #[must_use]
    pub fn pressed(&self, input: T) -> bool {
        self.pressed.contains(&input)
    }

    /// Whether any of the buttons is down.
    pub fn any_pressed(&self, inputs: impl IntoIterator<Item = T>) -> bool {
        inputs.into_iter().any(|i| self.pressed(i))
    }

    /// Whether the button went down since the last `clear`.
    #[must_use]
    pub fn just_pressed(&self, input: T) -> bool {
        self.just_pressed.contains(&input)
    }

    /// Whether the button went up since the last `clear`.
    #[must_use]
    pub fn just_released(&self, input: T) -> bool {
        self.just_released.contains(&input)
    }

    /// The buttons that are down.
    pub fn get_pressed(&self) -> impl Iterator<Item = &T> {
        self.pressed.iter()
    }

    /// The buttons that went down since the last `clear`.
    pub fn get_just_pressed(&self) -> impl Iterator<Item = &T> {
        self.just_pressed.iter()
    }

    /// The buttons that went up since the last `clear`.
    pub fn get_just_released(&self) -> impl Iterator<Item = &T> {
        self.just_released.iter()
    }

    /// Forgets what went down and up (not what is down): called once a frame has been handled.
    pub fn clear(&mut self) {
        self.just_pressed.clear();
        self.just_released.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_press_is_just_pressed_until_cleared_and_stays_pressed() {
        let mut input = ButtonInput::<u8>::default();
        input.press(1);
        input.press(1);
        assert!(input.pressed(1) && input.just_pressed(1));
        input.clear();
        assert!(input.pressed(1) && !input.just_pressed(1));
        input.release(1);
        assert!(!input.pressed(1) && input.just_released(1));
        input.release(1);
        input.clear();
        assert!(!input.just_released(1));
    }

    #[test]
    fn release_all_reports_every_key_that_was_down() {
        let mut input = ButtonInput::<u8>::default();
        input.press(1);
        input.press(2);
        input.clear();
        input.release_all();
        assert!(input.just_released(1) && input.just_released(2) && !input.pressed(1));
    }

    #[test]
    fn key_names_round_trip() {
        use crate::input::KeyCode;
        for key in KeyCode::ALL {
            assert_eq!(KeyCode::from_name(&format!("{key:?}")), Some(key));
        }
        assert_eq!(KeyCode::from_name("SuperLeft"), Some(KeyCode::SuperLeft));
        assert_eq!(KeyCode::from_name("Nope"), None);
    }
}
