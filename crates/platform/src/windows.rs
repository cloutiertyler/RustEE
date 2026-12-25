//! Windows: a Win32 window bound directly (`user32`, `gdi32`, `shcore`), its messages polled
//! without blocking, and frames shown with GDI's `StretchDIBits`.
//!
//! The window procedure sees only what the system sends it outside `poll` (closing, painting,
//! the cursor's shape, a change of screen scale); it shares that with the [`Window`] through a
//! `State` of cells, so neither side ever holds a mutable reference the other could alias. Input
//! is read from the posted messages in `poll` itself, before they would be dispatched.
//!
//! The process is made per-monitor DPI aware, so the window's pixels are the screen's: sizes in
//! points are pixels over the window's scale (`GetDpiForWindow` / 96), as a Mac's points are
//! pixels over its backing scale. Screen coordinates (`Window::screens`, `Window::placement`)
//! are physical pixels, rising from the bottom of the main screen as AppKit's do.
//!
//! A confined cursor is clipped (`ClipCursor`) to the frame's place on the screen and hidden,
//! so the pointer is the system's cursor held inside the frame, its edges reachable for edge
//! scrolling: what the original has from DirectInput's exclusive mouse.
//!
//! Nothing Windows does on its own may hold `poll` up, or the game would stand still with it,
//! and a LAN game on every machine: the title bar and the edges are dragged here
//! (`crate::window_drag`), and the window's menu does not open.

use crate::window_drag::{self, Grip};
use crate::windows_process::Running;
use crate::{Button, Error, Event};
use std::cell::{Cell, RefCell};
use std::ffi::c_void;

