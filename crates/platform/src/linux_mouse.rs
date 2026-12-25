//! The mouse's own counts on Linux, through XInput 2's raw motion (`libXi`): what the mouse
//! reported before the desktop's acceleration, which the original's pointer law takes
//! (`crate::mouse`). Only devices whose axes are relative count: a tablet, a touch screen or a
//! virtual machine's pointer reports places, and then the system's pointer leads.

use crate::Error;
use crate::linux::{functions, library};
use std::ffi::{c_char, c_void};

type Display = *mut c_void;
type Id = u64;

/// `GenericEvent`, `XI_RawMotion`, `XIAllMasterDevices` and `XIAllDevices`.
const GENERIC_EVENT: i32 = 35;
const RAW_MOTION: i32 = 17;
const ALL_MASTERS: i32 = 1;
const ALL_DEVICES: i32 = 0;
/// `XIValuatorClass` and `XIModeRelative`.
const VALUATOR_CLASS: i32 = 2;
const MODE_RELATIVE: i32 = 0;
/// The raw motion's place in the event mask, and the mask's bytes.
const MASK_BYTES: usize = 3;
const _: () = assert!(RAW_MOTION / 8 == 2, "the third byte");
/// Devices and classes looked through at most.
const DEVICES_MAX: usize = 128;
const CLASSES_MAX: usize = 128;

#[repr(C)]
struct EventMask {
    device: i32,
    length: i32,
    mask: *mut u8,
}

#[repr(C)]
struct Cookie {
    kind: i32,
    serial: u64,
    send_event: i32,
    display: Display,
    extension: i32,
    event_kind: i32,
    number: u32,
    data: *mut RawEvent,
}

#[repr(C)]
struct RawEvent {
    kind: i32,
    serial: u64,
    send_event: i32,
    display: Display,
    extension: i32,
    event_kind: i32,
    time: u64,
    device: i32,
    source: i32,
    detail: i32,
    flags: i32,
    mask_length: i32,
    mask: *const u8,
    values: *const f64,
    raw_values: *const f64,
}

#[repr(C)]
struct DeviceInfo {
    device: i32,
    name: *const c_char,
    used_as: i32,
    attachment: i32,
    enabled: i32,
    class_count: i32,
    classes: *const *const ValuatorClass,
}

/// `XIValuatorClassInfo`, whose first two words every class has.
#[repr(C)]
struct ValuatorClass {
    class: i32,
    source: i32,
    number: i32,
    label: Id,
    minimum: f64,
    maximum: f64,
    value: f64,
    resolution: i32,
    mode: i32,
}

const _: () = assert!(size_of::<Cookie>() == 56, "XGenericEventCookie");
const _: () = assert!(size_of::<RawEvent>() == 96, "XIRawEvent");
const _: () = assert!(size_of::<DeviceInfo>() == 40, "XIDeviceInfo");

functions!(Input {
    version = c"XIQueryVersion": (Display, *mut i32, *mut i32) -> i32;
    select = c"XISelectEvents": (Display, Id, *mut EventMask, i32) -> i32;
    devices = c"XIQueryDevice": (Display, i32, *mut i32) -> *mut DeviceInfo;
    free_devices = c"XIFreeDeviceInfo": (*mut DeviceInfo) -> ();
});

functions!(Core {
    extension = c"XQueryExtension":
        (Display, *const c_char, *mut i32, *mut i32, *mut i32) -> i32;
    get = c"XGetEventData": (Display, *mut c_void) -> i32;
    free = c"XFreeEventData": (Display, *mut c_void) -> ();
});

/// What tells one raw motion from another: its time in milliseconds, its device and its values.
type Stamp = (u64, i32, u64, u64);

/// The raw motion of a display's mice, selected on its root window.
pub(crate) struct Mice {
    x: Core,
    input: Input,
    display: Display,
    opcode: i32,
    /// The source devices seen, and whether each one's axes are relative.
    relative: Vec<(i32, bool)>,
    /// The parts of counts not yet whole.
    rest: (f64, f64),
    /// The last raw motion taken, to know it when it comes a second time.
    last: Option<Stamp>,
}

