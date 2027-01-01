//! The HID reports of multi-axis controllers, as Blender's
//! `GHOST_SystemWin32::processNDOF` reads them, kept apart from the Raw
//! Input calls that deliver them (`win.rs`) so the tests run on every
//! platform.
//!
//! The first byte is the report's id:
//!
//! - `0x01`: translation, three little-endian `i16`s; in a report of 13
//!   bytes the rotation follows in the same way
//! - `0x02`: rotation, three little-endian `i16`s
//! - `0x03`: the buttons held, a little-endian bitmask
//!
//! Newer devices send their buttons as arrays instead (`0x1c`, `0x1d`),
//! which are not read yet.

use super::Button;

/// 3Dconnexion's USB vendor id.
const VENDOR_3DCONNEXION: u32 = 0x256f;
/// Logitech's, under which 3Dconnexion sold its earlier devices.
const VENDOR_LOGITECH: u32 = 0x046d;

/// Whether a multi-axis controller with these USB ids is a 3D mouse. A
/// joystick or a throttle is a multi-axis controller too, and one whose axis
/// does not rest at zero would move the view without end. Logitech's own
/// products share its vendor id, so there only the 3Dconnexion ones count:
/// `0xc603` (the first SpaceMouse Plus XT) to `0xc62b` (the SpaceMouse Pro).
pub(super) fn is_3d_mouse(vendor: u32, product: u32) -> bool {
    match vendor {
        VENDOR_3DCONNEXION => true,
        VENDOR_LOGITECH => (0xc603..=0xc62b).contains(&product),
        _ => false,
    }
}

/// What the device last said.
pub(super) struct Device {
    /// `[x, y, z, rx, ry, rz]` as the HID reports have them.
    axes: [i32; 6],
    /// The buttons held, one bit each.
    buttons: u32,
}

/// What one report changed.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Change {
    /// The cap's deflection, translation and rotation, in the frontend's
    /// convention.
    Motion([i32; 3], [i32; 3]),
    /// The buttons pressed or released since the last report.
    Buttons(Vec<Button>),
}

fn i16_at(report: &[u8], at: usize) -> i32 {
    match report.get(at..at + 2) {
        Some(b) => i16::from_le_bytes([b[0], b[1]]) as i32,
        None => 0,
    }
}

fn triple(report: &[u8], at: usize) -> [i32; 3] {
    [0, 2, 4].map(|offset| i16_at(report, at + offset))
}

impl Device {
    /// At rest, no button held.
    pub(super) const fn new() -> Device {
        Device {
            axes: [0; 6],
            buttons: 0,
        }
    }

    /// The deflection in the frontend's convention (see `spacemouse.rs`).
    /// It differs from the HID one only in z, which points down there and up
    /// here, so z and the rotation about it flip sign.
    fn motion(&self) -> Change {
        let [x, y, z, rx, ry, rz] = self.axes;
        Change::Motion([x, y, -z], [rx, ry, -rz])
    }

    /// Takes one report in. `None` for a report that is not read.
    pub(super) fn report(&mut self, report: &[u8]) -> Option<Change> {
        match report.first()? {
            0x01 => {
                self.axes[..3].copy_from_slice(&triple(report, 1));
                if report.len() >= 13 {
                    self.axes[3..].copy_from_slice(&triple(report, 7));
                }
                Some(self.motion())
            }
            0x02 => {
                self.axes[3..].copy_from_slice(&triple(report, 1));
                Some(self.motion())
            }
            0x03 => {
                let mut mask = [0u8; 4];
                for (to, from) in mask.iter_mut().zip(&report[1..]) {
                    *to = *from;
                }
                let held = u32::from_le_bytes(mask);
                let changed = held ^ self.buttons;
                self.buttons = held;
                let buttons = (0..32)
                    .filter(|bit| changed & (1 << bit) != 0)
                    .map(|bit| Button {
                        button: bit,
                        pressed: held & (1 << bit) != 0,
                    })
                    .collect();
                Some(Change::Buttons(buttons))
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report(id: u8, values: &[i16]) -> Vec<u8> {
        let mut out = vec![id];
        out.extend(values.iter().flat_map(|v| v.to_le_bytes()));
        out
    }

    #[test]
    fn only_3dconnexion_devices_count_as_3d_mice() {
        // A SpaceMouse Pro Wireless, and a Space Navigator under Logitech's id.
        assert!(is_3d_mouse(0x256f, 0xc631));
        assert!(is_3d_mouse(0x046d, 0xc626));
        // A Logitech gamepad and joystick, and another maker's throttle.
        assert!(!is_3d_mouse(0x046d, 0xc21d));
        assert!(!is_3d_mouse(0x046d, 0xc215));
        assert!(!is_3d_mouse(0x044f, 0xb687));
    }

    #[test]
    fn translation_and_rotation_in_two_reports_add_up_to_one_deflection() {
        let mut device = Device::new();
        assert_eq!(
            device.report(&report(0x01, &[100, -200, 300])),
            Some(Change::Motion([100, -200, -300], [0, 0, 0]))
        );
        assert_eq!(
            device.report(&report(0x02, &[-10, 20, -30])),
            Some(Change::Motion([100, -200, -300], [-10, 20, 30]))
        );
    }

    #[test]
    fn a_long_translation_report_carries_the_rotation_too() {
        let mut device = Device::new();
        assert_eq!(
            device.report(&report(0x01, &[1, 2, 3, 4, 5, 6])),
            Some(Change::Motion([1, 2, -3], [4, 5, -6]))
        );
    }

    #[test]
    fn the_largest_deflection_flips_sign_without_overflow() {
        let mut device = Device::new();
        assert_eq!(
            device.report(&report(0x01, &[0, 0, i16::MIN])),
            Some(Change::Motion([0, 0, 32768], [0, 0, 0]))
        );
    }

    #[test]
    fn buttons_are_told_by_what_changed() {
        let mut device = Device::new();
        let button = |button, pressed| Button { button, pressed };
        assert_eq!(
            device.report(&[0x03, 0b0000_0101, 0, 0, 0]),
            Some(Change::Buttons(vec![button(0, true), button(2, true)]))
        );
        // One let go, one still held, one more in the last byte.
        assert_eq!(
            device.report(&[0x03, 0b0000_0100, 0, 0, 0x80]),
            Some(Change::Buttons(vec![button(0, false), button(31, true)]))
        );
    }

    #[test]
    fn a_button_report_shorter_than_the_mask_is_read_as_far_as_it_goes() {
        let mut device = Device::new();
        assert_eq!(
            device.report(&[0x03, 0b10]),
            Some(Change::Buttons(vec![Button {
                button: 1,
                pressed: true
            }]))
        );
    }

    #[test]
    fn an_empty_or_unknown_report_changes_nothing() {
        let mut device = Device::new();
        assert_eq!(device.report(&[]), None);
        assert_eq!(device.report(&[0x1c, 1, 0]), None);
    }
}