pub(crate) type Handle = *mut c_void;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Rectangle {
    pub(crate) left: i32,
    pub(crate) top: i32,
    pub(crate) right: i32,
    pub(crate) bottom: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
struct PointI {
    x: i32,
    y: i32,
}

/// `MSG`.
#[repr(C)]
struct Message {
    window: Handle,
    message: u32,
    wparam: usize,
    lparam: isize,
    time: u32,
    point: PointI,
    private: u32,
}

/// `RAWINPUTDEVICE`: a class of device whose raw input a window takes.
#[repr(C)]
struct RawInputDevice {
    usage_page: u16,
    usage: u16,
    flags: u32,
    target: Handle,
}

/// `RAWINPUTHEADER`.
#[repr(C)]
#[derive(Clone, Copy)]
struct RawInputHeader {
    kind: u32,
    size: u32,
    device: Handle,
    wparam: usize,
}

/// `RAWMOUSE`: its flags, the buttons (a union of one `ULONG` with two `USHORT`s), and the
/// motion, relative counts unless `MOUSE_MOVE_ABSOLUTE` is set.
#[repr(C)]
#[derive(Clone, Copy)]
struct RawMouse {
    flags: u16,
    padding: u16,
    buttons: u32,
    raw_buttons: u32,
    last_x: i32,
    last_y: i32,
    extra: u32,
}

/// `RAWINPUT` for a mouse.
#[repr(C)]
#[derive(Clone, Copy)]
struct RawInput {
    header: RawInputHeader,
    mouse: RawMouse,
}

const _: () = assert!(size_of::<RawInputHeader>() == 24, "RAWINPUTHEADER's size on 64 bits");
const _: () = assert!(size_of::<RawMouse>() == 24, "RAWMOUSE's size");
const _: () = assert!(size_of::<RawInputDevice>() == 16, "RAWINPUTDEVICE's size on 64 bits");
/// The records' sizes as the calls take them.
const RAW_DEVICE_BYTES: u32 = 16;
const RAW_HEADER_BYTES: u32 = 24;
const RAW_INPUT_BYTES: u32 = 48;
const _: () = assert!(size_of::<RawInput>() == RAW_INPUT_BYTES as usize, "RAWINPUT's size");

type Procedure = unsafe extern "system" fn(Handle, u32, usize, isize) -> isize;
type MonitorVisit = unsafe extern "system" fn(Handle, Handle, *mut Rectangle, isize) -> i32;

/// `WNDCLASSEXW`.
#[repr(C)]
pub(crate) struct WindowClass {
    size: u32,
    style: u32,
    procedure: Procedure,
    class_extra: i32,
    window_extra: i32,
    instance: Handle,
    icon: Handle,
    cursor: Handle,
    background: Handle,
    menu_name: *const u16,
    class_name: *const u16,
    icon_small: Handle,
}

/// `MONITORINFO`.
#[repr(C)]
#[derive(Default)]
struct MonitorInfo {
    size: u32,
    monitor: Rectangle,
    work: Rectangle,
    flags: u32,
}

/// `MONITORINFOEXW`: `MONITORINFO` and the monitor's device name, which names it to
/// `EnumDisplaySettingsW`.
#[repr(C)]
struct MonitorInfoEx {
    info: MonitorInfo,
    device: [u16; 32],
}

/// `DEVMODEW`, 220 bytes, read only for a display's mode: its fields up to the frequency, the
/// printer and position unions as bytes.
#[repr(C)]
struct DeviceMode {
    device_name: [u16; 32],
    specification_version: u16,
    driver_version: u16,
    size: u16,
    driver_extra: u16,
    fields: u32,
    position: [u8; 16],
    colour: i16,
    duplex: i16,
    y_resolution: i16,
    true_type_option: i16,
    collate: i16,
    form_name: [u16; 32],
    log_pixels: u16,
    bits_per_pixel: u32,
    pixels_width: u32,
    pixels_height: u32,
    display_flags: u32,
    display_frequency: u32,
    colour_management: [u32; 8],
}

const _: () = assert!(size_of::<DeviceMode>() == 220, "DEVMODEW's size");
const _: () = assert!(size_of::<MonitorInfoEx>() == 104, "MONITORINFOEXW's size");

/// The most display modes read from one monitor.
const DISPLAY_MODES_MAX: u32 = 1024;

/// `BITMAPINFO` with its header and no colour table.
#[repr(C)]
struct BitmapInfo {
    size: u32,
    width: i32,
    height: i32,
    planes: u16,
    bit_count: u16,
    compression: u32,
    size_image: u32,
    x_pixels_per_metre: i32,
    y_pixels_per_metre: i32,
    colours_used: u32,
    colours_important: u32,
    colours: [u32; 1],
}

/// `PAINTSTRUCT`.
#[repr(C)]
struct Paint {
    context: Handle,
    erase: i32,
    area: Rectangle,
    restore: i32,
    update: i32,
    reserved: [u8; 32],
}

#[link(name = "user32")]
unsafe extern "system" {
    fn RegisterClassExW(class: *const WindowClass) -> u16;
    #[allow(clippy::too_many_arguments, reason = "Win32's own signature")]
    fn CreateWindowExW(
        extended: u32,
        class: *const u16,
        title: *const u16,
        style: u32,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        parent: Handle,
        menu: Handle,
        instance: Handle,
        parameter: *mut c_void,
    ) -> Handle;
    fn DestroyWindow(window: Handle) -> i32;
    fn DefWindowProcW(window: Handle, message: u32, wparam: usize, lparam: isize) -> isize;
    fn PeekMessageW(
        message: *mut Message,
        window: Handle,
        first: u32,
        last: u32,
        remove: u32,
    ) -> i32;
    fn TranslateMessage(message: *const Message) -> i32;
    fn DispatchMessageW(message: *const Message) -> isize;
    fn ShowWindow(window: Handle, command: i32) -> i32;
    fn IsWindowVisible(window: Handle) -> i32;
    fn GetDC(window: Handle) -> Handle;
    fn GetClientRect(window: Handle, rectangle: *mut Rectangle) -> i32;
    fn GetWindowRect(window: Handle, rectangle: *mut Rectangle) -> i32;
    fn ClientToScreen(window: Handle, point: *mut PointI) -> i32;
    fn ScreenToClient(window: Handle, point: *mut PointI) -> i32;
    #[allow(clippy::too_many_arguments, reason = "Win32's own signature")]
    fn SetWindowPos(
        window: Handle,
        after: Handle,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        flags: u32,
    ) -> i32;
    fn GetWindowLongPtrW(window: Handle, index: i32) -> isize;
    fn SetWindowLongPtrW(window: Handle, index: i32, value: isize) -> isize;
    fn AdjustWindowRectExForDpi(
        rectangle: *mut Rectangle,
        style: u32,
        menu: i32,
        extended: u32,
        dpi: u32,
    ) -> i32;
    fn GetDpiForWindow(window: Handle) -> u32;
    fn SetProcessDpiAwarenessContext(context: isize) -> i32;
    fn GetForegroundWindow() -> Handle;
    fn ClipCursor(rectangle: *const Rectangle) -> i32;
    fn GetCursorPos(point: *mut PointI) -> i32;
    fn SetCursorPos(x: i32, y: i32) -> i32;
    fn SetCursor(cursor: Handle) -> Handle;
    fn LoadCursorW(instance: Handle, name: *const u16) -> Handle;
    fn SetCapture(window: Handle) -> Handle;
    fn GetCapture() -> Handle;
    fn SetForegroundWindow(window: Handle) -> i32;
    fn SendMessageW(window: Handle, message: u32, wparam: usize, lparam: isize) -> isize;
    fn PostMessageW(window: Handle, message: u32, wparam: usize, lparam: isize) -> i32;
    fn IsIconic(window: Handle) -> i32;
    fn IsZoomed(window: Handle) -> i32;
    fn ReleaseCapture() -> i32;
    fn BeginPaint(window: Handle, paint: *mut Paint) -> Handle;
    fn EndPaint(window: Handle, paint: *const Paint) -> i32;
    fn MonitorFromWindow(window: Handle, flags: u32) -> Handle;
    fn GetMonitorInfoW(monitor: Handle, info: *mut MonitorInfo) -> i32;
    fn EnumDisplaySettingsW(device: *const u16, mode: u32, found: *mut DeviceMode) -> i32;
    fn EnumDisplayMonitors(
        context: Handle,
        clip: *const Rectangle,
        visit: MonitorVisit,
        data: isize,
    ) -> i32;
    fn GetSystemMetrics(index: i32) -> i32;
    fn GetKeyState(key: i32) -> i16;
    fn RegisterRawInputDevices(devices: *const RawInputDevice, count: u32, size: u32) -> i32;
    fn GetRawInputData(
        input: isize,
        command: u32,
        data: *mut c_void,
        size: *mut u32,
        header_size: u32,
    ) -> u32;
}

#[link(name = "gdi32")]
unsafe extern "system" {
    #[allow(clippy::too_many_arguments, reason = "GDI's own signature")]
    fn StretchDIBits(
        context: Handle,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        source_x: i32,
        source_y: i32,
        source_width: i32,
        source_height: i32,
        bits: *const c_void,
        info: *const BitmapInfo,
        usage: u32,
        operation: u32,
    ) -> i32;
    fn SetStretchBltMode(context: Handle, mode: i32) -> i32;
    fn PatBlt(context: Handle, x: i32, y: i32, width: i32, height: i32, operation: u32) -> i32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetModuleHandleW(name: *const u16) -> Handle;
    fn GetLastError() -> u32;
}

#[link(name = "advapi32")]
unsafe extern "system" {
    #[allow(clippy::too_many_arguments, reason = "Win32's own signature")]
    fn RegGetValueW(
        key: isize,
        subkey: *const u16,
        value: *const u16,
        flags: u32,
        kind: *mut u32,
        data: *mut c_void,
        size: *mut u32,
    ) -> i32;
    fn RegOpenKeyExW(
        key: isize,
        subkey: *const u16,
        options: u32,
        access: u32,
        opened: *mut isize,
    ) -> i32;
    #[allow(clippy::too_many_arguments, reason = "Win32's own signature")]
    fn RegEnumValueW(
        key: isize,
        index: u32,
        name: *mut u16,
        name_units: *mut u32,
        reserved: *mut u32,
        kind: *mut u32,
        data: *mut u8,
        data_size: *mut u32,
    ) -> i32;
    fn RegCloseKey(key: isize) -> i32;
}

#[link(name = "shcore")]
unsafe extern "system" {
    fn GetDpiForMonitor(monitor: Handle, kind: u32, x: *mut u32, y: *mut u32) -> i32;
}

const _: () = assert!(size_of::<usize>() == 8, "GetWindowLongPtrW is a function on 64 bits");

const WM_INPUT: u32 = 0x00FF;
/// `RID_INPUT`, `RIM_TYPEMOUSE` and `MOUSE_MOVE_ABSOLUTE`.
const RID_INPUT: u32 = 0x1000_0003;
const RIM_TYPEMOUSE: u32 = 0;
const MOUSE_MOVE_ABSOLUTE: u16 = 1;
/// The generic desktop page's mouse (`HID_USAGE_PAGE_GENERIC`, `HID_USAGE_GENERIC_MOUSE`).
const USAGE_PAGE_GENERIC: u16 = 1;
const USAGE_MOUSE: u16 = 2;
const WM_PAINT: u32 = 0x000F;
const WM_CLOSE: u32 = 0x0010;
const WM_ERASEBKGND: u32 = 0x0014;
const WM_SETCURSOR: u32 = 0x0020;
const WM_NCHITTEST: u32 = 0x0084;
const WM_NCLBUTTONDOWN: u32 = 0x00A1;
const WM_NCLBUTTONUP: u32 = 0x00A2;
const WM_NCLBUTTONDBLCLK: u32 = 0x00A3;
const WM_NCRBUTTONDOWN: u32 = 0x00A4;
const WM_NCRBUTTONUP: u32 = 0x00A5;
/// `HTSYSMENU`: the title bar's icon, whose press opens the window's menu.
const HTSYSMENU: usize = 3;
const WM_KEYDOWN: u32 = 0x0100;
const WM_KEYUP: u32 = 0x0101;
const WM_CHAR: u32 = 0x0102;
const WM_DEADCHAR: u32 = 0x0103;
const WM_SYSKEYDOWN: u32 = 0x0104;
const WM_SYSKEYUP: u32 = 0x0105;
const WM_SYSCHAR: u32 = 0x0106;
const WM_SYSDEADCHAR: u32 = 0x0107;
const WM_SYSCOMMAND: u32 = 0x0112;
const WM_MOUSEMOVE: u32 = 0x0200;
const WM_LBUTTONDOWN: u32 = 0x0201;
const WM_LBUTTONUP: u32 = 0x0202;
const WM_RBUTTONDOWN: u32 = 0x0204;
const WM_RBUTTONUP: u32 = 0x0205;
const WM_MBUTTONDOWN: u32 = 0x0207;
const WM_MBUTTONUP: u32 = 0x0208;
const WM_MOUSEWHEEL: u32 = 0x020A;
const WM_DPICHANGED: u32 = 0x02E0;
/// The system commands that wait for the person inside Windows, stalling the game:
/// `SC_KEYMENU` (Alt alone, for the window's menu), `SC_MOUSEMENU`, and `SC_SIZE` and `SC_MOVE`
/// by the arrow keys (the taskbar's menu); and `SC_SCREENSAVE`, which a game lets wait.
const STALLING_COMMANDS: [usize; 5] = [0xF100, 0xF090, 0xF000, 0xF010, 0xF140];
const HTCLIENT: isize = 1;
const GWL_STYLE: i32 = -16;
const GWLP_USERDATA: i32 = -21;
/// `CS_OWNDC`: the window keeps one device context, which GDI and OpenGL both draw through.
const CS_OWNDC: u32 = 0x20;
/// `WS_OVERLAPPEDWINDOW`, and `WS_POPUP` for full screen.
const STYLE: u32 = 0x00CF_0000;
const POPUP: u32 = 0x8000_0000;
const VISIBLE: u32 = 0x1000_0000;
const SW_HIDE: i32 = 0;
const SW_SHOW: i32 = 5;
const SWP_NOZORDER: u32 = 0x4;
const SWP_NOACTIVATE: u32 = 0x10;
const SWP_FRAMECHANGED: u32 = 0x20;
const PM_REMOVE: u32 = 1;
const IDC_ARROW: usize = 32512;
const DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2: isize = -4;
const MONITOR_DEFAULTTONULL: u32 = 0;
const MONITOR_DEFAULTTONEAREST: u32 = 2;
const MONITORINFOF_PRIMARY: u32 = 1;
const SM_CYSCREEN: i32 = 1;
const MDT_EFFECTIVE_DPI: u32 = 0;
const ERROR_CLASS_ALREADY_EXISTS: u32 = 1410;
/// `COLORONCOLOR`: stretched pixels are dropped or repeated, never blended (nearest pixel).
const COLORONCOLOR: i32 = 3;
const SRCCOPY: u32 = 0x00CC_0020;
const BLACKNESS: u32 = 0x0000_0042;
const DIB_RGB_COLORS: u32 = 0;
const VK_RETURN: u16 = 0x0D;
const VK_CONTROL: i32 = 0x11;
const VK_MENU: i32 = 0x12;
const VK_LMENU: i32 = 0xA4;
const VK_RMENU: i32 = 0xA5;
const VK_F4: u16 = 0x73;
/// The screen scale Windows calls 100%.
const DPI_BASE: f64 = 96.0;
/// The mouse wheel's notch (`WHEEL_DELTA`): one line.
const WHEEL_DELTA: f64 = 120.0;
/// Messages polled per call at most, a bound on the loop.
const MESSAGES_MAX: u32 = 4096;
/// Screens listed at most.
const SCREENS_MAX: usize = 64;

/// What the window procedure and the [`Window`] share: cells only, read and set in turn on the
/// one thread that owns the window.
#[derive(Debug, Default)]
struct State {
    /// The window's close box was pressed (it is hidden, and `poll` reports it once).
    closed: Cell<bool>,
    /// Whether the system's arrow is hidden over the window's content.
    cursor_hidden: Cell<bool>,
    /// The last frame shown with GDI, repainted when the system asks, and its size.
    frame: RefCell<Vec<u32>>,
    frame_size: Cell<(u32, u32)>,
}

/// The NUL-terminated UTF-16 of `text`, its own NULs left out.
pub(crate) fn wide(text: &str) -> Vec<u16> {
    let mut units: Vec<u16> = text.encode_utf16().filter(|u| *u != 0).collect();
    units.push(0);
    assert_eq!(units.last(), Some(&0), "NUL-terminated");
    assert!(units[..units.len() - 1].iter().all(|u| *u != 0), "one NUL, at the end");
    units
}

/// The window class's name, the same for the game's window and a hidden one for OpenGL.
fn class_name() -> Vec<u16> {
    let name = wide("EmpireEarthPort");
    assert!(name.len() > 1, "a name");
    assert_eq!(name.last(), Some(&0), "NUL-terminated");
    name
}

/// Registers the window class once in the process (a second registration finds it there).
fn register() -> Result<Handle, Error> {
    // SAFETY: a null name asks for the executable's own module, which lives as long as the
    // process.
    let instance = unsafe { GetModuleHandleW(std::ptr::null()) };
    let name = class_name();
    // SAFETY: `IDC_ARROW` is one of the system's cursors, named by its number.
    let arrow = unsafe { LoadCursorW(std::ptr::null_mut(), IDC_ARROW as *const u16) };
    let class = WindowClass {
        size: u32::try_from(size_of::<WindowClass>()).expect("a small structure"),
        style: CS_OWNDC,
        procedure,
        class_extra: 0,
        window_extra: 0,
        instance,
        icon: std::ptr::null_mut(),
        cursor: arrow,
        background: std::ptr::null_mut(),
        menu_name: std::ptr::null(),
        class_name: name.as_ptr(),
        icon_small: std::ptr::null_mut(),
    };
    // SAFETY: `class` is a filled `WNDCLASSEXW` whose strings outlive the call (the system
    // copies the name).
    let atom = unsafe { RegisterClassExW(&raw const class) };
    // SAFETY: reading the thread's last error has no preconditions.
    if atom == 0 && unsafe { GetLastError() } != ERROR_CLASS_ALREADY_EXISTS {
        return Err(Error::System);
    }
    assert!(!instance.is_null(), "the executable's module");
    assert!(class.size >= 48, "the structure's real size");
    Ok(instance)
}

/// A window of the class, `style`, with a content area of `width × height` pixels, not shown.
/// Its device context is its own (`CS_OWNDC`) for its whole life.
pub(crate) fn create(title: &str, style: u32, width: u32, height: u32) -> Result<Handle, Error> {
    assert!(width > 0 && height > 0, "a content area");
    let instance = register()?;
    let (name, title) = (class_name(), wide(title));
    let mut area = Rectangle { left: 0, top: 0, right: to_i32(width), bottom: to_i32(height) };
    // SAFETY: `area` is a live rectangle the call adjusts in place.
    unsafe { AdjustWindowRectExForDpi(&raw mut area, style, 0, 0, 96) };
    // CW_USEDEFAULT places the window where the system would.
    let default = i32::MIN;
    // SAFETY: the class is registered and the strings are NUL-terminated and outlive the call;
    // no parent, menu or creation parameter.
    let window = unsafe {
        CreateWindowExW(
            0,
            name.as_ptr(),
            title.as_ptr(),
            style,
            default,
            default,
            area.right - area.left,
            area.bottom - area.top,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            instance,
            std::ptr::null_mut(),
        )
    };
    if window.is_null() {
        return Err(Error::System);
    }
    assert!(style & VISIBLE == 0, "shown only when asked");
    Ok(window)
}

/// The window's own device context, kept for its life (`CS_OWNDC`).
pub(crate) fn device_context(window: Handle) -> Result<Handle, Error> {
    assert!(!window.is_null(), "a window");
    // SAFETY: `window` is a live window of a `CS_OWNDC` class, whose context is never released.
    let context = unsafe { GetDC(window) };
    if context.is_null() {
        return Err(Error::System);
    }
    assert!(!context.is_null(), "a context");
    Ok(context)
}

/// Destroys a window made by [`create`].
pub(crate) fn destroy(window: Handle) {
    assert!(!window.is_null(), "a window");
    // SAFETY: the window was made on this thread and is destroyed once; its user data, if any,
    // was cleared first so the procedure no longer reads it.
    let destroyed = unsafe { DestroyWindow(window) };
    assert!(destroyed == 0 || destroyed == 1, "Win32's BOOL");
}

/// The window procedure: closing hides the window and is reported by `poll`; painting shows
/// the last GDI frame again; the arrow is hidden over the content when asked; Alt alone opens
/// no menu; a new screen scale takes the size the system suggests.
unsafe extern "system" fn procedure(
    window: Handle,
    message: u32,
    wparam: usize,
    lparam: isize,
) -> isize {
    assert!(!window.is_null(), "a message is for a window");
    // SAFETY: the user data is null or the `State` the `Window` put there, which it clears
    // before freeing; only shared references to it are ever made.
    let state = unsafe { GetWindowLongPtrW(window, GWLP_USERDATA) } as *const State;
    // SAFETY: as above: null, or a live `State`.
    if let Some(state) = unsafe { state.as_ref() } {
        match message {
            WM_CLOSE => {
                state.closed.set(true);
                // SAFETY: `window` is the live window this procedure was called for.
                unsafe { ShowWindow(window, SW_HIDE) };
                return 0;
            }
            WM_SETCURSOR if lparam & 0xFFFF == HTCLIENT && state.cursor_hidden.get() => {
                // SAFETY: a null cursor hides the arrow over this window.
                unsafe { SetCursor(std::ptr::null_mut()) };
                return 1;
            }
            WM_ERASEBKGND => return 1,
            WM_PAINT => {
                repaint(window, state);
                return 0;
            }
            WM_SYSCOMMAND if STALLING_COMMANDS.contains(&(wparam & 0xFFF0)) => return 0,
            WM_DPICHANGED => {
                suggested(window, lparam);
                return 0;
            }
            _ => {}
        }
    }
    // SAFETY: every other message is the system's default handling's.
    unsafe { DefWindowProcW(window, message, wparam, lparam) }
}

/// Answers `WM_PAINT`: the last GDI frame drawn again, if there is one.
fn repaint(window: Handle, state: &State) {
    assert!(!window.is_null(), "a window to paint");
    let mut paint = Paint {
        context: std::ptr::null_mut(),
        erase: 0,
        area: Rectangle::default(),
        restore: 0,
        update: 0,
        reserved: [0; 32],
    };
    // SAFETY: `window` is live and `paint` receives the paint's context.
    let context = unsafe { BeginPaint(window, &raw mut paint) };
    let size = state.frame_size.get();
    if !context.is_null() && size.0 > 0 && size.1 > 0 {
        let frame = state.frame.borrow();
        if frame.len() as u64 == u64::from(size.0) * u64::from(size.1) {
            blit(window, context, &frame, size);
        }
    }
    // SAFETY: pairs the `BeginPaint` above.
    unsafe { EndPaint(window, &raw const paint) };
    assert!(paint.reserved.len() == 32, "the structure's size");
}

/// Takes the window rectangle the system suggests for a new screen scale (`WM_DPICHANGED`).
fn suggested(window: Handle, lparam: isize) {
    // SAFETY: for `WM_DPICHANGED`, `lparam` points at the suggested window rectangle.
    let Some(area) = (unsafe { (lparam as *const Rectangle).as_ref() }) else { return };
    let (width, height) = (area.right - area.left, area.bottom - area.top);
    assert!(width >= 0 && height >= 0, "a rectangle");
    // SAFETY: `window` is live; the rectangle is the system's own suggestion.
    unsafe { SetWindowPos(window, std::ptr::null_mut(), area.left, area.top, width, height, 0x14) };
    assert!(!window.is_null(), "a window");
}

/// The client area's size in pixels.
fn client_size(window: Handle) -> (u32, u32) {
    let mut area = Rectangle::default();
    // SAFETY: `window` is live and `area` receives its client rectangle.
    unsafe { GetClientRect(window, &raw mut area) };
    let size = (
        u32::try_from(area.right - area.left).unwrap_or(0),
        u32::try_from(area.bottom - area.top).unwrap_or(0),
    );
    assert!(f64::from(size.0) <= crate::VIEW_SIDE_MAX * 4.0, "a screen's width");
    assert!(f64::from(size.1) <= crate::VIEW_SIDE_MAX * 4.0, "a screen's height");
    size
}

/// Draws `pixels` (a frame of `size`) into the window's client area through `context`, scaled
/// with the nearest pixel to fit with its aspect kept, the bars around it black.
fn blit(window: Handle, context: Handle, pixels: &[u32], size: (u32, u32)) {
    assert_eq!(pixels.len() as u64, u64::from(size.0) * u64::from(size.1), "a whole frame");
    let view = client_size(window);
    if view.0 == 0 || view.1 == 0 {
        return;
    }
    let fitted = crate::fit(size, (f64::from(view.0), f64::from(view.1)));
    let (x, y, width, height) = fitted.pixels(size);
    let info = BitmapInfo {
        size: 40,
        width: to_i32(size.0),
        // A negative height: the rows run down from the top, as the frame's do.
        height: -to_i32(size.1),
        planes: 1,
        bit_count: 32,
        compression: 0,
        size_image: 0,
        x_pixels_per_metre: 0,
        y_pixels_per_metre: 0,
        colours_used: 0,
        colours_important: 0,
        colours: [0],
    };
    let (vx, vy) = (to_i32(view.0), to_i32(view.1));
    let (x, y, width, height) = (to_i32(x), to_i32(y), to_i32(width), to_i32(height));
    // SAFETY: `context` is the window's; `pixels` holds `size.0 × size.1` 32-bit pixels of
    // `0x00RRGGBB`, which is a 32-bit `BI_RGB` DIB's layout (blue, green, red, unused); the bars
    // are filled black inside the client area.
    unsafe {
        SetStretchBltMode(context, COLORONCOLOR);
        StretchDIBits(
            context,
            x,
            y,
            width,
            height,
            0,
            0,
            to_i32(size.0),
            to_i32(size.1),
            pixels.as_ptr().cast(),
            &raw const info,
            DIB_RGB_COLORS,
            SRCCOPY,
        );
        PatBlt(context, 0, 0, x, vy, BLACKNESS);
        PatBlt(context, x + width, 0, vx - x - width, vy, BLACKNESS);
        PatBlt(context, x, 0, width, y, BLACKNESS);
        PatBlt(context, x, y + height, width, vy - y - height, BLACKNESS);
    }
    assert!(info.size == 40, "BITMAPINFOHEADER's size");
}

/// A size or coordinate, checked small, as Win32's `int`.
pub(crate) fn to_i32(value: u32) -> i32 {
    let converted = i32::try_from(value).expect("a size Win32 takes");
    assert!(converted >= 0, "a size");
    assert_eq!(converted.unsigned_abs(), value, "the same number");
    converted
}

/// The low and high signed 16-bit halves of a message's `lparam`: a client position.
/// A frame position in whole pixels (a confined pointer is on the frame, 8192 at most).
fn whole((x, y): (f64, f64)) -> (i32, i32) {
    #[allow(clippy::cast_possible_truncation, reason = "clamped to a frame's side")]
    let found = (x.floor().clamp(0.0, 8192.0) as i32, y.floor().clamp(0.0, 8192.0) as i32);
    assert!(found.0 >= 0 && found.1 >= 0, "on the frame");
    assert!(found.0 <= 8192 && found.1 <= 8192, "within a frame's side");
    found
}

fn position_of(lparam: isize) -> (i32, i32) {
    #[allow(clippy::cast_possible_truncation, reason = "the halves are 16-bit by definition")]
    let (x, y) = (i32::from(lparam as u16 as i16), i32::from((lparam >> 16) as u16 as i16));
    assert!(x.unsigned_abs() <= 32_768, "a 16-bit coordinate");
    assert!(y.unsigned_abs() <= 32_768, "a 16-bit coordinate");
    (x, y)
}

/// Whether a key is held now (the high bit of `GetKeyState`).
fn held(key: i32) -> bool {
    assert!((0..256).contains(&key), "a virtual key");
    // SAFETY: reading a key's state takes its code.
    let state = unsafe { GetKeyState(key) };
    state < 0
}

/// A screen rectangle (pixels, from the main screen's top-left, y down) as (x, y, width,
/// height) rising from the bottom of the main screen, as `Screen` and `placement` give them.
fn rising(area: Rectangle) -> (f64, f64, f64, f64) {
    // SAFETY: reading a metric takes its index.
    let main_height = f64::from(unsafe { GetSystemMetrics(SM_CYSCREEN) });
    let (width, height) = (f64::from(area.right - area.left), f64::from(area.bottom - area.top));
    let found = (f64::from(area.left), main_height - f64::from(area.bottom), width, height);
    assert!(found.2 >= 0.0 && found.3 >= 0.0, "a size");
    assert!(main_height >= 0.0, "a main screen");
    found
}

/// The inverse of [`rising`]: (x, y, width, height) from the main screen's bottom as a screen
/// rectangle from its top.
fn falling((x, y, width, height): (f64, f64, f64, f64)) -> Rectangle {
    // SAFETY: as in `rising`.
    let main_height = f64::from(unsafe { GetSystemMetrics(SM_CYSCREEN) });
    let whole = |v: f64| {
        #[allow(clippy::cast_possible_truncation, reason = "clamped to screens' coordinates")]
        let rounded = v.round().clamp(-1.0e7, 1.0e7) as i32;
        rounded
    };
    let top = main_height - (y + height);
    let area = Rectangle {
        left: whole(x),
        top: whole(top),
        right: whole(x + width),
        bottom: whole(top + height),
    };
    assert!(area.right >= area.left, "a width");
    assert!(area.bottom >= area.top, "a height");
    area
}

/// A monitor's whole area, its work area (without the taskbar), whether it is the main one,
/// and its scale.
fn monitor(handle: Handle) -> Option<(Rectangle, Rectangle, bool, f64)> {
    let mut info = MonitorInfo {
        size: u32::try_from(size_of::<MonitorInfo>()).expect("small"),
        ..MonitorInfo::default()
    };
    // SAFETY: `handle` is a monitor the system gave; `info` has its size set.
    if unsafe { GetMonitorInfoW(handle, &raw mut info) } == 0 {
        return None;
    }
    let (mut dpi_x, mut dpi_y) = (0u32, 0u32);
    // SAFETY: as above; the two DPIs are written into locals.
    let status =
        unsafe { GetDpiForMonitor(handle, MDT_EFFECTIVE_DPI, &raw mut dpi_x, &raw mut dpi_y) };
    let scale = if status == 0 && dpi_x > 0 { f64::from(dpi_x) / DPI_BASE } else { 1.0 };
    assert!(info.size == 40, "MONITORINFO's size");
    assert!(scale > 0.0, "a scale");
    Some((info.monitor, info.work, info.flags & MONITORINFOF_PRIMARY != 0, scale))
}

/// `EnumDisplayMonitors`' visitor: adds each monitor to the `Vec<Handle>` behind `data`.
unsafe extern "system" fn visit(
    handle: Handle,
    _context: Handle,
    _area: *mut Rectangle,
    data: isize,
) -> i32 {
    assert!(data != 0, "the enumeration's vector");
    // SAFETY: `data` is the `Vec<Handle>` `screens` passed, borrowed only for the enumeration.
    let found = unsafe { &mut *(data as *mut Vec<Handle>) };
    if found.len() < SCREENS_MAX {
        found.push(handle);
    }
    assert!(found.len() <= SCREENS_MAX, "a few screens");
    i32::from(found.len() < SCREENS_MAX)
}

/// The monitors' handles, the main one first, as [`screens`] lists them.
fn monitor_handles() -> Vec<Handle> {
    let mut handles: Vec<Handle> = Vec::new();
    // SAFETY: as in `screens`.
    unsafe {
        EnumDisplayMonitors(
            std::ptr::null_mut(),
            std::ptr::null(),
            visit,
            (&raw mut handles) as isize,
        )
    };
    let mut found: Vec<(bool, Handle)> = handles
        .iter()
        .filter_map(|h| monitor(*h).map(|(_, _, primary, _)| (primary, *h)))
        .collect();
    found.sort_by_key(|(primary, _)| !*primary);
    assert!(found.len() <= SCREENS_MAX, "a few screens");
    assert!(found.iter().skip(1).all(|(primary, _)| !primary), "the main screen first");
    found.into_iter().map(|(_, handle)| handle).collect()
}

/// Screen `index`'s display modes (`EnumDisplaySettingsW` on its device, mode by mode, as
/// DirectDraw's `EnumDisplayModes` lists them for the original), each refresh rate its own.
fn display_modes(index: u32) -> Vec<crate::DisplayMode> {
    let Some(handle) = monitor_handles().get(index as usize).copied() else {
        return Vec::new();
    };
    let mut info = MonitorInfoEx {
        info: MonitorInfo { size: 104, ..MonitorInfo::default() },
        device: [0; 32],
    };
    // SAFETY: `handle` is a monitor the system gave; `info` is a `MONITORINFOEXW` with its size,
    // which begins with the `MONITORINFO` the function takes, so the pointer may be cast.
    if unsafe { GetMonitorInfoW(handle, (&raw mut info).cast::<MonitorInfo>()) } == 0 {
        return Vec::new();
    }
    info.device[31] = 0;
    let mut found = Vec::new();
    for number in 0..DISPLAY_MODES_MAX {
        // SAFETY: plain data; every field may be zero.
        let mut mode: DeviceMode = unsafe { std::mem::zeroed() };
        mode.size = 220;
        // SAFETY: a NUL-terminated device name and a `DEVMODEW` with its size set.
        if unsafe { EnumDisplaySettingsW(info.device.as_ptr(), number, &raw mut mode) } == 0 {
            break;
        }
        found.push(crate::DisplayMode {
            width: mode.pixels_width,
            height: mode.pixels_height,
            refresh_hz: mode.display_frequency,
            bits: mode.bits_per_pixel,
        });
    }
    assert!(found.len() <= DISPLAY_MODES_MAX as usize, "a bounded list");
    assert!(info.info.size == 104, "the size kept");
    found
}

/// The screens attached, the main one first.
fn screens() -> Vec<crate::Screen> {
    let mut handles: Vec<Handle> = Vec::new();
    // SAFETY: no context and no clip enumerate every monitor; `visit` reads `handles` only
    // during the call.
    unsafe {
        EnumDisplayMonitors(
            std::ptr::null_mut(),
            std::ptr::null(),
            visit,
            (&raw mut handles) as isize,
        )
    };
    let mut found: Vec<(bool, crate::Screen)> = handles
        .iter()
        .filter_map(|h| monitor(*h))
        .map(|(whole, work, primary, scale)| {
            (primary, crate::Screen { frame: rising(whole), visible: rising(work), scale })
        })
        .collect();
    found.sort_by_key(|(primary, _)| !*primary);
    assert!(found.len() <= SCREENS_MAX, "a few screens");
    assert!(found.iter().skip(1).all(|(primary, _)| !primary), "the main screen first");
    found.into_iter().map(|(_, screen)| screen).collect()
}

/// `HKEY_LOCAL_MACHINE`, and `RRF_RT_REG_SZ`: read a string value only.
const HKEY_LOCAL_MACHINE: isize = 0x8000_0002_u32 as i32 as isize;
const RRF_RT_REG_SZ: u32 = 0x2;
/// The longest font file name read, in UTF-16 units.
const FONT_FILE_UNITS_MAX: usize = 260;

/// The TrueType file of face `face` (bold or not) as the system's font table names it, under
/// `%WINDIR%\Fonts` unless the table gives a whole path; none for a face it lacks.
pub(crate) fn font_file(face: &str, bold: bool) -> Option<String> {
    assert!(!face.is_empty() && !face.contains('\0'), "a face's name");
    let subkey = wide(FONTS_KEY);
    let value = wide(&format!("{face}{} (TrueType)", if bold { " Bold" } else { "" }));
    let mut units = [0u16; FONT_FILE_UNITS_MAX];
    let mut size = u32::try_from(size_of_val(&units)).expect("a small buffer");
    // SAFETY: the key is predefined; the names are NUL-terminated; `units` has `size` bytes of
    // room, and the call writes at most that, NUL-terminated.
    let status = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            subkey.as_ptr(),
            value.as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            units.as_mut_ptr().cast(),
            &raw mut size,
        )
    };
    if status != 0 {
        return None;
    }
    let length = units.iter().position(|u| *u == 0).unwrap_or(units.len());
    let file = String::from_utf16(&units[..length]).ok().filter(|f| !f.is_empty())?;
    let whole = file.contains(':') || file.starts_with('\\');
    let folder = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".to_owned());
    let path = if whole { file } else { format!("{folder}\\Fonts\\{file}") };
    assert!(length <= FONT_FILE_UNITS_MAX, "inside the buffer");
    assert!(!path.is_empty(), "a path");
    path.to_ascii_lowercase().ends_with(".ttf").then_some(path)
}

