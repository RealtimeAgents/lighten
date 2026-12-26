//! The displays, by the number in their device's name (`\\.\DISPLAY2` is 2), which Desktop
//! Duplication calls them by too.

use std::collections::HashMap;

use ra_protocol::{Display, Rect};
use ra_shell::overlay::Place;
use windows::Win32::Devices::Display::{
    DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME, DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
    DISPLAYCONFIG_DEVICE_INFO_HEADER, DISPLAYCONFIG_DEVICE_INFO_TYPE, DISPLAYCONFIG_MODE_INFO,
    DISPLAYCONFIG_PATH_INFO, DISPLAYCONFIG_SOURCE_DEVICE_NAME, DISPLAYCONFIG_TARGET_DEVICE_NAME,
    DisplayConfigGetDeviceInfo, GetDisplayConfigBufferSizes, QDC_ONLY_ACTIVE_PATHS,
    QueryDisplayConfig,
};
use windows::Win32::Foundation::{ERROR_SUCCESS, LPARAM, LUID, RECT};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO, MONITORINFOEXW,
};
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForMonitor, MDT_EFFECTIVE_DPI,
    SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::WindowsAndMessaging::MONITORINFOF_PRIMARY;
use windows::core::BOOL;

/// Has the system give this program real pixels on every display. It is refused where a manifest
/// said it already, which is as good.
pub fn aware() {
    // SAFETY: it takes a constant and changes this process only.
    let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
}

/// For the app's own windows.
pub fn place(id: u32) -> Option<Place> {
    let (monitor, info) = monitors().into_iter().find_map(|monitor| {
        Some((monitor, info(monitor)?)).filter(|(_, info)| number(&info.szDevice) == Some(id))
    })?;
    let (mut x, mut y) = (0, 0);
    // SAFETY: both numbers are this function's own.
    unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut x, &mut y) }.ok()?;
    Some(Place {
        whole: rect(&info.monitorInfo.rcMonitor),
        free: rect(&info.monitorInfo.rcWork),
        scale: f64::from(x) / 96.0,
    })
}

pub fn all() -> Vec<Display> {
    let called = called();
    let mut all: Vec<Display> = monitors().into_iter().filter_map(display).collect();
    for one in &mut all {
        one.name = Some(match called.get(&one.id) {
            Some(name) if called.values().filter(|other| *other == name).count() == 1 => {
                name.clone()
            }
            Some(name) => format!("{name} ({})", one.id),
            None => format!("Display {}", one.id),
        });
    }
    all
}

/// What the monitors call themselves, by the numbers of their displays; a laptop's own often says
/// nothing.
fn called() -> HashMap<u32, String> {
    let (mut paths, mut modes) = (0, 0);
    // SAFETY: it writes two numbers.
    let sizes =
        unsafe { GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut paths, &mut modes) };
    let mut on = vec![DISPLAYCONFIG_PATH_INFO::default(); paths as usize];
    let mut of = vec![DISPLAYCONFIG_MODE_INFO::default(); modes as usize];
    // SAFETY: each list is as long as the number beside it says, which it lowers to what it wrote.
    let asked = unsafe {
        let (on, of) = (on.as_mut_ptr(), of.as_mut_ptr());
        QueryDisplayConfig(QDC_ONLY_ACTIVE_PATHS, &mut paths, on, &mut modes, of, None)
    };
    // It fails while they change.
    if sizes != ERROR_SUCCESS || asked != ERROR_SUCCESS {
        return HashMap::new();
    }
    let name = |path: &DISPLAYCONFIG_PATH_INFO| {
        let (source, target) = (&path.sourceInfo, &path.targetInfo);
        let mut device = DISPLAYCONFIG_SOURCE_DEVICE_NAME {
            header: asks::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>(
                DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
                source.adapterId,
                source.id,
            ),
            ..Default::default()
        };
        let mut monitor = DISPLAYCONFIG_TARGET_DEVICE_NAME {
            header: asks::<DISPLAYCONFIG_TARGET_DEVICE_NAME>(
                DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
                target.adapterId,
                target.id,
            ),
            ..Default::default()
        };
        // SAFETY: each structure says its kind and size, and the header is the first of it.
        let told = unsafe {
            DisplayConfigGetDeviceInfo((&raw mut device).cast()) == 0
                && DisplayConfigGetDeviceInfo((&raw mut monitor).cast()) == 0
        };
        let name = String::from_utf16_lossy(&monitor.monitorFriendlyDeviceName);
        let name = name.trim_end_matches('\0').trim().to_string();
        let number = number(&device.viewGdiDeviceName)?;
        (told && !name.is_empty()).then_some((number, name))
    };
    on.iter().take(paths as usize).filter_map(name).collect()
}

/// The head of a question about a display, whose answer is a `T`.
fn asks<T>(
    what: DISPLAYCONFIG_DEVICE_INFO_TYPE,
    adapter: LUID,
    id: u32,
) -> DISPLAYCONFIG_DEVICE_INFO_HEADER {
    DISPLAYCONFIG_DEVICE_INFO_HEADER {
        r#type: what,
        size: size_of::<T>() as u32,
        adapterId: adapter,
        id,
    }
}

fn monitors() -> Vec<HMONITOR> {
    unsafe extern "system" fn found(monitor: HMONITOR, _: HDC, _: *mut RECT, all: LPARAM) -> BOOL {
        // SAFETY: `all` is the vector of the call below, which outlives the enumeration.
        let all = unsafe { &mut *(all.0 as *mut Vec<HMONITOR>) };
        all.push(monitor);
        true.into()
    }
    let mut monitors: Vec<HMONITOR> = Vec::new();
    // SAFETY: the callback is called before this returns, with the vector's own address.
    let _ = unsafe {
        let all = LPARAM(&raw mut monitors as isize);
        EnumDisplayMonitors(None, None, Some(found), all)
    };
    monitors
}

fn info(monitor: HMONITOR) -> Option<MONITORINFOEXW> {
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    // SAFETY: the structure says its size, and the larger one begins with the smaller.
    let known = unsafe { GetMonitorInfoW(monitor, (&raw mut info).cast::<MONITORINFO>()) };
    known.as_bool().then_some(info)
}

fn display(monitor: HMONITOR) -> Option<Display> {
    let info = info(monitor)?;
    let rect = rect(&info.monitorInfo.rcMonitor);
    Some(Display {
        id: number(&info.szDevice)?,
        origin: [rect.x, rect.y],
        size: [rect.w, rect.h],
        pixels: [rect.w as u32, rect.h as u32],
        main: info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0,
        name: None,
    })
}

/// The number at the end of a display device's name.
pub fn number(device: &[u16]) -> Option<u32> {
    let name = String::from_utf16_lossy(device);
    let name = name.trim_end_matches('\0');
    let digits = name.trim_start_matches(|c: char| !c.is_ascii_digit());
    digits.parse().ok()
}

pub fn rect(rect: &RECT) -> Rect {
    Rect {
        x: rect.left.into(),
        y: rect.top.into(),
        w: (rect.right - rect.left).into(),
        h: (rect.bottom - rect.top).into(),
    }
}