impl Mice {
    /// Selects raw motion on `root`; none without XInput 2.
    pub(crate) fn open(x11: *mut c_void, display: Display, root: Id) -> Option<Mice> {
        assert!(!x11.is_null() && !display.is_null() && root != 0, "an open display");
        let x = Core::load(x11).ok()?;
        let input = Input::load(library(c"libXi.so.6").ok()?).ok()?;
        let (mut opcode, mut event, mut error) = (0i32, 0i32, 0i32);
        let (mut major, mut minor) = (2i32, 1i32);
        let mut bits = [0u8; MASK_BYTES];
        bits[2] |= 1 << (RAW_MOTION % 8);
        let mut mask = EventMask { device: ALL_MASTERS, length: 3, mask: bits.as_mut_ptr() };
        // SAFETY: the display is open; the names are NUL-terminated; the outputs are locals, and
        // the mask with its bytes lives through the call that copies it.
        unsafe {
            let name = c"XInputExtension".as_ptr();
            if (x.extension)(display, name, &raw mut opcode, &raw mut event, &raw mut error) == 0
                || (input.version)(display, &raw mut major, &raw mut minor) != 0
                || (input.select)(display, root, &raw mut mask, 1) != 0
            {
                return None;
            }
        }
        assert!(opcode != 0, "an extension's opcode");
        Some(Mice { x, input, display, opcode, relative: Vec::new(), rest: (0.0, 0.0), last: None })
    }

    /// The counts of `record` (an `XEvent`) when it is a raw motion of a relative device.
    pub(crate) fn counts(&mut self, record: *mut c_void) -> Option<(i64, i64)> {
        assert!(!record.is_null(), "an event");
        assert!(self.relative.len() <= DEVICES_MAX, "a bounded list");
        // SAFETY: `record` is a whole `XEvent`, whose layout a generic event's cookie shares.
        let cookie = unsafe { &mut *record.cast::<Cookie>() };
        let ours = cookie.kind == GENERIC_EVENT
            && cookie.extension == self.opcode
            && cookie.event_kind == RAW_MOTION;
        if !ours {
            return None;
        }
        // SAFETY: the display is open and the cookie the event's own; the data it fills is
        // freed below.
        if unsafe { (self.x.get)(self.display, record) } == 0 {
            return None;
        }
        // SAFETY: `XGetEventData` filled `data` with an `XIRawEvent`, whose mask has
        // `mask_length` bytes and whose raw values are one per bit set.
        let (time, source, moved) = unsafe {
            let raw = &*cookie.data;
            let length = usize::try_from(raw.mask_length).unwrap_or(0).min(CLASSES_MAX / 8);
            let moved = if raw.mask.is_null() || raw.raw_values.is_null() {
                (0.0, 0.0)
            } else {
                axes(std::slice::from_raw_parts(raw.mask, length), |at| *raw.raw_values.add(at))
            };
            (raw.time, raw.source, moved)
        };
        // SAFETY: the data was given by the `XGetEventData` above.
        unsafe { (self.x.free)(self.display, record) };
        let stamp = (time, source, moved.0.to_bits(), moved.1.to_bits());
        if !fresh(&mut self.last, stamp) || !self.is_relative(source) {
            return None;
        }
        let whole = whole(&mut self.rest, moved);
        (whole != (0, 0)).then_some(whole)
    }

    /// Whether device `source`'s first two axes are relative, asked of the server once.
    fn is_relative(&mut self, source: i32) -> bool {
        if let Some((_, relative)) = self.relative.iter().find(|(id, _)| *id == source) {
            return *relative;
        }
        let relative = self.ask_relative(source);
        if self.relative.len() < DEVICES_MAX {
            self.relative.push((source, relative));
        }
        assert!(self.relative.len() <= DEVICES_MAX, "a bounded list");
        assert!(!self.display.is_null(), "an open display");
        relative
    }

    fn ask_relative(&self, source: i32) -> bool {
        assert!(!self.display.is_null(), "an open display");
        let mut count = 0i32;
        assert!(self.opcode != 0, "XInput is there");
        // SAFETY: the display is open; the devices are read within their count and each one's
        // classes within theirs, then freed once.
        unsafe {
            let devices = (self.input.devices)(self.display, ALL_DEVICES, &raw mut count);
            if devices.is_null() {
                return false;
            }
            let count = usize::try_from(count).unwrap_or(0).min(DEVICES_MAX);
            let relative = std::slice::from_raw_parts(devices, count)
                .iter()
                .filter(|d| d.device == source && !d.classes.is_null())
                .any(|d| {
                    let classes = usize::try_from(d.class_count).unwrap_or(0).min(CLASSES_MAX);
                    std::slice::from_raw_parts(d.classes, classes).iter().any(|class| {
                        let class = *class;
                        !class.is_null()
                            && (*class).class == VALUATOR_CLASS
                            && (*class).number == 0
                            && (*class).mode == MODE_RELATIVE
                    })
                });
            (self.input.free_devices)(devices);
            relative
        }
    }
}