/// `KEY_READ`, `REG_SZ`, and `ERROR_NO_MORE_ITEMS`, which ends an enumeration.
const KEY_READ: u32 = 0x0002_0019;
const REG_SZ: u32 = 1;
const ERROR_NO_MORE_ITEMS: i32 = 259;
/// The most values of the font table looked through (a system has a few hundred).
const FONT_VALUES_MAX: u32 = 16_384;
/// The longest value name read, in UTF-16 units (the registry allows 16,383).
const FONT_NAME_UNITS_MAX: usize = 512;
/// The font table's key, under `HKEY_LOCAL_MACHINE`.
const FONTS_KEY: &str = "SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion\\Fonts";

/// The bold file of the face whose regular file is `regular`, as the system's font table names
/// them: the table is searched for the value whose file is `regular`'s (`Tahoma (TrueType)`,
/// `tahoma.ttf`), and the face's bold looked up by name (`Tahoma Bold (TrueType)`,
/// `tahomabd.ttf`). Windows names bold files by no rule (`arialbd.ttf`, `timesbd.ttf`), so the
/// table is the only way from one to the other. `regular` itself when it is already bold; none
/// for a file the table does not hold or a face with no bold.
pub(crate) fn bold_font_file(regular: &str) -> Option<String> {
    assert!(!regular.is_empty() && !regular.contains('\0'), "a file's name");
    let face = font_face_of(regular)?;
    if face.ends_with(" Bold") {
        return Some(regular.to_owned());
    }
    let bold = font_file(&face, true);
    assert!(!face.is_empty(), "a face has a name");
    assert!(bold.as_deref() != Some(regular), "a bold face is its own file");
    bold
}

