//! The microphones that Windows has, and which of them is the usual one.

use std::ffi::c_void;

use ra_desktop::system::Microphone;
use wasapi::{Device, DeviceEnumerator, Direction, WasapiError};
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Media::Audio::{ERole, eCommunications, eConsole, eMultimedia};
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};
use windows_core::{GUID, HRESULT, HSTRING, IUnknown, PCWSTR, interface};

/// What Windows' own sound settings choose the usual device with. No documentation has it; the programs
/// that switch between devices use it, and it is the same from Windows 7 on. Only `set_default` is called:
/// those before it stand here for its place among them.
#[interface("f8679f50-850a-41cf-9c72-430f290290c8")]
unsafe trait IPolicyConfig: IUnknown {
    unsafe fn mix_format(&self, id: PCWSTR, format: *mut *mut c_void) -> HRESULT;
    unsafe fn device_format(&self, id: PCWSTR, usual: i32, format: *mut *mut c_void) -> HRESULT;
    unsafe fn reset_format(&self, id: PCWSTR) -> HRESULT;
    unsafe fn set_format(&self, id: PCWSTR, one: *mut c_void, other: *mut c_void) -> HRESULT;
    unsafe fn period(&self, id: PCWSTR, usual: i32, one: *mut i64, least: *mut i64) -> HRESULT;
    unsafe fn set_period(&self, id: PCWSTR, period: *mut i64) -> HRESULT;
    unsafe fn share_mode(&self, id: PCWSTR, mode: *mut c_void) -> HRESULT;
    unsafe fn set_share_mode(&self, id: PCWSTR, mode: *mut c_void) -> HRESULT;
    unsafe fn value(&self, id: PCWSTR, key: *const PROPERTYKEY, is: *mut PROPVARIANT) -> HRESULT;
    unsafe fn set_value(
        &self,
        id: PCWSTR,
        key: *const PROPERTYKEY,
        to: *mut PROPVARIANT,
    ) -> HRESULT;
    unsafe fn set_default(&self, id: PCWSTR, role: ERole) -> HRESULT;
}

/// Who gives it.
const POLICY: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);

/// Those that are plugged in and switched on; none when Windows does not say.
pub fn all() -> Vec<Microphone> {
    listed().unwrap_or_default()
}

fn listed() -> Result<Vec<Microphone>, WasapiError> {
    let _ = wasapi::initialize_mta();
    let devices = DeviceEnumerator::new()?;
    let usual = devices.get_default_device(Direction::Capture);
    let usual = usual.and_then(|device| device.get_id()).unwrap_or_default();
    let all = devices.get_device_collection(Direction::Capture)?;
    let microphone = |device: Device| -> Result<Microphone, WasapiError> {
        let id = device.get_id()?;
        Ok(Microphone {
            in_use: id == usual,
            name: device.get_friendlyname()?,
            id,
        })
    };
    (0..all.get_nbr_devices()?)
        .map(|at| all.get_device_at_index(at).and_then(microphone))
        .collect()
}

/// Makes one the usual one for everything, as the sound settings do.
pub fn choose(id: &str) -> Result<(), String> {
    let _ = wasapi::initialize_mta();
    let id = HSTRING::from(id);
    // SAFETY: the interface is declared above as Windows has it, and `id` lives through the calls.
    let chosen = unsafe {
        CoCreateInstance::<_, IPolicyConfig>(&POLICY, None, CLSCTX_ALL).and_then(|policy| {
            [eConsole, eMultimedia, eCommunications]
                .into_iter()
                .try_for_each(|role| policy.set_default(PCWSTR(id.as_ptr()), role).ok())
        })
    };
    chosen.map_err(|error| error.message().to_string())
}
