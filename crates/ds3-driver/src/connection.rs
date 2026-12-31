//! Handles and shared memory of the driver.

use std::ffi::c_void;
use std::io;
use std::ptr;
use std::sync::atomic::{AtomicI32, Ordering, fence};
use std::time::Duration;

use ds3_core::input::REPORT_LEN;
use thiserror::Error;
use windows_sys::Win32::Foundation::{
    CloseHandle, HANDLE, WAIT_ABANDONED, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows_sys::Win32::System::Memory::{
    FILE_MAP_READ, FILE_MAP_WRITE, MEMORY_MAPPED_VIEW_ADDRESS, MapViewOfFile, OpenFileMappingW,
    UnmapViewOfFile,
};
use windows_sys::Win32::System::SystemInformation::{GetSystemInfo, SYSTEM_INFO};
use windows_sys::Win32::System::Threading::{
    EVENT_MODIFY_STATE, MUTEX_MODIFY_STATE, OpenEventW, OpenMutexW, ReleaseMutex, ResetEvent,
    SYNCHRONIZATION_SYNCHRONIZE, SetEvent, WaitForSingleObject,
};

use crate::protocol::{
    Command, MAX_MESSAGE_LEN, MAX_SLOT, SLOT_REPORT_OFFSET, SLOT_SEQUENCE_OFFSET, SLOT_SIZE,
};

/// Creating global objects needs special rights, so tests use local ones.
const NAMESPACE: &str = if cfg!(test) { "Local" } else { "Global" };
pub(crate) const MAPPING_NAME: &str = "DsHidMiniSharedMemory";
pub(crate) const MUTEX_NAME: &str = "DsHidMiniCommandMutex";
/// Set by us after writing a request.
pub(crate) const REQUEST_EVENT_NAME: &str = "DsHidMiniReadEvent";
/// Set by the driver after writing a reply.
pub(crate) const REPLY_EVENT_NAME: &str = "DsHidMiniWriteEvent";
pub(crate) const REPORT_EVENT_PREFIX: &str = "DsHidMiniHidReportEvent";

const MUTEX_TIMEOUT: Duration = Duration::from_millis(200);
/// Kept short: a waiting command holds the driver's objects open, and after a
/// quick replug the driver fails to start while they exist.
const REPLY_TIMEOUT: Duration = Duration::from_millis(200);
/// Attempts to get a consistent copy while the driver is writing.
const READ_ATTEMPTS: u32 = 1000;

#[derive(Debug, Error)]
pub enum DriverError {
    #[error("DsHidMini is not running: {0}")]
    Unavailable(io::Error),
    #[error("another program is using the driver")]
    Busy,
    #[error("the driver did not answer in time")]
    Timeout,
    #[error("the driver sent an unexpected reply")]
    UnexpectedReply,
    #[error("the driver rejected the command, status {0:#010X}")]
    Rejected(i32),
}

pub(crate) struct Handle(HANDLE);

// SAFETY: kernel handles may be used and closed from any thread.
unsafe impl Send for Handle {}
unsafe impl Sync for Handle {}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: the handle is open and owned by this value.
        unsafe { CloseHandle(self.0) };
    }
}

impl Handle {
    fn new(raw: HANDLE) -> Result<Self, DriverError> {
        if raw.is_null() {
            Err(DriverError::Unavailable(io::Error::last_os_error()))
        } else {
            Ok(Self(raw))
        }
    }

    fn open_event(name: &str) -> Result<Self, DriverError> {
        let name = object_name(name);
        // SAFETY: `name` is a valid null-terminated string.
        Self::new(unsafe {
            OpenEventW(
                SYNCHRONIZATION_SYNCHRONIZE | EVENT_MODIFY_STATE,
                0,
                name.as_ptr(),
            )
        })
    }

    fn wait(&self, timeout: Duration) -> u32 {
        let millis = timeout.as_millis().min(u128::from(u32::MAX - 1)) as u32;
        // SAFETY: the handle is open.
        unsafe { WaitForSingleObject(self.0, millis) }
    }

    pub(crate) fn wait_signaled(&self, timeout: Duration) -> io::Result<bool> {
        match self.wait(timeout) {
            WAIT_OBJECT_0 => Ok(true),
            WAIT_TIMEOUT => Ok(false),
            _ => Err(io::Error::last_os_error()),
        }
    }

    pub(crate) fn reset(&self) {
        // SAFETY: the handle is an open event.
        unsafe { ResetEvent(self.0) };
    }
}

/// The start of the shared memory: the command region and the input region.
struct View {
    base: *mut u8,
    region: usize,
}

// SAFETY: the memory stays mapped while the value lives. Commands are guarded
// by the driver's mutex, input records by their sequence number.
unsafe impl Send for View {}
unsafe impl Sync for View {}

impl Drop for View {
    fn drop(&mut self) {
        let address = MEMORY_MAPPED_VIEW_ADDRESS {
            Value: self.base.cast::<c_void>(),
        };
        // SAFETY: `base` came from MapViewOfFile and is unmapped once.
        unsafe { UnmapViewOfFile(address) };
    }
}

pub(crate) enum Slot {
    Empty,
    /// The driver kept writing during every attempt.
    Unstable,
    Report {
        sequence: i32,
        raw: [u8; REPORT_LEN],
    },
}

/// An open connection. It must be dropped once the last controller is gone:
/// the driver cannot create its named objects again while they are held here.
pub struct Connection {
    view: View,
    mutex: Handle,
    request: Handle,
    reply: Handle,
}