/// The face (`Tahoma`, `Arial Bold`) whose TrueType file in the system's font table is `file`
/// (a whole path, compared by its file name when the table holds a bare name), or none.
fn font_face_of(file: &str) -> Option<String> {
    let name = file.rsplit(['\\', '/']).next().unwrap_or(file).to_ascii_lowercase();
    let subkey = wide(FONTS_KEY);
    let mut key: isize = 0;
    // SAFETY: the key is predefined and the subkey NUL-terminated; `key` receives the opened
    // key, closed below.
    let status =
        unsafe { RegOpenKeyExW(HKEY_LOCAL_MACHINE, subkey.as_ptr(), 0, KEY_READ, &raw mut key) };
    if status != 0 {
        return None;
    }
    let mut found = None;
    for index in 0..FONT_VALUES_MAX {
        let mut value = [0u16; FONT_NAME_UNITS_MAX];
        let mut data = [0u16; FONT_FILE_UNITS_MAX];
        let mut value_units = u32::try_from(value.len()).expect("a small buffer");
        let mut data_size = u32::try_from(size_of_val(&data)).expect("a small buffer");
        let mut kind = 0u32;
        // SAFETY: the key is open; `value` has `value_units` units of room and `data`
        // `data_size` bytes, and the call writes at most those.
        let status = unsafe {
            RegEnumValueW(
                key,
                index,
                value.as_mut_ptr(),
                &raw mut value_units,
                std::ptr::null_mut(),
                &raw mut kind,
                data.as_mut_ptr().cast(),
                &raw mut data_size,
            )
        };
        if status == ERROR_NO_MORE_ITEMS {
            break;
        }
        // A value too long for the buffers (`ERROR_MORE_DATA`) or not a string is not a face.
        if status != 0 || kind != REG_SZ {
            continue;
        }
        let units = (data_size as usize / 2).min(data.len());
        let length = data[..units].iter().position(|u| *u == 0).unwrap_or(units);
        let Ok(held) = String::from_utf16(&data[..length]) else { continue };
        let held = held.to_ascii_lowercase();
        let held_name = held.rsplit(['\\', '/']).next().unwrap_or(&held);
        if held_name != name && held != file.to_ascii_lowercase() {
            continue;
        }
        let named = (value_units as usize).min(value.len());
        let Ok(value) = String::from_utf16(&value[..named]) else { continue };
        if let Some(face) = value.strip_suffix(" (TrueType)").filter(|f| !f.is_empty()) {
            found = Some(face.to_owned());
            break;
        }
    }
    // SAFETY: the key was opened above and is closed once.
    unsafe { RegCloseKey(key) };
    assert!(found.as_ref().is_none_or(|f| !f.is_empty()), "a face has a name");
    assert!(found.as_ref().is_none_or(|f| !f.ends_with(')')), "the kind is not the name");
    found
}

/// A drag of the window in progress: what was pressed, where the pointer and the window were,
/// the window's DPI then, and the content's size, which the frame keeps until the button is up.
#[derive(Clone, Copy, Debug)]
struct Drag {
    grip: Grip,
    from: PointI,
    area: Rectangle,
    dpi: u32,
    view: (f64, f64, f64),
}

/// A Win32 window showing frames.
#[derive(Debug)]
pub struct Window {
    window: Handle,
    context: Handle,
    /// Shared with the window procedure (its user data), freed on drop.
    state: *const State,
    /// Whether [`Event::Closed`] was reported (once).
    closed_reported: bool,
    hide_asked: bool,
    confine_asked: bool,
    confined: bool,
    /// The confined pointer in frame pixels, the original's law that moves it by raw input's
    /// counts, and whether relative counts have come since it was confined (until then, as
    /// over a remote desktop that sends only absolute positions, the system's cursor leads).
    pointer: (f64, f64),
    counts: crate::mouse::Counts,
    raw: bool,
    focused: bool,
    /// Mouse buttons held, so the mouse is captured while any is.
    buttons: u8,
    /// The keys reported down and not yet up, let go with the buttons when focus is lost, and
    /// the last place of the mouse reported.
    keys: crate::held_keys::HeldKeys,
    mouse_at: (i32, i32),
    drag: Option<Drag>,
    /// The title bar's button held down (its hit code), pressed by the port: `DefWindowProcW`'s
    /// own press does not return until the mouse comes up, and a LAN game would stand with it.
    pressed: Option<usize>,
    /// The machine kept awake and the process at full speed while the window is open.
    running: Running,
    /// A high surrogate waiting for its low half (`WM_CHAR` sends UTF-16 units).
    surrogate: Option<u16>,
    /// The windowed style and place to return to from full screen.
    windowed: Option<(isize, Rectangle)>,
    /// Events to report at the next poll: the pointer's place when it is confined.
    pending: Vec<Event>,
}

impl Drop for Window {
    /// Frees the cursor and shows the arrow, then destroys the window and its shared state.
    fn drop(&mut self) {
        assert!(!self.window.is_null(), "a window to destroy");
        if self.confined {
            // SAFETY: a null rectangle frees the cursor.
            unsafe { ClipCursor(std::ptr::null()) };
            self.confined = false;
        }
        // SAFETY: clearing the user data first means the procedure, which runs during
        // `DestroyWindow`, no longer reads the state freed after it.
        unsafe { SetWindowLongPtrW(self.window, GWLP_USERDATA, 0) };
        destroy(self.window);
        // SAFETY: `state` came from `Box::into_raw` in `open` and nothing reads it now.
        drop(unsafe { Box::from_raw(self.state.cast_mut()) });
        assert!(!self.confined, "freed");
    }
}

impl Window {
    pub fn open(title: &str, width: u32, height: u32) -> Result<Window, Error> {
        // The window's pixels are the screen's. Refused when the process already chose (a
        // manifest), which is as good.
        // SAFETY: setting the process's DPI awareness takes a constant.
        unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        let window = create(title, STYLE, width, height)?;
        let context = device_context(window).inspect_err(|_| destroy(window))?;
        let state = Box::into_raw(Box::new(State::default()));
        // SAFETY: the window is live; its user data is the state, which outlives it (`drop`).
        unsafe { SetWindowLongPtrW(window, GWLP_USERDATA, state as isize) };
        let mut opened = Window {
            window,
            context,
            state,
            closed_reported: false,
            hide_asked: false,
            confine_asked: false,
            confined: false,
            pointer: (0.0, 0.0),
            counts: crate::mouse::Counts::default(),
            raw: false,
            focused: true,
            buttons: 0,
            keys: crate::held_keys::HeldKeys::default(),
            mouse_at: (0, 0),
            drag: None,
            pressed: None,
            running: Running::start(),
            surrogate: None,
            windowed: None,
            pending: Vec::new(),
        };
        // The content takes the frame's size in points, as on a Mac, where the screen has room.
        opened.resize_to((width, height));
        // The mouse's raw counts, for the confined pointer; without them it follows the cursor.
        let mouse = RawInputDevice {
            usage_page: USAGE_PAGE_GENERIC,
            usage: USAGE_MOUSE,
            flags: 0,
            target: window,
        };
        // SAFETY: one live device record, its size given; the window is live.
        unsafe { RegisterRawInputDevices(&raw const mouse, 1, RAW_DEVICE_BYTES) };
        // SAFETY: the window is live; showing it activates it.
        unsafe { ShowWindow(window, SW_SHOW) };
        assert!(!opened.window.is_null() && !opened.context.is_null(), "a window and its context");
        Ok(opened)
    }

    fn state(&self) -> &State {
        assert!(!self.state.is_null(), "a state");
        // SAFETY: `state` is the live box made in `open`, freed only on drop; only shared
        // references are made, and its fields are cells.
        let state = unsafe { &*self.state };
        assert!(state.frame_size.get().0 <= 8192, "a bounded frame");
        state
    }

    /// The window handle, for an OpenGL context on it (`crate::windows_gl`).
    pub(crate) fn handle(&self) -> (Handle, Handle) {
        assert!(!self.window.is_null(), "an open window");
        assert!(!self.context.is_null(), "its own context");
        (self.window, self.context)
    }

    /// The window's screen scale: its DPI over 96 (1 at 100%).
    fn scale(&self) -> f64 {
        // SAFETY: `window` is live.
        let dpi = unsafe { GetDpiForWindow(self.window) };
        let scale = if dpi == 0 { 1.0 } else { f64::from(dpi) / DPI_BASE };
        assert!(scale > 0.0 && scale.is_finite(), "a scale");
        assert!(scale <= 16.0, "a screen's scale");
        scale.max(1.0)
    }

