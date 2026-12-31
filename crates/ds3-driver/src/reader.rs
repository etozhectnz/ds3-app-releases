//! Input source and command sender that find the controller again by themselves.

use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use ds3_core::session::{InputSource, Poll};

use crate::connection::{Connection, DriverError, Handle, Slot};
use crate::protocol::{Command, LedState};

/// Pause between attempts to find the controller.
const RETRY_DELAY: Duration = Duration::from_millis(100);

#[derive(Clone)]
struct Attached {
    connection: Arc<Connection>,
    slot: u32,
}

type Shared = Arc<Mutex<Option<Attached>>>;

/// Reads the first connected controller.
#[derive(Default)]
pub struct Reader {
    shared: Shared,
    current: Option<Current>,
    /// Counter at the moment the controller fell silent. After a bad contact
    /// the driver can keep the last report for a while; attaching to it again
    /// would repeat old input and keep the driver from starting anew.
    stale: Option<i32>,
}

struct Current {
    attached: Attached,
    event: Handle,
    /// Counter of the last report that was returned.
    sequence: Option<i32>,
}

/// Sends commands to the controller the [`Reader`] is attached to. Use it on
/// a thread of its own: a command can take a while.
#[derive(Clone)]
pub struct Commands {
    shared: Shared,
}

impl Reader {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn commands(&self) -> Commands {
        Commands {
            shared: Arc::clone(&self.shared),
        }
    }

    fn attach(&self) -> Option<Current> {
        let connection = Connection::open().ok()?;
        let slot = connection.occupied_slots().next()?;
        if let Slot::Report { sequence, .. } = connection.read_slot(slot)
            && self.stale == Some(sequence)
        {
            return None;
        }
        let event = connection.report_event(slot).ok()?;
        Some(Current {
            attached: Attached {
                connection: Arc::new(connection),
                slot,
            },
            event,
            sequence: None,
        })
    }

    fn set_shared(&self, attached: Option<Attached>) {
        *self.shared.lock().unwrap_or_else(PoisonError::into_inner) = attached;
    }
}

impl InputSource for Reader {
    fn poll(&mut self, timeout: Duration) -> Poll {
        if self.current.is_none() {
            self.current = self.attach();
            match &self.current {
                Some(current) => {
                    self.stale = None;
                    self.set_shared(Some(current.attached.clone()));
                }
                None => {
                    thread::sleep(RETRY_DELAY.min(timeout));
                    return Poll::Gone;
                }
            }
        }
        let poll = match &mut self.current {
            Some(current) => current.poll(timeout),
            None => Poll::Gone,
        };
        if poll == Poll::Gone {
            self.reset();
            // The driver itself cleared the slot, nothing old is left there.
            self.stale = None;
        }
        poll
    }

    fn reset(&mut self) {
        self.set_shared(None);
        if let Some(current) = self.current.take() {
            self.stale = current.sequence;
        }
    }
}

impl Current {
    fn poll(&mut self, timeout: Duration) -> Poll {
        let deadline = Instant::now() + timeout;
        loop {
            // The event stays set until the next report. Resetting it before
            // reading means a report that arrives meanwhile sets it again.
            self.event.reset();
            match self.attached.connection.read_slot(self.attached.slot) {
                Slot::Empty => return Poll::Gone,
                Slot::Report { sequence, raw } if self.sequence != Some(sequence) => {
                    self.sequence = Some(sequence);
                    return Poll::Report(raw);
                }
                Slot::Report { .. } | Slot::Unstable => {}
            }

            let left = deadline.saturating_duration_since(Instant::now());
            match self.event.wait_signaled(left) {
                Ok(true) => {}
                Ok(false) => return Poll::Timeout,
                Err(_) => return Poll::Gone,
            }
        }
    }
}

impl Commands {
    /// Does nothing when no controller is connected.
    pub fn set_rumble(&self, left: u8, right: u8) -> Result<(), DriverError> {
        self.execute(|slot| Command::Rumble { slot, left, right })
    }

    /// Does nothing when no controller is connected.
    pub fn set_leds(&self, leds: LedState) -> Result<(), DriverError> {
        self.execute(|slot| Command::Leds { slot, leds })
    }

    fn execute(&self, command: impl FnOnce(u32) -> Command) -> Result<(), DriverError> {
        let attached = self
            .shared
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        match attached {
            Some(attached) => attached.connection.execute(command(attached.slot)),
            None => Ok(()),
        }
    }
}
