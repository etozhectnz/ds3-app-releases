//! Whether Windows sees a controller at all, before its driver has started.

use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
    CM_GETIDLIST_FILTER_ENUMERATOR, CM_GETIDLIST_FILTER_PRESENT, CM_Get_Device_ID_ListW, CR_SUCCESS,
};
use windows_sys::core::w;

/// True while a DualShock 3 is plugged in, whatever driver it has. The driver
/// can take half a minute to start: it waits for answers some controllers
/// never give.
pub fn is_plugged_in() -> bool {
    let mut ids = [0u16; 4096];
    // SAFETY: the filter is null-terminated, the length is in characters.
    let result = unsafe {
        CM_Get_Device_ID_ListW(
            w!("USB\\VID_054C&PID_0268"),
            ids.as_mut_ptr(),
            ids.len() as u32,
            CM_GETIDLIST_FILTER_ENUMERATOR | CM_GETIDLIST_FILTER_PRESENT,
        )
    };
    result == CR_SUCCESS && ids[0] != 0
}