    pub fn poll(&mut self, frame: (u32, u32), events: &mut Vec<Event>) {
        assert!(frame.0 > 0 && frame.1 > 0, "a frame with pixels");
        let before = events.len();
        events.append(&mut self.pending);
        let view = client_size(self.window);
        let fit = crate::fit(frame, (f64::from(view.0), f64::from(view.1)));
        let mut message = Message {
            window: std::ptr::null_mut(),
            message: 0,
            wparam: 0,
            lparam: 0,
            time: 0,
            point: PointI::default(),
            private: 0,
        };
        for _ in 0..MESSAGES_MAX {
            // SAFETY: `message` receives the next message of this thread's queue, if any.
            if unsafe { PeekMessageW(&raw mut message, std::ptr::null_mut(), 0, 0, PM_REMOVE) } == 0
            {
                break;
            }
            let ours = message.window == self.window;
            if !(ours && self.take(&message, (frame, fit), events)) {
                // SAFETY: `message` was just taken from the queue.
                unsafe {
                    TranslateMessage(&raw const message);
                    DispatchMessageW(&raw const message);
                }
            }
        }
        assert!(events.len() >= before, "events are only added");
        self.keep_dragging();
        self.keep_covering();
        self.refocus(frame, events);
        if self.state().closed.get() && !self.closed_reported {
            self.closed_reported = true;
            events.push(Event::Closed);
        }
    }

    /// Reads one of the window's input messages into `events`; false for a message that is
    /// not input, to be dispatched.
    fn take(
        &mut self,
        message: &Message,
        (frame, fit): ((u32, u32), crate::Fit),
        events: &mut Vec<Event>,
    ) -> bool {
        assert_eq!(message.window, self.window, "the window's own message");
        let before = events.len();
        let taken = match message.message {
            WM_KEYDOWN | WM_SYSKEYDOWN => self.key_down(message, events),
            WM_KEYUP | WM_SYSKEYUP => {
                let key = placed_key(key_of(message.wparam), message.lparam);
                self.keys.follow(&[Event::KeyUp(key)]);
                events.push(Event::KeyUp(key));
                true
            }
            WM_NCLBUTTONDOWN | WM_NCLBUTTONDBLCLK
                if window_drag::title_command(message.wparam, false).is_some() =>
            {
                self.press_button(message.wparam);
                true
            }
            WM_NCLBUTTONDOWN => self.press_border(message.wparam),
            WM_LBUTTONUP | WM_NCLBUTTONUP if self.pressed.is_some() => {
                self.release_button();
                true
            }
            WM_MOUSEMOVE if self.pressed.is_some() => true,
            WM_NCRBUTTONDOWN | WM_NCRBUTTONUP => true,
            WM_MOUSEMOVE if self.drag.is_some() => true,
            WM_LBUTTONUP if self.drag.is_some() => {
                self.keep_dragging();
                self.end_drag();
                true
            }
            WM_CHAR => {
                self.character(message.wparam, events);
                true
            }
            WM_SYSCHAR | WM_DEADCHAR | WM_SYSDEADCHAR => true,
            WM_MOUSEWHEEL => {
                wheel(message.wparam, events);
                true
            }
            WM_INPUT => {
                self.raw_input(message.lparam, frame, events);
                // Dispatched still: the system's own handling frees the input's buffer.
                false
            }
            WM_MOUSEMOVE if self.confined && self.raw => true,
            WM_MOUSEMOVE..=WM_MBUTTONUP => {
                let at = if self.confined && self.raw {
                    whole(self.pointer)
                } else {
                    self.frame_position(position_of(message.lparam), frame, fit)
                };
                if self.confined && !self.raw {
                    self.pointer = (f64::from(at.0), f64::from(at.1));
                }
                self.mouse_at = at;
                self.mouse(message.message, at, events)
            }
            _ => false,
        };
        assert!(events.len() >= before, "events are only added");
        taken
    }

    /// A key going down: Alt-F4 is the system's (it closes the window), Alt-Return and
    /// Control-Alt with one of the port's shortcut keys are [`Event::Shortcut`]s (as Command is
    /// on a Mac), and every other key is the game's, typing a character through `WM_CHAR`.
    fn key_down(&mut self, message: &Message, events: &mut Vec<Event>) -> bool {
        assert!(message.window == self.window, "a message for this window");
        let key = placed_key(key_of(message.wparam), message.lparam);
        // AltGr is the right Alt with a Control that Windows makes up: it types a character
        // (`@` is AltGr-Q on a German keyboard), and is no shortcut's Control-Alt.
        let types = held(VK_RMENU) && !held(VK_LMENU);
        let modifiers = (held(VK_MENU), held(VK_CONTROL) && !types);
        let Some(event) = key_event(key, message.lparam, modifiers) else {
            return false;
        };
        events.push(event);
        if matches!(event, Event::KeyDown(_)) {
            self.keys.follow(&[event]);
        }
        if message.message == WM_KEYDOWN && !matches!(event, Event::Shortcut(_)) {
            // SAFETY: the message came from the queue; translating posts its character.
            unsafe { TranslateMessage(&raw const *message) };
        }
        assert!(!events.is_empty(), "a key reported");
        true
    }

    /// A UTF-16 unit typed (`WM_CHAR`) as `Text`, pairing surrogates; control characters and
    /// the private-use area type nothing.
    fn character(&mut self, wparam: usize, events: &mut Vec<Event>) {
        let unit = u16::try_from(wparam & 0xFFFF).expect("masked");
        let before = events.len();
        events.extend(typed_unit(&mut self.surrogate, unit).map(Event::Text));
        assert!(events.len() - before <= 1, "one character at most");
        assert!(self.surrogate.is_none() || events.len() == before, "a half types nothing");
    }

    /// A mouse message as a move or a button, holding the mouse captured while a button is
    /// down so that a drag ending outside the window still ends.
    fn mouse(&mut self, message: u32, (x, y): (i32, i32), events: &mut Vec<Event>) -> bool {
        assert!(self.buttons < 8, "three buttons");
        let (button, down) = match message {
            WM_MOUSEMOVE => {
                events.push(Event::MouseMoved { x, y });
                return true;
            }
            WM_LBUTTONDOWN => (Button::Left, true),
            WM_LBUTTONUP => (Button::Left, false),
            WM_RBUTTONDOWN => (Button::Right, true),
            WM_RBUTTONUP => (Button::Right, false),
            WM_MBUTTONDOWN => (Button::Middle, true),
            WM_MBUTTONUP => (Button::Middle, false),
            _ => return false,
        };
        let bit = match button {
            Button::Left => 1,
            Button::Right => 2,
            Button::Middle => 4,
        };
        if down {
            self.buttons |= bit;
            // SAFETY: the window is live; it takes the mouse until released.
            unsafe { SetCapture(self.window) };
            events.push(Event::MouseDown { button, x, y });
        } else {
            self.buttons &= !bit;
            if self.buttons == 0 {
                // SAFETY: releasing the capture takes nothing.
                unsafe { ReleaseCapture() };
            }
            events.push(Event::MouseUp { button, x, y });
        }
        assert!(self.buttons < 8, "three buttons");
        true
    }

    /// Raw input's relative counts, while confined, moving the pointer by the original's law
    /// (`crate::mouse`); absolute positions and other devices are left to the cursor.
    fn raw_input(&mut self, handle: isize, frame: (u32, u32), events: &mut Vec<Event>) {
        if !self.confined {
            return;
        }
        let mut input = RawInput {
            header: RawInputHeader {
                kind: u32::MAX,
                size: 0,
                device: std::ptr::null_mut(),
                wparam: 0,
            },
            mouse: RawMouse {
                flags: 0,
                padding: 0,
                buttons: 0,
                raw_buttons: 0,
                last_x: 0,
                last_y: 0,
                extra: 0,
            },
        };
        let mut size = RAW_INPUT_BYTES;
        let header = RAW_HEADER_BYTES;
        // SAFETY: `input` has room for `size` bytes, which the call never writes past (a larger
        // record fails instead); `handle` is the message's own.
        let read = unsafe {
            GetRawInputData(handle, RID_INPUT, (&raw mut input).cast(), &raw mut size, header)
        };
        if read == u32::MAX || read < header || input.header.kind != RIM_TYPEMOUSE {
            return;
        }
        let mouse = input.mouse;
        if mouse.flags & MOUSE_MOVE_ABSOLUTE != 0 || (mouse.last_x, mouse.last_y) == (0, 0) {
            return;
        }
        self.raw = true;
        let counts = (i64::from(mouse.last_x), i64::from(mouse.last_y));
        self.pointer = self.counts.report(self.pointer, counts, frame);
        let (x, y) = whole(self.pointer);
        self.mouse_at = (x, y);
        events.push(Event::MouseMoved { x, y });
        assert!(x >= 0 && y >= 0, "on the frame");
        assert!(read <= RAW_INPUT_BYTES, "read into the record");
    }

    /// Holds the confined pointer where it is while the grab scroll's button is down
    /// (`RTSMouse`'s `+0xa4`), the counts still coming ([`Window::take_counts`]).
    pub fn set_pointer_frozen(&mut self, frozen: bool) {
        assert!(!self.window.is_null(), "an open window");
        self.counts.set_frozen(frozen);
        assert!(!frozen || self.confine_asked || !self.confined, "frozen only while confined");
    }

    /// Puts the confined pointer in the middle of the frame, and the system's cursor with it (which
    /// the pointer follows until raw input comes), reported at the next poll.
    pub fn centre_pointer(&mut self, frame: (u32, u32)) {
        assert!(self.confined, "only a confined pointer is the game's to move");
        self.pointer = (f64::from(frame.0 / 2), f64::from(frame.1 / 2));
        self.warp_to_pointer(frame);
        let (x, y) = whole(self.pointer);
        self.pending.push(Event::MouseMoved { x, y });
        assert!(x >= 0 && y >= 0, "on the frame");
    }

    /// Raw input's counts since the last call while confined, which the grab scroll moves the
    /// camera by (`EEUIEGrabScroll::ProcessEvent` 005c8f00); none while none has come (a remote
    /// desktop sends positions only).
    pub fn take_counts(&mut self) -> Option<(i64, i64)> {
        assert!(!self.window.is_null(), "an open window");
        let counts = if self.confined && self.raw { self.counts.take() } else { None };
        assert!(counts.is_none() || self.confined, "counts only while confined");
        assert!(!self.confined || self.confine_asked, "confined only when asked");
        counts
    }

    /// The sensitivity the confined pointer's law applies (`crate::mouse`).
    pub fn set_pointer_speed(&mut self, sensitivity: f32) {
        assert!(!self.window.is_null(), "an open window");
        self.counts.set_sensitivity(sensitivity);
        assert!(!self.confined || self.confine_asked, "confined only when asked");
    }

    /// A client position (pixels) as a frame position; held inside the frame when confined.
    fn frame_position(&self, at: (i32, i32), frame: (u32, u32), fit: crate::Fit) -> (i32, i32) {
        let mut found = fit.to_frame((f64::from(at.0), f64::from(at.1)));
        if self.confined {
            found = crate::glide(found, (0.0, 0.0), 1.0, frame);
        }
        #[allow(clippy::cast_possible_truncation, reason = "clamped")]
        let whole = |v: f64| v.floor().clamp(-1.0e6, 1.0e6) as i32;
        let position = (whole(found.0), whole(found.1));
        assert!(!self.confined || position.0 >= 0, "a confined pointer is on the frame");
        assert!(position.0.unsigned_abs() <= 1_000_000, "clamped");
        position
    }

    /// Reports a change of focus, releasing a confined cursor on losing it, and keeps a
    /// confined cursor clipped (the system drops the clip on some changes of its own).
    fn refocus(&mut self, frame: (u32, u32), events: &mut Vec<Event>) {
        // SAFETY: asking for the foreground window takes nothing.
        let foreground = unsafe { GetForegroundWindow() };
        let focused = foreground == self.window && !self.state().closed.get();
        if focused != self.focused {
            self.focused = focused;
            if !focused {
                // What comes up over another window is never reported here: Alt-Tab would leave
                // Alt held, and every hot key with it.
                self.keys.let_go(events);
                events.extend(let_go(&mut self.buttons, self.mouse_at));
                // SAFETY: releasing the capture takes nothing.
                unsafe { ReleaseCapture() };
                self.end_drag();
                self.pressed = None;
            }
            events.push(Event::Focus(focused));
            if focused {
                let modifiers = [crate::KEY_SHIFT, crate::KEY_CONTROL, crate::KEY_ALT];
                let down = modifiers.map(|key| (key, held(i32::from(key))));
                self.keys.take_up(&down, events);
            }
            if !focused && self.confined {
                self.release(frame);
            }
        }
        if self.confined {
            self.clip(frame);
        }
        assert!(!self.confined || self.focused, "confined only with focus");
        assert!(self.focused == focused, "the state follows the system");
    }