impl Connection {
    pub fn open() -> Result<Self, DriverError> {
        let name = object_name(MAPPING_NAME);
        let access = FILE_MAP_READ | FILE_MAP_WRITE;
        // SAFETY: `name` is a valid null-terminated string.
        let mapping = Handle::new(unsafe { OpenFileMappingW(access, 0, name.as_ptr()) })?;

        let mut info = SYSTEM_INFO::default();
        // SAFETY: `info` is valid for writes.
        unsafe { GetSystemInfo(&mut info) };
        let region = info.dwAllocationGranularity as usize;

        // SAFETY: the mapping is open; the view keeps it alive after closing.
        let address = unsafe { MapViewOfFile(mapping.0, access, 0, 0, region * 2) };
        if address.Value.is_null() {
            return Err(DriverError::Unavailable(io::Error::last_os_error()));
        }
        let view = View {
            base: address.Value.cast(),
            region,
        };

        let name = object_name(MUTEX_NAME);
        // SAFETY: `name` is a valid null-terminated string.
        let mutex = Handle::new(unsafe {
            OpenMutexW(
                SYNCHRONIZATION_SYNCHRONIZE | MUTEX_MODIFY_STATE,
                0,
                name.as_ptr(),
            )
        })?;

        Ok(Self {
            view,
            mutex,
            request: Handle::open_event(REQUEST_EVENT_NAME)?,
            reply: Handle::open_event(REPLY_EVENT_NAME)?,
        })
    }

    /// Slots that currently hold a controller.
    pub fn occupied_slots(&self) -> impl Iterator<Item = u32> + '_ {
        (1..=MAX_SLOT).filter(|&slot| self.slot_index(slot) == slot)
    }

    pub(crate) fn report_event(&self, slot: u32) -> Result<Handle, DriverError> {
        Handle::open_event(&format!("{REPORT_EVENT_PREFIX}{slot}"))
    }

    fn record(&self, slot: u32) -> *mut u8 {
        assert!((1..=MAX_SLOT).contains(&slot));
        // SAFETY: 254 records of 60 bytes fit into the 64 KiB input region,
        // which starts right after the command region.
        unsafe {
            self.view
                .base
                .add(self.view.region + (slot as usize - 1) * SLOT_SIZE)
        }
    }

    fn slot_index(&self, slot: u32) -> u32 {
        // SAFETY: the record is mapped and aligned to 4 bytes.
        unsafe { ptr::read_volatile(self.record(slot).cast::<u32>()) }
    }

    fn sequence(&self, slot: u32) -> i32 {
        // SAFETY: the counter is mapped, aligned and only changed atomically.
        let counter = unsafe {
            AtomicI32::from_ptr(self.record(slot).add(SLOT_SEQUENCE_OFFSET).cast::<i32>())
        };
        counter.load(Ordering::Acquire)
    }

    /// Copies a report. The counter is odd while the driver is writing and
    /// changes with every report, so equal even values mean a clean copy.
    pub(crate) fn read_slot(&self, slot: u32) -> Slot {
        for _ in 0..READ_ATTEMPTS {
            let sequence = self.sequence(slot);
            if sequence & 1 != 0 {
                std::hint::spin_loop();
                continue;
            }
            let occupied = self.slot_index(slot) == slot;
            // SAFETY: the report lies inside the mapped record; bytes have no
            // alignment. A torn copy is detected below and thrown away.
            let raw = unsafe {
                ptr::read_volatile(
                    self.record(slot)
                        .add(SLOT_REPORT_OFFSET)
                        .cast::<[u8; REPORT_LEN]>(),
                )
            };
            fence(Ordering::Acquire);
            if self.sequence(slot) == sequence {
                return if occupied {
                    Slot::Report { sequence, raw }
                } else {
                    Slot::Empty
                };
            }
        }
        Slot::Unstable
    }

    /// Sends a command and waits for the answer. Never blocks for longer than
    /// about 0.4 seconds.
    pub fn execute(&self, command: Command) -> Result<(), DriverError> {
        match self.mutex.wait(MUTEX_TIMEOUT) {
            // Abandoned: the previous owner died, the mutex is ours now.
            WAIT_OBJECT_0 | WAIT_ABANDONED => {}
            WAIT_TIMEOUT => return Err(DriverError::Busy),
            _ => return Err(DriverError::Unavailable(io::Error::last_os_error())),
        }
        let result = self.exchange(command);
        // SAFETY: this thread owns the mutex.
        unsafe { ReleaseMutex(self.mutex.0) };
        result
    }

    fn exchange(&self, command: Command) -> Result<(), DriverError> {
        // Forget a late reply to an earlier command that timed out.
        self.reply.reset();

        let mut buffer = [0; MAX_MESSAGE_LEN];
        let len = command.encode(&mut buffer);
        // SAFETY: the command region is mapped, larger than any message, and
        // guarded by the mutex we hold.
        unsafe { ptr::copy_nonoverlapping(buffer.as_ptr(), self.view.base, len) };
        // SAFETY: the handle is an open event.
        unsafe { SetEvent(self.request.0) };

        match self.reply.wait(REPLY_TIMEOUT) {
            WAIT_OBJECT_0 => {}
            WAIT_TIMEOUT => return Err(DriverError::Timeout),
            _ => return Err(DriverError::Unavailable(io::Error::last_os_error())),
        }

        // SAFETY: as above; the driver has finished writing.
        unsafe { ptr::copy_nonoverlapping(self.view.base, buffer.as_mut_ptr(), buffer.len()) };
        match command.decode_reply(&buffer) {
            None => Err(DriverError::UnexpectedReply),
            Some(status) if status < 0 => Err(DriverError::Rejected(status)),
            Some(_) => Ok(()),
        }
    }
}

/// Full object name as a null-terminated string.
pub(crate) fn object_name(name: &str) -> Vec<u16> {
    format!("{NAMESPACE}\\{name}")
        .encode_utf16()
        .chain(Some(0))
        .collect()
}
