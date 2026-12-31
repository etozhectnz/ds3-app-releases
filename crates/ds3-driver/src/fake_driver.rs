//! Stands in for the DsHidMini side of the shared memory, to test the client
//! against real Windows objects without the driver.

use std::ptr;
use std::sync::atomic::{AtomicI32, Ordering};
use std::time::{Duration, Instant};

use ds3_core::input::REPORT_LEN;
use ds3_core::session::{InputSource, Poll};
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0};
use windows_sys::Win32::System::Memory::{
    CreateFileMappingW, FILE_MAP_ALL_ACCESS, MEMORY_MAPPED_VIEW_ADDRESS, MapViewOfFile,
    PAGE_READWRITE, UnmapViewOfFile,
};
use windows_sys::Win32::System::Threading::{
    CreateEventW, CreateMutexW, ResetEvent, SetEvent, WaitForSingleObject,
};

use crate::connection::{
    DriverError, MAPPING_NAME, MUTEX_NAME, REPLY_EVENT_NAME, REPORT_EVENT_PREFIX,
    REQUEST_EVENT_NAME, object_name,
};
use crate::protocol::SLOT_SIZE;
use crate::{Connection, Reader};

const REGION: usize = 64 * 1024;
const TIMEOUT: Duration = Duration::from_millis(500);

struct FakeDriver {
    base: *mut u8,
    request: HANDLE,
    reply: HANDLE,
    report: HANDLE,
    others: [HANDLE; 2],
}

// SAFETY: only used from one thread at a time.
unsafe impl Send for FakeDriver {}

impl FakeDriver {
    fn start() -> Self {
        let event = |name: &str, manual| {
            // SAFETY: the name is a valid null-terminated string.
            unsafe { CreateEventW(ptr::null(), manual, 0, object_name(name).as_ptr()) }
        };
        // SAFETY: names are valid; the view covers the whole mapping.
        unsafe {
            let mapping = CreateFileMappingW(
                INVALID_HANDLE_VALUE,
                ptr::null(),
                PAGE_READWRITE,
                0,
                (REGION * 4) as u32,
                object_name(MAPPING_NAME).as_ptr(),
            );
            let mutex = CreateMutexW(ptr::null(), 0, object_name(MUTEX_NAME).as_ptr());
            let base = MapViewOfFile(mapping, FILE_MAP_ALL_ACCESS, 0, 0, 0).Value;
            assert!(!base.is_null());
            Self {
                base: base.cast(),
                request: event(REQUEST_EVENT_NAME, 0),
                reply: event(REPLY_EVENT_NAME, 0),
                report: event(&format!("{REPORT_EVENT_PREFIX}1"), 1),
                others: [mapping, mutex],
            }
        }
    }

    /// Writes to slot 1 the way the driver does. `slot` 0 marks it as empty.
    fn write(&self, slot: u32, fill: u8) {
        // SAFETY: the record is mapped and aligned.
        unsafe {
            let record = self.base.add(REGION);
            let sequence = AtomicI32::from_ptr(record.add(4).cast());
            ResetEvent(self.report);
            sequence.fetch_add(1, Ordering::SeqCst);
            ptr::write_volatile(record.cast::<u32>(), slot);
            for at in 8..SLOT_SIZE - 3 {
                ptr::write_volatile(record.add(at), fill);
            }
            sequence.fetch_add(1, Ordering::SeqCst);
            SetEvent(self.report);
        }
    }

    /// Answers one command with `status` and returns its first 24 bytes.
    fn answer(&self, status: i32) -> [u8; 24] {
        let mut request = [0; 24];
        // SAFETY: the command region is mapped and larger than the message.
        unsafe {
            assert_eq!(WaitForSingleObject(self.request, 2000), WAIT_OBJECT_0);
            ptr::copy_nonoverlapping(self.base, request.as_mut_ptr(), 24);
            let words = self.base.cast::<u32>();
            words.write(4);
            words.add(1).write(3);
            words.add(4).write(24);
            words.add(5).write(status as u32);
            SetEvent(self.reply);
        }
        request
    }
}

impl Drop for FakeDriver {
    fn drop(&mut self) {
        // SAFETY: everything was opened in `start` and is closed once.
        unsafe {
            UnmapViewOfFile(MEMORY_MAPPED_VIEW_ADDRESS {
                Value: self.base.cast(),
            });
            for handle in [self.request, self.reply, self.report]
                .into_iter()
                .chain(self.others)
            {
                CloseHandle(handle);
            }
        }
    }
}

/// One test, because all parts share the same system-wide names.
#[test]
fn client_works_with_the_driver_objects() {
    let mut reader = Reader::new();
    assert_eq!(reader.poll(Duration::from_millis(10)), Poll::Gone);

    for _ in 0..20 {
        let driver = FakeDriver::start();
        driver.write(1, 7);
        assert_eq!(reader.poll(TIMEOUT), Poll::Report([7; REPORT_LEN]));
        // The same report is not returned twice, and waiting really waits.
        let started = Instant::now();
        assert_eq!(reader.poll(Duration::from_millis(30)), Poll::Timeout);
        assert!(started.elapsed() >= Duration::from_millis(25));

        driver.write(0, 0);
        assert_eq!(reader.poll(TIMEOUT), Poll::Gone);
        drop(driver);
        // Nothing may keep the old objects alive, or the driver could not
        // create them again when the controller comes back.
        assert!(matches!(
            Connection::open(),
            Err(DriverError::Unavailable(_))
        ));
    }

    let driver = FakeDriver::start();
    driver.write(1, 1);
    assert_eq!(reader.poll(TIMEOUT), Poll::Report([1; REPORT_LEN]));

    let commands = reader.commands();
    std::thread::scope(|scope| {
        let sent = scope.spawn(|| commands.set_rumble(200, 100));
        let request = driver.answer(0);
        assert_eq!(request[8], 4);
        assert_eq!(request[20..22], [200, 100]);
        assert!(sent.join().unwrap().is_ok());

        let sent = scope.spawn(|| commands.set_rumble(0, 0));
        driver.answer(-1);
        assert!(matches!(
            sent.join().unwrap(),
            Err(DriverError::Rejected(-1))
        ));
    });
    assert!(matches!(
        commands.set_rumble(1, 1),
        Err(DriverError::Timeout)
    ));

    // The cable came loose, but the driver still shows the last report: it is
    // not taken for a new connection, and nothing holds the objects meanwhile.
    reader.reset();
    assert_eq!(reader.poll(TIMEOUT), Poll::Gone);
    drop(driver);
    assert!(matches!(
        Connection::open(),
        Err(DriverError::Unavailable(_))
    ));
    let driver = FakeDriver::start();
    driver.write(1, 2);
    driver.write(1, 3);
    assert_eq!(reader.poll(TIMEOUT), Poll::Report([3; REPORT_LEN]));

    // Reports written while reading are never mixed up.
    std::thread::scope(|scope| {
        let writer = scope.spawn(move || {
            for round in 0..20_000u32 {
                driver.write(1, round as u8);
            }
            driver.write(1, 255);
            driver
        });
        loop {
            match reader.poll(TIMEOUT) {
                Poll::Report(raw) => {
                    assert!(raw.iter().all(|byte| *byte == raw[0]), "torn: {raw:?}");
                    if raw[0] == 255 && writer.is_finished() {
                        break;
                    }
                }
                Poll::Timeout => break,
                Poll::Gone => panic!("the controller did not disconnect"),
            }
        }
    });
}