    pub fn is_fullscreen(&self) -> bool {
        assert!(!self.window.is_null(), "an open window");
        let full = self.windowed.is_some();
        assert!(self.windowed.is_none_or(|(style, _)| style != 0), "a windowed style kept");
        full
    }

    /// The content area in screen pixels, (x, y, width, height) from the main screen's
    /// bottom-left.
    pub fn content_rect(&self) -> (f64, f64, f64, f64) {
        assert!(!self.window.is_null(), "an open window");
        let mut origin = PointI::default();
        // SAFETY: the window is live; `origin` is converted in place.
        unsafe { ClientToScreen(self.window, &raw mut origin) };
        let size = client_size(self.window);
        let area = Rectangle {
            left: origin.x,
            top: origin.y,
            right: origin.x + to_i32(size.0),
            bottom: origin.y + to_i32(size.1),
        };
        let found = rising(area);
        assert!(found.2 >= 0.0 && found.3 >= 0.0, "a size");
        found
    }

    /// The window's outer rectangle for a content `area`, at its current scale.
    fn outer(&self, mut area: Rectangle) -> Rectangle {
        // SAFETY: reading the window's style.
        let style = unsafe { GetWindowLongPtrW(self.window, GWL_STYLE) };
        // SAFETY: the window is live.
        let dpi = unsafe { GetDpiForWindow(self.window) }.max(96);
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "bits")]
        let style = style as u32;
        // SAFETY: `area` is adjusted in place.
        unsafe { AdjustWindowRectExForDpi(&raw mut area, style, 0, 0, dpi) };
        assert!(area.right >= area.left && area.bottom >= area.top, "a rectangle");
        assert!(dpi >= 96, "a DPI");
        area
    }

    /// Moves and sizes the window to an outer rectangle.
    fn set_outer(&mut self, area: Rectangle, flags: u32) {
        let (width, height) = (area.right - area.left, area.bottom - area.top);
        assert!(width >= 0 && height >= 0, "a rectangle");
        // SAFETY: the window is live.
        unsafe {
            SetWindowPos(
                self.window,
                std::ptr::null_mut(),
                area.left,
                area.top,
                width,
                height,
                flags | SWP_NOZORDER | SWP_NOACTIVATE,
            )
        };
        assert!(!self.window.is_null(), "an open window");
    }

    pub fn place(&mut self, placement: (f64, f64, f64, f64)) {
        assert!(placement.2 >= 1.0 && placement.3 >= 1.0, "a content area with room");
        // Twice, because a screen of another scale rescales a window brought to it
        // (`WM_DPICHANGED`): the second time the window is there and keeps the size given.
        for _ in 0..2 {
            let outer = self.outer(falling(placement));
            self.set_outer(outer, 0);
        }
        assert!(!self.window.is_null(), "an open window");
    }

    /// The left button pressed on the window's border: the title bar or an edge starts a drag
    /// of our own, and the icon's menu stays shut. False for the title bar's buttons, which are
    /// the system's.
    fn press_border(&mut self, hit: usize) -> bool {
        let Some(grip) = window_drag::grip(hit) else { return hit == HTSYSMENU };
        let (mut from, mut area) = (PointI::default(), Rectangle::default());
        // SAFETY: the window is live; the cursor's place and the window's are written into
        // locals; the window takes the keyboard, as a press on a title bar gives it, and the
        // mouse until the button is up.
        let still = unsafe {
            GetCursorPos(&raw mut from);
            GetWindowRect(self.window, &raw mut area);
            SetForegroundWindow(self.window);
            IsZoomed(self.window) != 0
        };
        // A maximized window stays: its button or a double click restores it.
        if still || self.is_fullscreen() {
            return true;
        }
        // SAFETY: as above.
        let dpi = unsafe {
            SetCapture(self.window);
            GetDpiForWindow(self.window)
        };
        self.drag = Some(Drag { grip, from, area, dpi, view: self.view_size() });
        assert!(area.right >= area.left && area.bottom >= area.top, "a rectangle");
        assert!(self.drag.is_some(), "dragged until the button is up");
        true
    }

    /// The left button down on one of the title bar's buttons: held by the port until it comes
    /// up, the mouse captured so that it is seen wherever it does.
    fn press_button(&mut self, hit: usize) {
        assert!(window_drag::title_command(hit, false).is_some(), "a button");
        assert!(self.pressed.is_none() || self.pressed == Some(hit), "one button at a time");
        self.pressed = Some(hit);
        // SAFETY: the window is live; it takes the keyboard and, until the button is up, the
        // mouse.
        unsafe {
            SetForegroundWindow(self.window);
            SetCapture(self.window);
        }
    }

    /// The button pressed on the title bar let go: its command is asked for when the pointer is
    /// still on it, as Windows does. The command is posted, so the next poll takes it.
    fn release_button(&mut self) {
        let Some(hit) = self.pressed.take() else { return };
        let mut at = PointI::default();
        // SAFETY: the cursor's place is written into a local; releasing the capture takes
        // nothing.
        unsafe {
            GetCursorPos(&raw mut at);
            ReleaseCapture();
        }
        #[allow(clippy::cast_sign_loss, reason = "the halves of a screen position")]
        let packed = ((at.y as u32 & 0xFFFF) << 16 | (at.x as u32 & 0xFFFF)) as isize;
        // SAFETY: the window is live; asking which part of it lies at a screen point.
        let now = unsafe { SendMessageW(self.window, WM_NCHITTEST, 0, packed) };
        // SAFETY: the window is live.
        let maximized = unsafe { IsZoomed(self.window) } != 0;
        let command = window_drag::title_command(hit, maximized);
        assert!(command.is_some(), "a button was pressed");
        if usize::try_from(now).is_ok_and(|now| now == hit)
            && let Some(command) = command
        {
            // SAFETY: the window is live; a system command is posted to it.
            unsafe { PostMessageW(self.window, WM_SYSCOMMAND, command, 0) };
        }
        assert!(self.pressed.is_none(), "let go");
    }

    /// Moves or sizes the window to where its drag has come, and ends a drag whose mouse was
    /// taken away (another window's, the system's).
    fn keep_dragging(&mut self) {
        let Some(drag) = self.drag else { return };
        let (mut at, mut now) = (PointI::default(), Rectangle::default());
        // SAFETY: the window is live; both places are written into locals.
        let ours = unsafe {
            GetCursorPos(&raw mut at);
            GetWindowRect(self.window, &raw mut now);
            GetCapture() == self.window
        };
        if !ours {
            self.drag = None;
            return;
        }
        let area = (drag.area.left, drag.area.top, drag.area.right, drag.area.bottom);
        let moved = (at.x.saturating_sub(drag.from.x), at.y.saturating_sub(drag.from.y));
        let (left, top, right, bottom) = window_drag::dragged(area, drag.grip, moved);
        let placed = Rectangle { left, top, right, bottom };
        if (now.left, now.top, now.right, now.bottom) != (left, top, right, bottom) {
            self.set_outer(placed, 0);
        }
        // SAFETY: the window is live.
        let dpi = unsafe { GetDpiForWindow(self.window) };
        if dpi != drag.dpi {
            // Onto a screen of another scale, where the window took another size: the drag goes
            // on from here.
            // SAFETY: the window is live; its place is written into a local.
            unsafe { GetWindowRect(self.window, &raw mut now) };
            self.drag = Some(Drag { from: at, area: now, dpi, ..drag });
        }
        assert!(self.drag.is_some(), "still dragged");
        assert!(right >= left && bottom >= top, "a rectangle");
    }

    /// Ends a drag, if there is one, the window staying where it is.
    fn end_drag(&mut self) {
        if self.drag.take().is_some() {
            // SAFETY: releasing the capture takes nothing.
            unsafe { ReleaseCapture() };
        }
        assert!(self.drag.is_none(), "let go");
        assert!(!self.window.is_null(), "an open window");
    }

    /// Keeps a window in full screen over the whole of its screen when the screen's size, its
    /// scale or the screens themselves changed.
    fn keep_covering(&mut self) {
        if self.windowed.is_none() || self.hidden() {
            return;
        }
        let Some((whole, _)) = self.monitor() else { return };
        let mut now = Rectangle::default();
        // SAFETY: the window is live; `now` receives its rectangle.
        unsafe { GetWindowRect(self.window, &raw mut now) };
        let covers = |a: Rectangle, b: Rectangle| {
            (a.left, a.top, a.right, a.bottom) == (b.left, b.top, b.right, b.bottom)
        };
        if !covers(now, whole) {
            self.set_outer(whole, 0);
        }
        assert!(whole.right >= whole.left, "a screen's width");
        assert!(self.windowed.is_some(), "in full screen still");
    }

    /// Keeps the screen and the machine awake, or lets them sleep.
    pub fn set_awake(&mut self, awake: bool) {
        assert!(!self.window.is_null(), "an open window");
        self.running.set_awake(awake);
    }

    /// Whether the window is down in the taskbar, where nothing it shows is seen.
    pub fn hidden(&self) -> bool {
        assert!(!self.window.is_null(), "an open window");
        // SAFETY: the window is live.
        unsafe { IsIconic(self.window) != 0 }
    }

    /// Centres the window in `visible` (a screen's work area), shrunk to it if larger.
    pub fn centre_on(&mut self, visible: (f64, f64, f64, f64)) {
        assert!(visible.2 > 0.0 && visible.3 > 0.0, "a screen with room");
        let room = falling(visible);
        let mut now = Rectangle::default();
        // SAFETY: the window is live; `now` receives its rectangle.
        unsafe { GetWindowRect(self.window, &raw mut now) };
        let width = (now.right - now.left).min(room.right - room.left);
        let height = (now.bottom - now.top).min(room.bottom - room.top);
        let left = room.left + (room.right - room.left - width) / 2;
        let top = room.top + (room.bottom - room.top - height) / 2;
        let placed = Rectangle { left, top, right: left + width, bottom: top + height };
        // Twice, as in `place`: the first may rescale the window for another screen.
        self.set_outer(placed, 0);
        self.set_outer(placed, 0);
        assert!(width >= 0 && height >= 0, "a size");
    }

    pub fn display_modes(&self, index: u32) -> Vec<crate::DisplayMode> {
        assert!(!self.window.is_null(), "an open window");
        let found = display_modes(index);
        assert!(found.iter().all(|m| m.width > 0 || m.height == 0), "modes as the system gives");
        found
    }

    pub fn screens(&self) -> Vec<crate::Screen> {
        assert!(!self.window.is_null(), "an open window");
        let found = screens();
        assert!(found.len() <= SCREENS_MAX, "a few screens");
        found
    }

    /// The window's monitor: its whole area and work area, in screen pixels.
    fn monitor(&self) -> Option<(Rectangle, Rectangle)> {
        // SAFETY: the window is live; the nearest monitor always exists.
        let handle = unsafe { MonitorFromWindow(self.window, MONITOR_DEFAULTTONEAREST) };
        let (whole, work, _, _) = monitor(handle)?;
        assert!(whole.right >= whole.left, "a monitor's width");
        assert!(work.right >= work.left, "a work area's width");
        Some((whole, work))
    }

    /// Sizes the content to a frame of `frame` pixels taken as points, scaled down to fit the
    /// monitor's work area ([`crate::content_for`]), and brings it back onto the work area.
    fn resize_to(&mut self, frame: (u32, u32)) {
        assert!(frame.0 > 0 && frame.1 > 0, "a frame with pixels");
        let Some((_, work)) = self.monitor() else { return };
        let scale = self.scale();
        let room =
            (f64::from(work.right - work.left) / scale, f64::from(work.bottom - work.top) / scale);
        let (width, height) = crate::content_for(frame, room);
        #[allow(clippy::cast_possible_truncation, reason = "a screen's pixels")]
        let pixels = |v: f64| (v * scale).round().clamp(1.0, 65_536.0) as i32;
        let mut now = Rectangle::default();
        // SAFETY: the window is live; `now` receives its rectangle.
        unsafe { GetWindowRect(self.window, &raw mut now) };
        let content = Rectangle { left: 0, top: 0, right: pixels(width), bottom: pixels(height) };
        let outer = self.outer(content);
        let (outer_width, outer_height) = (outer.right - outer.left, outer.bottom - outer.top);
        let inside = now.left >= work.left
            && now.top >= work.top
            && now.left + outer_width <= work.right
            && now.top + outer_height <= work.bottom;
        let (left, top) = if inside {
            (now.left, now.top)
        } else {
            (
                work.left + (work.right - work.left - outer_width).max(0) / 2,
                work.top + (work.bottom - work.top - outer_height).max(0) / 2,
            )
        };
        let placed = Rectangle { left, top, right: left + outer_width, bottom: top + outer_height };
        self.set_outer(placed, 0);
        assert!(outer_width > 0 && outer_height > 0, "a window with room");
    }

    /// Shows a frame of a new size; a window not in full screen takes its size if asked, scaled
    /// down to fit the screen it is on.
    pub fn set_frame_size(&mut self, (old, frame): ((u32, u32), (u32, u32)), resize_window: bool) {
        assert!(frame.0 > 0 && frame.1 > 0, "a frame with pixels");
        assert!(old.0 > 0 && old.1 > 0, "the frame before had pixels");
        if self.confined && self.raw {
            // The pointer keeps its place on the picture, and the clip follows the frame.
            let (x, y) = self.pointer;
            let scaled = (
                x * f64::from(frame.0) / f64::from(old.0),
                y * f64::from(frame.1) / f64::from(old.1),
            );
            self.pointer = crate::glide(scaled, (0.0, 0.0), 1.0, frame);
            let (x, y) = whole(self.pointer);
            self.pending.push(Event::MouseMoved { x, y });
        } else if self.confined {
            // The pointer keeps its place on the picture, and the clip follows the frame.
            let mut at = PointI::default();
            // SAFETY: `at` receives the cursor's place.
            unsafe { GetCursorPos(&raw mut at) };
            // SAFETY: the window is live; `at` is converted in place.
            unsafe { ScreenToClient(self.window, &raw mut at) };
            let view = client_size(self.window);
            let fit = crate::fit(frame, (f64::from(view.0), f64::from(view.1)));
            let (x, y) = self.frame_position((at.x, at.y), frame, fit);
            self.pending.push(Event::MouseMoved { x, y });
        }
        if resize_window && !self.is_fullscreen() {
            self.resize_to(frame);
        }
        if self.confined {
            self.clip(frame);
        }
    }

    /// The content's size in points and the window's scale (its DPI over 96).
    pub fn view_size(&self) -> (f64, f64, f64) {
        // Edges being dragged scale the picture; its new size is taken once, at the end.
        if let Some(drag) = self.drag {
            return drag.view;
        }
        let scale = self.scale();
        let pixels = client_size(self.window);
        let size = (f64::from(pixels.0) / scale, f64::from(pixels.1) / scale, scale);
        assert!(size.0 >= 0.0 && size.1 >= 0.0, "a size");
        assert!(size.2 >= 1.0, "a scale");
        size
    }

    /// Switches between a framed window and a borderless one covering its monitor.
    pub fn toggle_fullscreen(&mut self) {
        assert!(!self.window.is_null(), "an open window");
        if let Some((style, area)) = self.windowed.take() {
            // SAFETY: the window is live; its old style is restored.
            unsafe { SetWindowLongPtrW(self.window, GWL_STYLE, style) };
            self.set_outer(area, SWP_FRAMECHANGED);
            // The screen it was on may be gone since.
            // SAFETY: the window is live.
            let lost = unsafe { MonitorFromWindow(self.window, MONITOR_DEFAULTTONULL) }.is_null();
            if let Some((_, work)) = self.monitor().filter(|_| lost) {
                self.centre_on(rising(work));
            }
            return;
        }
        self.end_drag();
        let Some((whole, _)) = self.monitor() else { return };
        // SAFETY: reading the window's style and rectangle.
        let style = unsafe { GetWindowLongPtrW(self.window, GWL_STYLE) };
        let mut area = Rectangle::default();
        // SAFETY: as above.
        unsafe { GetWindowRect(self.window, &raw mut area) };
        let popup = isize::try_from(POPUP | VISIBLE).expect("a 64-bit word");
        // SAFETY: the window is live; it becomes a borderless popup.
        unsafe { SetWindowLongPtrW(self.window, GWL_STYLE, popup) };
        self.set_outer(whole, SWP_FRAMECHANGED);
        self.windowed = Some((style, area));
        assert!(self.windowed.is_some(), "full screen remembers the window");
    }

    /// Hides or shows the system's arrow over the content; it stays hidden while confined.
    pub fn set_cursor_hidden(&mut self, hidden: bool) {
        assert!(!self.window.is_null(), "an open window");
        self.hide_asked = hidden;
        self.sync_cursor();
        assert!(!hidden || self.state().cursor_hidden.get(), "hidden when asked");
    }

    /// Hides or shows the arrow as asked and as confinement needs, at once if it is over the
    /// window, else when it next comes over (`WM_SETCURSOR`).
    fn sync_cursor(&mut self) {
        let hidden = self.hide_asked || self.confined;
        if hidden == self.state().cursor_hidden.get() {
            return;
        }
        self.state().cursor_hidden.set(hidden);
        // SAFETY: setting the cursor takes a handle: none hides it, the system's arrow shows it.
        unsafe {
            let arrow = LoadCursorW(std::ptr::null_mut(), IDC_ARROW as *const u16);
            SetCursor(if hidden { std::ptr::null_mut() } else { arrow });
        }
        assert_eq!(self.state().cursor_hidden.get(), hidden, "the state follows the call");
        assert!(!self.confined || hidden, "hidden while confined");
    }

    pub fn set_cursor_confined(&mut self, confine: bool, frame: (u32, u32)) {
        assert!(frame.0 > 0 && frame.1 > 0, "a frame with pixels");
        self.confine_asked = confine;
        // SAFETY: the window is live.
        let visible = unsafe { IsWindowVisible(self.window) } != 0;
        let wanted = confine && self.focused && visible;
        if wanted && !self.confined {
            self.confined = true;
            self.raw = false;
            self.counts.restart();
            self.clip(frame);
            let event = self.pointer_event(frame);
            if let Event::MouseMoved { x, y } = event {
                self.pointer = (f64::from(x), f64::from(y));
            }
            self.pending.push(event);
        } else if !wanted && self.confined {
            self.release(frame);
        }
        self.sync_cursor();
        assert_eq!(self.confined, wanted, "confined as asked, with focus");
    }

    pub fn cursor_confined(&self) -> bool {
        assert!(!self.confined || self.confine_asked, "confined only when asked");
        assert!(!self.confined || self.focused, "confined only with focus");
        self.confined
    }

    /// Clips the cursor to the frame's place on the screen.
    fn clip(&self, frame: (u32, u32)) {
        assert!(self.confined, "clipped only while confined");
        let view = client_size(self.window);
        let fit = crate::fit(frame, (f64::from(view.0), f64::from(view.1)));
        let (x, y, width, height) = fit.pixels(frame);
        let mut origin = PointI { x: to_i32(x), y: to_i32(y) };
        // SAFETY: the window is live; `origin` is converted in place.
        unsafe { ClientToScreen(self.window, &raw mut origin) };
        let area = Rectangle {
            left: origin.x,
            top: origin.y,
            right: origin.x + to_i32(width.max(1)),
            bottom: origin.y + to_i32(height.max(1)),
        };
        // SAFETY: `area` is a live rectangle the system copies.
        unsafe { ClipCursor(&raw const area) };
        assert!(area.right > area.left && area.bottom > area.top, "a place with room");
    }

    /// Frees the cursor, putting it where the pointer was, as the original puts Windows' cursor
    /// at its own (`SetCursorPos` in `FUN_0067dfc6`).
    fn release(&mut self, frame: (u32, u32)) {
        assert!(self.confined, "released once");
        // SAFETY: a null rectangle frees the cursor.
        unsafe { ClipCursor(std::ptr::null()) };
        if self.raw {
            self.warp_to_pointer(frame);
        }
        self.confined = false;
        self.sync_cursor();
        assert!(!self.confined, "free");
    }

    /// Moves the system's cursor to the middle of the pointer's frame pixel.
    fn warp_to_pointer(&self, frame: (u32, u32)) {
        assert!(frame.0 > 0 && frame.1 > 0, "a frame with pixels");
        let view = client_size(self.window);
        let fit = crate::fit(frame, (f64::from(view.0), f64::from(view.1)));
        if fit.scale <= 0.0 {
            return;
        }
        let (vx, vy) = fit.to_view((self.pointer.0 + 0.5, self.pointer.1 + 0.5));
        #[allow(clippy::cast_possible_truncation, reason = "inside the client area")]
        let mut target = PointI { x: vx as i32, y: vy as i32 };
        // SAFETY: the window is live; `target` is converted in place, then the cursor moved.
        unsafe {
            ClientToScreen(self.window, &raw mut target);
            SetCursorPos(target.x, target.y);
        }
        assert!(vx >= 0.0 && vy >= 0.0, "inside the content");
    }

    /// The cursor's place as a frame position, as a move event (held inside the frame).
    fn pointer_event(&self, frame: (u32, u32)) -> Event {
        assert!(frame.0 > 0 && frame.1 > 0, "a frame with pixels");
        let mut at = PointI::default();
        // SAFETY: `at` receives the cursor's place, then is converted in place.
        unsafe {
            GetCursorPos(&raw mut at);
            ScreenToClient(self.window, &raw mut at);
        }
        let view = client_size(self.window);
        let fit = crate::fit(frame, (f64::from(view.0), f64::from(view.1)));
        let (x, y) = self.frame_position((at.x, at.y), frame, fit);
        if fit.scale > 0.0 {
            let (vx, vy) = fit.to_view((f64::from(x) + 0.5, f64::from(y) + 0.5));
            #[allow(clippy::cast_possible_truncation, reason = "inside the client area")]
            let mut target = PointI { x: vx as i32, y: vy as i32 };
            // SAFETY: the window is live; `target` is converted in place, then the cursor
            // moved there, inside the clip.
            unsafe {
                ClientToScreen(self.window, &raw mut target);
                SetCursorPos(target.x, target.y);
            }
        }
        assert!(x >= 0 && y >= 0, "inside the frame");
        Event::MouseMoved { x, y }
    }

    pub fn visible(&self) -> (bool, (f64, f64, f64, f64)) {
        assert!(!self.window.is_null(), "an open window");
        // SAFETY: the window is live.
        let shown = unsafe { IsWindowVisible(self.window) } != 0;
        let mut area = Rectangle::default();
        // SAFETY: as above; `area` receives its rectangle.
        unsafe { GetWindowRect(self.window, &raw mut area) };
        let found = rising(area);
        assert!(found.2 >= 0.0 && found.3 >= 0.0, "a size");
        (shown, found)
    }

    pub fn present(&mut self, pixels: &[u32], width: u32, height: u32) -> Result<(), Error> {
        assert_eq!(pixels.len() as u64, u64::from(width) * u64::from(height), "the caller checked");
        blit(self.window, self.context, pixels, (width, height));
        // Kept to paint again when the system asks (uncovered, restored), without a new frame.
        let state = self.state();
        let mut kept = state.frame.borrow_mut();
        kept.clear();
        kept.extend_from_slice(pixels);
        drop(kept);
        state.frame_size.set((width, height));
        assert_eq!(state.frame.borrow().len(), pixels.len(), "the frame kept");
        Ok(())
    }
}

