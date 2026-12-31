//! Driver store, devices, registry and files of the real Windows.

use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::time::Duration;
use std::{fs, io, mem, process, ptr, thread};

use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
    CM_LOCATE_DEVNODE_NORMAL, CM_Locate_DevNodeW, CM_REENUMERATE_SYNCHRONOUS,
    CM_Reenumerate_DevNode, CR_SUCCESS, DICD_GENERATE_ID, DIF_REGISTERDEVICE, DIGCF_ALLCLASSES,
    DIGCF_PRESENT, DiInstallDriverW, DiUninstallDevice, DiUninstallDriverW, GUID_DEVCLASS_SYSTEM,
    HDEVINFO, INSTALLFLAG_FORCE, SP_DEVINFO_DATA, SPDRP_HARDWAREID, SetupDiCallClassInstaller,
    SetupDiCreateDeviceInfoList, SetupDiCreateDeviceInfoW, SetupDiDestroyDeviceInfoList,
    SetupDiEnumDeviceInfo, SetupDiGetClassDevsW, SetupDiGetDeviceInstanceIdW,
    SetupDiGetDevicePropertyW, SetupDiGetDeviceRegistryPropertyW, SetupDiOpenDeviceInfoW,
    SetupDiSetDeviceRegistryPropertyW, UpdateDriverForPlugAndPlayDevicesW,
};
use windows_sys::Win32::Devices::Properties::{
    DEVPKEY_Device_DriverInfPath, DEVPKEY_Device_DriverProvider, DEVPKEY_Device_DriverVersion,
    DEVPKEY_Device_ProblemCode,
};
use windows_sys::Win32::Foundation::{
    DEVPROPKEY, ERROR_FILE_NOT_FOUND, ERROR_NO_MORE_ITEMS, ERROR_NO_SUCH_DEVINST, ERROR_SUCCESS,
    INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::System::Com::CoTaskMemFree;
use windows_sys::Win32::System::Registry::{
    HKEY_LOCAL_MACHINE, REG_SZ, RRF_RT_REG_SZ, RegDeleteTreeW, RegGetValueW, RegSetKeyValueW,
};
use windows_sys::Win32::System::SystemInformation::IMAGE_FILE_MACHINE_AMD64;
use windows_sys::Win32::System::Threading::{GetCurrentProcess, IsWow64Process2};
use windows_sys::Win32::UI::Shell::{
    FOLDERID_ProgramData, FOLDERID_ProgramFiles, FOLDERID_Windows, IsUserAnAdmin,
    SHGetKnownFolderPath,
};
use windows_sys::core::{BOOL, GUID, PWSTR};

use crate::bundle::{self, Bundle};
use crate::inf;
use crate::setup::{Controller, Package, Result, SetupError, State, System};

const CONTROLLER_ID: &str = r"USB\VID_054C&PID_0268";
const BUS_ID: &str = r"Nefarius\ViGEmBus\Gen1";
/// Only administrators can write here, so the record can be trusted.
const STATE_KEY: &str = r"SOFTWARE\ds3-app\Setup";
const STATE_VALUE: &str = "State";
/// Windows 10 1903, the first one that installs filters like igfilter by itself.
const MIN_BUILD: u32 = 18362;

pub struct Windows {
    windows: PathBuf,
    program_files: PathBuf,
    config: PathBuf,
}

impl Windows {
    pub fn new() -> Result<Self> {
        // Not from environment variables: a user can change those for a
        // program that runs as administrator.
        Ok(Self {
            windows: known_folder(&FOLDERID_Windows)?,
            program_files: known_folder(&FOLDERID_ProgramFiles)?,
            config: known_folder(&FOLDERID_ProgramData)?
                .join("DsHidMini")
                .join("DsHidMini.json"),
        })
    }

    fn store_inf(&self, name: &str) -> PathBuf {
        self.windows.join("INF").join(name)
    }
}

pub fn is_admin() -> bool {
    // SAFETY: no arguments.
    unsafe { IsUserAnAdmin() != 0 }
}

/// Refuses Windows versions the bundled drivers cannot work on.
pub fn check_windows() -> Result {
    let (mut process, mut native) = (0, 0);
    // SAFETY: both pointers are valid for writes.
    let known = unsafe { IsWow64Process2(GetCurrentProcess(), &mut process, &mut native) } != 0;
    let build = read_registry(
        r"SOFTWARE\Microsoft\Windows NT\CurrentVersion",
        "CurrentBuildNumber",
    )?
    .and_then(|text| text.parse::<u32>().ok())
    .unwrap_or(0);
    if !known || native != IMAGE_FILE_MACHINE_AMD64 || build < MIN_BUILD {
        return Err(SetupError::Refused(
            "Нужна Windows 10 версии 1903 или новее, 64-разрядная (x64). Ничего не изменено."
                .into(),
        ));
    }
    Ok(())
}

impl System for Windows {
    fn packages(&self) -> Result<Vec<Package>> {
        let folder = self.windows.join("INF");
        let error = |e| failure("Не удалось прочитать список драйверов", e);
        let mut packages = Vec::new();
        for entry in fs::read_dir(folder).map_err(error)? {
            let entry = entry.map_err(error)?;
            let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
            if !(name.starts_with("oem") && name.ends_with(".inf")) {
                continue;
            }
            let data = fs::read(entry.path()).map_err(error)?;
            if let Some(info) = inf::parse(&data) {
                packages.push(Package {
                    inf: name,
                    catalog: info.catalog,
                    version: info.version,
                    sha256: bundle::sha256(&data),
                });
            }
        }
        Ok(packages)
    }

    fn controllers(&self) -> Result<Vec<Controller>> {
        let mut found = Vec::new();
        DeviceList::present()?.each(|list, device| {
            let id = list.instance_id(device)?;
            // Also skips `...&MI_00`-like children, which have a longer id.
            let ours = id
                .get(..CONTROLLER_ID.len())
                .is_some_and(|start| start.eq_ignore_ascii_case(CONTROLLER_ID))
                && id[CONTROLLER_ID.len()..].starts_with('\\');
            if ours {
                found.push(Controller {
                    inf: list.text(device, &DEVPKEY_Device_DriverInfPath),
                    provider: list.text(device, &DEVPKEY_Device_DriverProvider),
                    version: list.text(device, &DEVPKEY_Device_DriverVersion),
                    problem: list.number(device, &DEVPKEY_Device_ProblemCode),
                    id,
                });
            }
            Ok(())
        })?;
        Ok(found)
    }

    fn has_bus(&self) -> Result<bool> {
        let mut found = false;
        DeviceList::present()?.each(|list, device| {
            found |= list
                .hardware_ids(device)
                .iter()
                .any(|id| id.eq_ignore_ascii_case(BUS_ID));
            Ok(())
        })?;
        Ok(found)
    }

    fn install(&mut self, bundle: &Bundle) -> Result<bool> {
        let action = format!("Не удалось установить {}", bundle.name);
        let folder = Unpacked::new(&self.program_files, bundle).map_err(|e| failure(&action, e))?;
        let inf = wide_path(&folder.0.join(bundle.inf));
        let mut reboot = 0;
        // SAFETY: `inf` is null-terminated, `reboot` is valid for writes.
        let ok = unsafe { DiInstallDriverW(ptr::null_mut(), inf.as_ptr(), 0, &mut reboot) };
        check(ok, &action)?;
        Ok(reboot != 0)
    }

    fn uninstall(&mut self, inf: &str) -> Result<bool> {
        let path = wide_path(&self.store_inf(inf));
        let mut reboot = 0;
        // SAFETY: `path` is null-terminated, `reboot` is valid for writes.
        let ok = unsafe { DiUninstallDriverW(ptr::null_mut(), path.as_ptr(), 0, &mut reboot) };
        check(ok, &format!("Не удалось удалить драйвер {inf}"))?;
        Ok(reboot != 0)
    }

    fn bind_controllers(&mut self, inf: &str) -> Result<bool> {
        let id = wide(CONTROLLER_ID);
        let path = wide_path(&self.store_inf(inf));
        let mut reboot = 0;
        // SAFETY: both strings are null-terminated, `reboot` is valid for writes.
        let ok = unsafe {
            UpdateDriverForPlugAndPlayDevicesW(
                ptr::null_mut(),
                id.as_ptr(),
                path.as_ptr(),
                INSTALLFLAG_FORCE,
                &mut reboot,
            )
        };
        if ok == 0 && last_error_is(ERROR_NO_SUCH_DEVINST) {
            // Unplugged meanwhile. Windows picks the driver on the next connection.
            return Ok(false);
        }
        check(ok, "Не удалось переключить драйвер геймпада")?;
        Ok(reboot != 0)
    }

    fn create_bus(&mut self) -> Result<String> {
        const ACTION: &str = "Не удалось создать устройство ViGEmBus";
        let list = DeviceList::empty(&GUID_DEVCLASS_SYSTEM)?;
        let mut device = device_info();
        let name = wide("System");
        // A list of strings ends with an empty one.
        let ids: Vec<u16> = wide(BUS_ID).into_iter().chain([0]).collect();
        // SAFETY: the list is open, the strings are null-terminated and the
        // property size is the size of `ids` in bytes.
        unsafe {
            check(
                SetupDiCreateDeviceInfoW(
                    list.0,
                    name.as_ptr(),
                    &GUID_DEVCLASS_SYSTEM,
                    ptr::null(),
                    ptr::null_mut(),
                    DICD_GENERATE_ID,
                    &mut device,
                ),
                ACTION,
            )?;
            check(
                SetupDiSetDeviceRegistryPropertyW(
                    list.0,
                    &mut device,
                    SPDRP_HARDWAREID,
                    ids.as_ptr().cast(),
                    mem::size_of_val(ids.as_slice()) as u32,
                ),
                ACTION,
            )?;
            let id = list.instance_id(&device)?;
            check(
                SetupDiCallClassInstaller(DIF_REGISTERDEVICE, list.0, &device),
                ACTION,
            )?;
            Ok(id)
        }
    }

    fn remove_bus(&mut self, id: &str) -> Result<bool> {
        let list = DeviceList::empty(ptr::null())?;
        let id = wide(id);
        let mut device = device_info();
        let mut reboot = 0;
        // SAFETY: the list is open, `id` is null-terminated, the other
        // pointers are valid for writes.
        unsafe {
            if SetupDiOpenDeviceInfoW(list.0, id.as_ptr(), ptr::null_mut(), 0, &mut device) == 0 {
                if last_error_is(ERROR_NO_SUCH_DEVINST) {
                    return Ok(false);
                }
                return Err(last_failure("Не удалось найти устройство ViGEmBus"));
            }
            check(
                DiUninstallDevice(ptr::null_mut(), list.0, &device, 0, &mut reboot),
                "Не удалось удалить устройство ViGEmBus",
            )?;
        }
        Ok(reboot != 0)
    }

    fn rescan(&mut self) -> Result {
        let mut root = 0;
        // SAFETY: `root` is valid for writes, a null id means the root device.
        let result = unsafe {
            match CM_Locate_DevNodeW(&mut root, ptr::null(), CM_LOCATE_DEVNODE_NORMAL) {
                CR_SUCCESS => CM_Reenumerate_DevNode(root, CM_REENUMERATE_SYNCHRONOUS),
                error => error,
            }
        };
        if result == CR_SUCCESS {
            Ok(())
        } else {
            Err(failure(
                "Не удалось обновить список устройств",
                io::Error::other(format!("CONFIGRET {result}")),
            ))
        }
    }

    fn pause(&mut self, time: Duration) {
        thread::sleep(time);
    }

    fn read_config(&self) -> Result<Option<String>> {
        match fs::read_to_string(&self.config) {
            Ok(text) => Ok(Some(text)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(failure("Не удалось прочитать DsHidMini.json", error)),
        }
    }

    fn write_config(&mut self, text: &str) -> Result {
        let write = || {
            if let Some(folder) = self.config.parent() {
                fs::create_dir_all(folder)?;
            }
            fs::write(&self.config, text)
        };
        write().map_err(|e| failure("Не удалось записать DsHidMini.json", e))
    }

    fn remove_config(&mut self) -> Result {
        fs::remove_file(&self.config)
            .map_err(|e| failure("Не удалось удалить DsHidMini.json", e))?;
        if let Some(folder) = self.config.parent() {
            // Fails if something else is there, and then it must stay.
            let _ = fs::remove_dir(folder);
        }
        Ok(())
    }

    fn load_state(&self) -> Result<Option<State>> {
        read_registry(STATE_KEY, STATE_VALUE)?
            .map(|text| serde_json::from_str(&text))
            .transpose()
            .map_err(|e| failure("Запись об установке повреждена", e.into()))
    }

    fn save_state(&mut self, state: &State) -> Result {
        let text = serde_json::to_string(state).expect("the state is plain data");
        let (key, value, text) = (wide(STATE_KEY), wide(STATE_VALUE), wide(&text));
        // SAFETY: the strings are null-terminated, the size is in bytes.
        let code = unsafe {
            RegSetKeyValueW(
                HKEY_LOCAL_MACHINE,
                key.as_ptr(),
                value.as_ptr(),
                REG_SZ,
                text.as_ptr().cast(),
                mem::size_of_val(text.as_slice()) as u32,
            )
        };
        registry_result(code, "Не удалось записать сведения об установке")
    }

    fn clear_state(&mut self) -> Result {
        let key = wide(STATE_KEY);
        // SAFETY: `key` is null-terminated.
        let code = unsafe { RegDeleteTreeW(HKEY_LOCAL_MACHINE, key.as_ptr()) };
        if code == ERROR_FILE_NOT_FOUND {
            return Ok(());
        }
        registry_result(code, "Не удалось удалить сведения об установке")
    }
}

/// Bundle files in a folder only administrators can change. Removed on drop.
struct Unpacked(PathBuf);

impl Unpacked {
    fn new(parent: &Path, bundle: &Bundle) -> io::Result<Self> {
        let folder = parent.join(format!("ds3-app-setup-{}", process::id()));
        fs::create_dir(&folder)?;
        let unpacked = Self(folder);
        for file in bundle.files {
            let path = unpacked.0.join(file.path);
            if let Some(folder) = path.parent() {
                fs::create_dir_all(folder)?;
            }
            fs::write(path, file.data)?;
        }
        Ok(unpacked)
    }
}

impl Drop for Unpacked {
    fn drop(&mut self) {
        // Leftovers are harmless, and there is nobody to report them to.
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct DeviceList(HDEVINFO);

impl Drop for DeviceList {
    fn drop(&mut self) {
        // SAFETY: the list is open and owned by this value.
        unsafe { SetupDiDestroyDeviceInfoList(self.0) };
    }
}

impl DeviceList {
    fn new(raw: HDEVINFO) -> Result<Self> {
        if raw == INVALID_HANDLE_VALUE as HDEVINFO {
            Err(last_failure("Не удалось получить список устройств"))
        } else {
            Ok(Self(raw))
        }
    }

    fn present() -> Result<Self> {
        // SAFETY: all pointers may be null with these flags.
        Self::new(unsafe {
            SetupDiGetClassDevsW(
                ptr::null(),
                ptr::null(),
                ptr::null_mut(),
                DIGCF_ALLCLASSES | DIGCF_PRESENT,
            )
        })
    }

    fn empty(class: *const GUID) -> Result<Self> {
        // SAFETY: `class` is null or points to a constant.
        Self::new(unsafe { SetupDiCreateDeviceInfoList(class, ptr::null_mut()) })
    }

    fn each(&self, mut visit: impl FnMut(&Self, &SP_DEVINFO_DATA) -> Result) -> Result {
        for index in 0.. {
            let mut device = device_info();
            // SAFETY: the list is open, `device` has its size set.
            if unsafe { SetupDiEnumDeviceInfo(self.0, index, &mut device) } == 0 {
                if last_error_is(ERROR_NO_MORE_ITEMS) {
                    break;
                }
                return Err(last_failure("Не удалось прочитать список устройств"));
            }
            visit(self, &device)?;
        }
        Ok(())
    }

    fn instance_id(&self, device: &SP_DEVINFO_DATA) -> Result<String> {
        // MAX_DEVICE_ID_LEN is 200.
        let mut buffer = [0u16; 256];
        // SAFETY: the buffer length is passed in characters.
        let ok = unsafe {
            SetupDiGetDeviceInstanceIdW(
                self.0,
                device,
                buffer.as_mut_ptr(),
                buffer.len() as u32,
                ptr::null_mut(),
            )
        };
        check(ok, "Не удалось прочитать имя устройства")?;
        Ok(from_wide(&buffer))
    }

    /// Reads a property. A missing one leaves the buffer zeroed.
    fn property<const N: usize>(&self, device: &SP_DEVINFO_DATA, key: &DEVPROPKEY) -> [u16; N] {
        let mut buffer = [0u16; N];
        let mut kind = 0;
        // SAFETY: the buffer length is passed in bytes.
        unsafe {
            SetupDiGetDevicePropertyW(
                self.0,
                device,
                key,
                &mut kind,
                buffer.as_mut_ptr().cast(),
                (N * 2) as u32,
                ptr::null_mut(),
                0,
            )
        };
        buffer
    }

    fn text(&self, device: &SP_DEVINFO_DATA, key: &DEVPROPKEY) -> String {
        from_wide(&self.property::<512>(device, key))
    }

    fn number(&self, device: &SP_DEVINFO_DATA, key: &DEVPROPKEY) -> u32 {
        let [low, high] = self.property::<2>(device, key);
        u32::from(low) | u32::from(high) << 16
    }

    fn hardware_ids(&self, device: &SP_DEVINFO_DATA) -> Vec<String> {
        let mut buffer = [0u16; 2048];
        // SAFETY: the buffer length is passed in bytes.
        let ok = unsafe {
            SetupDiGetDeviceRegistryPropertyW(
                self.0,
                device,
                SPDRP_HARDWAREID,
                ptr::null_mut(),
                buffer.as_mut_ptr().cast(),
                mem::size_of_val(&buffer) as u32,
                ptr::null_mut(),
            )
        };
        if ok == 0 {
            return Vec::new();
        }
        buffer
            .split(|unit| *unit == 0)
            .take_while(|id| !id.is_empty())
            .map(String::from_utf16_lossy)
            .collect()
    }
}

fn device_info() -> SP_DEVINFO_DATA {
    SP_DEVINFO_DATA {
        cbSize: mem::size_of::<SP_DEVINFO_DATA>() as u32,
        ..Default::default()
    }
}

fn known_folder(id: &GUID) -> Result<PathBuf> {
    let mut path: PWSTR = ptr::null_mut();
    // SAFETY: `path` is valid for writes. It must be freed even on failure.
    unsafe {
        let result = SHGetKnownFolderPath(id, 0, ptr::null_mut(), &mut path);
        let text = if result >= 0 {
            let length = (0..).take_while(|&i| *path.add(i) != 0).count();
            Some(String::from_utf16_lossy(std::slice::from_raw_parts(
                path, length,
            )))
        } else {
            None
        };
        CoTaskMemFree(path as *const c_void);
        text.map(PathBuf::from).ok_or_else(|| {
            failure(
                "Не удалось найти системную папку",
                io::Error::from_raw_os_error(result),
            )
        })
    }
}

fn read_registry(key: &str, value: &str) -> Result<Option<String>> {
    const ACTION: &str = "Не удалось прочитать реестр";
    let (key, value) = (wide(key), wide(value));
    let read = |buffer: *mut c_void, size: &mut u32| {
        // SAFETY: the strings are null-terminated, `buffer` is null or has
        // `size` bytes.
        unsafe {
            RegGetValueW(
                HKEY_LOCAL_MACHINE,
                key.as_ptr(),
                value.as_ptr(),
                RRF_RT_REG_SZ,
                ptr::null_mut(),
                buffer,
                size,
            )
        }
    };
    let mut size = 0;
    match read(ptr::null_mut(), &mut size) {
        ERROR_FILE_NOT_FOUND => return Ok(None),
        code => registry_result(code, ACTION)?,
    }
    let mut buffer = vec![0u16; size.div_ceil(2) as usize];
    let code = read(buffer.as_mut_ptr().cast(), &mut size);
    registry_result(code, ACTION)?;
    Ok(Some(from_wide(&buffer)))
}

fn registry_result(code: u32, action: &str) -> Result {
    if code == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(failure(action, io::Error::from_raw_os_error(code as i32)))
    }
}

fn check(ok: BOOL, action: &str) -> Result {
    if ok == 0 {
        Err(last_failure(action))
    } else {
        Ok(())
    }
}

fn last_error_is(code: u32) -> bool {
    io::Error::last_os_error().raw_os_error() == Some(code as i32)
}

fn last_failure(action: &str) -> SetupError {
    failure(action, io::Error::last_os_error())
}

fn failure(action: &str, source: io::Error) -> SetupError {
    SetupError::Windows {
        action: action.to_owned(),
        source,
    }
}

pub(crate) fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn wide_path(path: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    path.as_os_str().encode_wide().chain([0]).collect()
}

fn from_wide(buffer: &[u16]) -> String {
    let text = buffer.split(|unit| *unit == 0).next().unwrap_or_default();
    String::from_utf16_lossy(text)
}