/// Whether `stamp` is a motion not yet taken. While this client holds the pointer's grab, the
/// server sends each raw motion twice (once to the grab, once to the root's selection), one
/// right after the other with the same time and values.
fn fresh(last: &mut Option<Stamp>, stamp: Stamp) -> bool {
    let found = *last != Some(stamp);
    *last = found.then_some(stamp);
    assert!(found == last.is_some(), "a second copy is forgotten with its first");
    assert!(!found || *last == Some(stamp), "the one just taken");
    found
}

/// The first two axes' values of a raw event: `values` holds one for each bit set in `mask`, in
/// the axes' order.
fn axes(mask: &[u8], value: impl Fn(usize) -> f64) -> (f64, f64) {
    let set = |axis: usize| mask.get(axis / 8).is_some_and(|byte| byte & (1 << (axis % 8)) != 0);
    let x = if set(0) { value(0) } else { 0.0 };
    let y = if set(1) { value(usize::from(set(0))) } else { 0.0 };
    assert!(mask.len() <= CLASSES_MAX / 8, "a few axes");
    assert!(!mask.is_empty() || (x == 0.0 && y == 0.0), "nothing without a mask");
    (x, y)
}

/// The whole counts in `moved` and what was left over before, the fraction kept in `rest`.
fn whole(rest: &mut (f64, f64), moved: (f64, f64)) -> (i64, i64) {
    assert!(rest.0.abs() < 1.0 && rest.1.abs() < 1.0, "only fractions kept");
    let take = |rest: &mut f64, moved: f64| {
        let sum = *rest + if moved.is_finite() { moved.clamp(-1.0e6, 1.0e6) } else { 0.0 };
        let whole = sum.trunc();
        *rest = sum - whole;
        #[allow(clippy::cast_possible_truncation, reason = "clamped above")]
        let count = whole as i64;
        count
    };
    let found = (take(&mut rest.0, moved.0), take(&mut rest.1, moved.1));
    assert!(rest.0.abs() < 1.0 && rest.1.abs() < 1.0, "fractions are left");
    found
}

#[cfg(test)]
mod tests {
    use super::{axes, fresh, whole};

    /// A motion that comes twice running is taken once; the same again later is new.
    #[test]
    fn a_motion_sent_twice_is_taken_once() {
        let mut last = None;
        let one = (10, 4, 1.0f64.to_bits(), 0);
        let taken: Vec<bool> =
            [one, one, one, one, (11, 4, one.2, 0)].map(|s| fresh(&mut last, s)).to_vec();
        assert_eq!(taken, [true, false, true, false, true]);
    }

    /// A raw event's values are one a bit set: both axes, one alone, and none.
    #[test]
    fn raw_values_are_read_by_their_axes() {
        let values = [3.0, -5.0];
        assert_eq!(axes(&[0b11], |at| values[at]), (3.0, -5.0));
        assert_eq!(axes(&[0b10], |at| values[at]), (0.0, 3.0), "y alone comes first");
        assert_eq!(axes(&[0b01], |at| values[at]), (3.0, 0.0));
        assert_eq!(axes(&[0b100], |at| values[at]), (0.0, 0.0), "a wheel's axis");
        assert_eq!(axes(&[], |_| unreachable!()), (0.0, 0.0));
    }

    /// Fractions of a count add up to whole ones, each way.
    #[test]
    fn fractions_of_counts_are_kept() {
        let mut rest = (0.0, 0.0);
        assert_eq!(whole(&mut rest, (0.6, -0.6)), (0, 0));
        assert_eq!(whole(&mut rest, (0.6, -0.6)), (1, -1));
        // 0.2 and -0.2 were left: not a number adds nothing.
        assert_eq!(whole(&mut rest, (f64::NAN, 2.0)), (0, 1));
    }
}