/// A key message's virtual key.
fn key_of(wparam: usize) -> crate::Key {
    let key = u16::try_from(wparam & 0xFF).expect("masked");
    assert!(key < 256, "a virtual key");
    assert!(usize::from(key) == wparam & 0xFF, "the low byte");
    key
}

/// The key as the port names it: the one at its place on a US keyboard, as DirectInput's scan
/// codes name keys to the original and key codes do on a Mac, so that a hot key is at the same
/// place on every layout (the letter typed comes from `WM_CHAR`, in the person's own layout).
/// The place is `lParam`'s scan code (bits 16 to 23, bit 24 for an extended key); a key with
/// none (made by a program), or at a place the game does not name, keeps its virtual key.
fn placed_key(key: crate::Key, lparam: isize) -> crate::Key {
    assert!(key < 256, "a virtual key");
    let code = u8::try_from((lparam >> 16) & 0x7F).expect("masked");
    let code = if lparam & (1 << 24) != 0 { code | 0x80 } else { code };
    let placed = crate::SCAN_CODES.iter().find(|(_, c)| *c == code).map_or(key, |(k, _)| *k);
    assert!(placed < 256, "a virtual key");
    placed
}

/// The mouse's buttons let go, as focus is lost: each one down comes up at the mouse's last
/// place `at`.
fn let_go(buttons: &mut u8, at: (i32, i32)) -> Vec<Event> {
    assert!(*buttons < 8, "three buttons");
    let named = [(1u8, Button::Left), (2, Button::Right), (4, Button::Middle)];
    let down = named.into_iter().filter(|(bit, _)| *buttons & bit != 0);
    let events = down.map(|(_, button)| Event::MouseUp { button, x: at.0, y: at.1 }).collect();
    *buttons = 0;
    assert_eq!(*buttons, 0, "no button held");
    events
}

