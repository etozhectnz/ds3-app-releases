//! Main loop: reads the controller, remaps it and feeds the virtual gamepad.
//! Survives unplugging and never leaves buttons stuck.

use std::time::{Duration, Instant};

use crate::input::{InputState, REPORT_LEN};
use crate::mapper::{Mapper, PadState};

/// Result of waiting for the controller.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Poll {
    Report([u8; REPORT_LEN]),
    /// Nothing new arrived in time. The controller may still be there.
    Timeout,
    /// The controller or its driver is gone.
    Gone,
}

pub trait InputSource {
    /// Blocks for at most `timeout`. After [`Poll::Gone`] the next call looks
    /// for the controller again.
    fn poll(&mut self, timeout: Duration) -> Poll;

    /// Gives up the current connection so that it is opened anew.
    fn reset(&mut self);
}

pub trait VirtualPad {
    /// Returns `false` if the state was not delivered and must be sent again.
    fn send(&mut self, state: &PadState) -> bool;
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Event {
    None,
    Connected(InputState),
    Input(InputState),
    Disconnected,
}

/// How long one [`Session::step`] may block.
const POLL_TIMEOUT: Duration = Duration::from_millis(100);

/// A connected DualShock 3 reports all the time, even when untouched, so this
/// much silence means the connection is dead.
pub const SILENCE_LIMIT: Duration = Duration::from_millis(300);

pub struct Session<S, P> {
    source: S,
    pad: P,
    mapper: Mapper,
    /// Last state the virtual gamepad accepted.
    sent: Option<PadState>,
    last_report: Option<Instant>,
    /// Time from receiving a report to handing it to the virtual gamepad.
    processing: Option<Duration>,
}

impl<S: InputSource, P: VirtualPad> Session<S, P> {
    pub fn new(source: S, pad: P, mapper: Mapper) -> Self {
        Self {
            source,
            pad,
            mapper,
            sent: None,
            last_report: None,
            processing: None,
        }
    }

    pub fn set_mapper(&mut self, mapper: Mapper) {
        self.mapper = mapper;
    }

    /// Processing time of the last report, if the last step handled one.
    pub fn processing_time(&self) -> Option<Duration> {
        self.processing
    }

    pub fn step(&mut self) -> Event {
        self.processing = None;
        match self.source.poll(POLL_TIMEOUT) {
            Poll::Report(raw) => self.on_report(&raw),
            Poll::Timeout => {
                let silent = self
                    .last_report
                    .is_some_and(|at| at.elapsed() >= SILENCE_LIMIT);
                if silent {
                    self.source.reset();
                    self.disconnect()
                } else {
                    self.retry_neutral();
                    Event::None
                }
            }
            Poll::Gone => self.disconnect(),
        }
    }

    /// Releases everything on the virtual gamepad.
    pub fn release(&mut self) {
        self.send(PadState::default());
    }

    fn on_report(&mut self, raw: &[u8; REPORT_LEN]) -> Event {
        let received = Instant::now();
        let Some(input) = InputState::parse(raw) else {
            return Event::None;
        };
        self.send(self.mapper.map(&input));
        self.processing = Some(received.elapsed());

        if self.last_report.replace(received).is_none() {
            Event::Connected(input)
        } else {
            Event::Input(input)
        }
    }

    fn disconnect(&mut self) -> Event {
        if self.last_report.take().is_none() {
            self.retry_neutral();
            return Event::None;
        }
        self.release();
        Event::Disconnected
    }

    /// Without a controller, keeps trying until the release was delivered.
    fn retry_neutral(&mut self) {
        if self.last_report.is_none() {
            self.release();
        }
    }

    fn send(&mut self, state: PadState) {
        if self.sent == Some(state) {
            return;
        }
        self.sent = self.pad.send(&state).then_some(state);
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::VecDeque;
    use std::rc::Rc;

    use super::*;
    use crate::input::Button;
    use crate::input::tests::{idle, press};
    use crate::profile::{PadButton, Profile};

    #[derive(Default)]
    struct Script {
        polls: VecDeque<Poll>,
        resets: u32,
        delivered: Vec<PadState>,
        refuse_next: bool,
    }

    #[derive(Clone, Default)]
    struct Fake(Rc<RefCell<Script>>);

    impl InputSource for Fake {
        fn poll(&mut self, _: Duration) -> Poll {
            self.0
                .borrow_mut()
                .polls
                .pop_front()
                .unwrap_or(Poll::Timeout)
        }
        fn reset(&mut self) {
            self.0.borrow_mut().resets += 1;
        }
    }

    impl VirtualPad for Fake {
        fn send(&mut self, state: &PadState) -> bool {
            let mut script = self.0.borrow_mut();
            if std::mem::take(&mut script.refuse_next) {
                return false;
            }
            script.delivered.push(*state);
            true
        }
    }

    fn session(polls: impl IntoIterator<Item = Poll>) -> (Session<Fake, Fake>, Fake) {
        let fake = Fake::default();
        fake.0.borrow_mut().polls = polls.into_iter().collect();
        let mapper = Mapper::new(&Profile::xbox360("x"));
        (Session::new(fake.clone(), fake.clone(), mapper), fake)
    }

    fn cross() -> Poll {
        let mut raw = idle();
        press(&mut raw, Button::Cross, 255);
        Poll::Report(raw)
    }

    #[test]
    fn unplugging_releases_held_buttons_once() {
        let (mut session, fake) = session([cross(), Poll::Gone, Poll::Gone]);
        assert!(matches!(session.step(), Event::Connected(_)));
        assert_eq!(session.step(), Event::Disconnected);
        assert_eq!(session.step(), Event::None);

        let delivered = &fake.0.borrow().delivered;
        assert_eq!(delivered.len(), 2);
        assert!(delivered[0].is_pressed(PadButton::A));
        assert_eq!(delivered[1], PadState::default());
    }

    #[test]
    fn reconnects_many_times() {
        let cycles = (0..20).flat_map(|_| [cross(), Poll::Gone]);
        let (mut session, _) = session(cycles);
        for _ in 0..20 {
            assert!(matches!(session.step(), Event::Connected(_)));
            assert_eq!(session.step(), Event::Disconnected);
        }
    }

    #[test]
    fn silence_counts_as_disconnect() {
        let (mut session, fake) = session([cross(), Poll::Timeout]);
        session.step();
        assert_eq!(session.step(), Event::None);
        std::thread::sleep(SILENCE_LIMIT);
        assert_eq!(session.step(), Event::Disconnected);
        assert_eq!(fake.0.borrow().resets, 1);
        assert_eq!(fake.0.borrow().delivered.last(), Some(&PadState::default()));
    }

    #[test]
    fn unchanged_state_is_not_sent_twice() {
        let (mut session, fake) = session([cross(), cross(), cross()]);
        for _ in 0..3 {
            session.step();
        }
        assert_eq!(fake.0.borrow().delivered.len(), 1);
    }

    #[test]
    fn undelivered_state_is_sent_again() {
        let (mut session, fake) = session([cross(), Poll::Gone, Poll::Gone]);
        session.step();
        fake.0.borrow_mut().refuse_next = true;
        session.step();
        assert_eq!(fake.0.borrow().delivered.len(), 1);
        session.step();
        assert_eq!(fake.0.borrow().delivered.last(), Some(&PadState::default()));
    }
}