/// A key going down (`WM_KEYDOWN`, or `WM_SYSKEYDOWN` with Alt or for F10) as the game sees it,
/// with Alt and Control as they are held: Alt-F4 is none, the system's (it closes the window);
/// Alt-Return and Control-Alt with one of the port's shortcut keys are [`Event::Shortcut`]s (as
/// Command is on a Mac); any other key is the game's, down or, with bit 30 of `lParam` set (the
/// key was already down), the system's repeat.
fn key_event(key: crate::Key, lparam: isize, (alt, control): (bool, bool)) -> Option<Event> {
    assert!(key < 256, "a virtual key");
    if alt && key == VK_F4 {
        return None;
    }
    let shortcut = (alt && key == VK_RETURN) || (alt && control && is_shortcut_key(key));
    let repeat = lparam & (1 << 30) != 0;
    let event = if shortcut {
        Event::Shortcut(key)
    } else if repeat {
        Event::KeyRepeat(key)
    } else {
        Event::KeyDown(key)
    };
    assert!(
        matches!(event, Event::Shortcut(k) | Event::KeyDown(k) | Event::KeyRepeat(k) if k == key)
    );
    assert!(!shortcut || alt, "a shortcut is held with Alt");
    Some(event)
}

/// One UTF-16 unit of `WM_CHAR` as the character it completes, if any: a high surrogate waits
/// in `surrogate` for its low half, a low half after one makes the pair's character, and a
/// lone half is dropped. Control characters (Backspace, Return, Escape: the keys' own events
/// carry them) and the private-use area type nothing.
fn typed_unit(surrogate: &mut Option<u16>, unit: u16) -> Option<char> {
    let units: [u16; 2];
    let pending = surrogate.take();
    assert!(pending.is_none_or(|p| (0xD800..=0xDBFF).contains(&p)), "a first half waits");
    let decoded = match (pending, unit) {
        (_, 0xD800..=0xDBFF) => {
            *surrogate = Some(unit);
            return None;
        }
        (Some(high), 0xDC00..=0xDFFF) => {
            units = [high, unit];
            &units[..]
        }
        (_, 0xDC00..=0xDFFF) => return None,
        _ => {
            units = [unit, 0];
            &units[..1]
        }
    };
    let c = char::decode_utf16(decoded.iter().copied()).next()?.ok()?;
    assert!(surrogate.is_none(), "a pair is complete");
    let shown = !c.is_control() && !('\u{e000}'..='\u{f8ff}').contains(&c);
    shown.then_some(c)
}

/// The keys the port's own shortcuts take with Control-Alt (`app::display::Shortcut`).
fn is_shortcut_key(key: crate::Key) -> bool {
    let keys = [
        crate::KEY_F,
        crate::KEY_L,
        crate::KEY_Q,
        crate::KEY_RIGHT_BRACKET,
        crate::KEY_PLUS,
        crate::KEY_MINUS,
        crate::KEY_ZERO,
        crate::KEY_ESCAPE,
        crate::KEY_RETURN,
    ];
    assert!(!keys.contains(&crate::KEY_SHIFT), "a modifier is no shortcut");
    assert!(!keys.contains(&crate::KEY_ALT), "a modifier is no shortcut");
    keys.contains(&key)
}

/// A wheel message as [`Event::Wheel`]: notches of 120 as lines, positive turned away from the
/// person; none for no turn.
fn wheel(wparam: usize, events: &mut Vec<Event>) {
    #[allow(clippy::cast_possible_truncation, reason = "the high word is 16-bit")]
    let delta = (wparam >> 16) as u16 as i16;
    let delta_y_thousandths = crate::wheel_thousandths(f64::from(delta) / WHEEL_DELTA);
    if delta_y_thousandths == 0 {
        return;
    }
    assert!(delta_y_thousandths.abs() <= 300_000, "a 16-bit delta in lines");
    assert!((delta_y_thousandths > 0) == (delta > 0), "the turn's way");
    events.push(Event::Wheel { delta_y_thousandths, precise: false });
}

#[cfg(test)]
mod tests {
    //! The Windows message handling that needs no window: keys as `WM_KEYDOWN` reports them,
    //! `WM_CHAR`'s UTF-16 units, the wheel's notches, the font table, and the window's
    //! rectangles between Win32's integers and the platform's points.

    use super::{key_event, let_go, placed_key, typed_unit};
    use crate::{Button, Event};

    #[link(name = "user32")]
    unsafe extern "system" {
        fn MapVirtualKeyExW(code: u32, kind: u32, layout: *const std::ffi::c_void) -> u32;
        fn GetKeyboardLayout(thread: u32) -> *const std::ffi::c_void;
    }

    /// Alt-Tab with keys and a button held: each comes up once, the button where the mouse was.
    #[test]
    fn what_is_held_is_let_go_with_the_focus() {
        let mut buttons = 5u8;
        let (left, right) = (Button::Left, Button::Middle);
        let expected = [
            Event::MouseUp { button: left, x: 7, y: 9 },
            Event::MouseUp { button: right, x: 7, y: 9 },
        ];
        assert_eq!(let_go(&mut buttons, (7, 9)), expected);
        assert_eq!(let_go(&mut buttons, (7, 9)), [], "once");
    }

    /// Keys are named by their place: on a French keyboard the key at a US keyboard's Q types
    /// `a` (`VK_A`, scan code 0x10) and is the hot keys' Q. Arrows are extended and the keypad's
    /// are not; the right Alt, the keypad's digits and a key with no scan code stay themselves.
    /// Where the layout in use is the US one, every key the game names is itself.
    #[test]
    fn keys_are_named_by_their_place() {
        let at = |scan: isize, extended: bool| scan << 16 | isize::from(extended) << 24 | 1;
        assert_eq!(placed_key(0x41, at(0x10, false)), 0x51, "AZERTY's A is at Q");
        assert_eq!(placed_key(0x5A, at(0x15, false)), 0x59, "QWERTZ's Z is at Y");
        assert_eq!(placed_key(0x26, at(0x48, true)), crate::KEY_UP, "the arrow");
        assert_eq!(placed_key(0x68, at(0x48, false)), 0x68, "the keypad's 8");
        assert_eq!(placed_key(0x0D, at(0x1C, true)), crate::KEY_RETURN, "the keypad's Enter");
        assert_eq!(placed_key(crate::KEY_ALT, at(0x38, true)), crate::KEY_ALT, "the right Alt");
        assert_eq!(placed_key(0x41, 1), 0x41, "a program's key, with no place");
        // SAFETY: the calling thread's layout, read only.
        let layout = unsafe { GetKeyboardLayout(0) };
        if layout as usize & 0xFFFF_FFFF != 0x0409_0409 {
            eprintln!("not a US keyboard; skipping the table");
            return;
        }
        for (key, code) in crate::SCAN_CODES {
            // SAFETY: plain values and the layout just read (`MAPVK_VK_TO_VSC`).
            let scan = unsafe { MapVirtualKeyExW(u32::from(*key), 0, layout) };
            assert_eq!(scan, u32::from(code & 0x7F), "key {key:#x}");
            let sent = isize::from(code & 0x7F);
            assert_eq!(placed_key(*key, at(sent, code & 0x80 != 0)), *key, "key {key:#x}");
        }
    }

    /// A key is down, then with bit 30 set repeated; Alt-Return and Control-Alt with a
    /// shortcut key are shortcuts, Alt-F4 is the system's, and Alt or Control alone with a
    /// game key leave it the game's.
    #[test]
    fn keys_go_down_repeat_and_make_shortcuts() {
        let a = 0x41;
        assert_eq!(key_event(a, 0x001E_0001, (false, false)), Some(Event::KeyDown(a)));
        assert_eq!(key_event(a, 0x401E_0001, (false, false)), Some(Event::KeyRepeat(a)));
        let enter = crate::KEY_RETURN;
        assert_eq!(key_event(enter, 0, (true, false)), Some(Event::Shortcut(enter)));
        assert_eq!(key_event(enter, 0, (false, true)), Some(Event::KeyDown(enter)));
        assert_eq!(key_event(super::VK_F4, 0, (true, false)), None, "Alt-F4 closes");
        assert_eq!(key_event(super::VK_F4, 0, (false, false)), Some(Event::KeyDown(0x73)));
        let f = crate::KEY_F;
        assert_eq!(key_event(f, 0, (true, true)), Some(Event::Shortcut(f)), "Control-Alt-F");
        assert_eq!(key_event(f, 0, (true, false)), Some(Event::KeyDown(f)), "Alt-F is the game's");
        assert_eq!(key_event(a, 0, (true, true)), Some(Event::KeyDown(a)), "no shortcut on A");
        let alt = crate::KEY_ALT;
        assert_eq!(key_event(alt, 0x2038_0001, (true, false)), Some(Event::KeyDown(alt)));
    }

    /// Plain units type their character; a surrogate pair types one character from two
    /// messages; a lone low half, a high half followed by a plain unit, and control characters
    /// and the private-use area type nothing more.
    #[test]
    fn utf16_units_type_characters() {
        let mut surrogate = None;
        assert_eq!(typed_unit(&mut surrogate, u16::from(b'a')), Some('a'));
        assert_eq!(typed_unit(&mut surrogate, 0x00E9), Some('\u{e9}'));
        assert_eq!(typed_unit(&mut surrogate, 0xD83D), None, "waits for its half");
        assert_eq!(surrogate, Some(0xD83D));
        assert_eq!(typed_unit(&mut surrogate, 0xDE00), Some('\u{1f600}'), "the pair");
        assert_eq!(surrogate, None);
        assert_eq!(typed_unit(&mut surrogate, 0xDE00), None, "a lone low half");
        assert_eq!(typed_unit(&mut surrogate, 0xD83D), None);
        assert_eq!(typed_unit(&mut surrogate, u16::from(b'b')), Some('b'), "the half dropped");
        assert_eq!(surrogate, None);
        for control in [0x08, 0x0D, 0x1B, 0x7F, 0xE000, 0xF8FF] {
            assert_eq!(typed_unit(&mut surrogate, control), None, "{control:#x}");
        }
    }

    /// `WM_MOUSEWHEEL`'s high word is a signed delta in 120ths of a notch: a notch away is a
    /// line up (+1000), toward is a line down, and a fraction of a notch is kept.
    #[test]
    fn wheel_notches_become_thousandths() {
        let turned = |delta: i16| {
            let mut events = Vec::new();
            #[allow(clippy::cast_sign_loss, reason = "the word as Windows packs it")]
            super::wheel(usize::from(delta as u16) << 16, &mut events);
            events
        };
        let wheel = |delta_y_thousandths| Event::Wheel { delta_y_thousandths, precise: false };
        assert_eq!(turned(120), [wheel(1000)]);
        assert_eq!(turned(-240), [wheel(-2000)]);
        assert_eq!(turned(30), [wheel(250)], "a high-resolution wheel's quarter notch");
        assert_eq!(turned(0), []);
    }

    /// A place measured up from the main screen's bottom (as macOS measures, the platform's
    /// convention) goes to Win32's rectangle, measured down from the top, and back unchanged.
    #[test]
    fn rectangles_round_trip() {
        let place = (100.0, 50.0, 800.0, 600.0);
        assert_eq!(super::rising(super::falling(place)), place);
        let area = super::falling(place);
        assert_eq!((area.left, area.right - area.left, area.bottom - area.top), (100, 800, 600));
    }
}
