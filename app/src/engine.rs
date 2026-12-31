//! Runs the input session on its own thread. The window never takes part in
//! passing input to games.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use ds3_core::mapper::{Mapper, PadState};
use ds3_core::profile::{OutputKind, Profile, Rumble};
use ds3_core::session::{Event, InputSource, Poll, Session, VirtualPad};
use ds3_driver::protocol::LedState;

use crate::live::SharedLive;

/// Pause between attempts to create the virtual gamepad.
const PLUG_RETRY: Duration = Duration::from_secs(2);
/// Refused reports in a row after which the virtual gamepad is created anew.
const MAX_REFUSED: u32 = 100;
/// A shorter break is a hiccup of the cable, not a new connection.
const MIN_ABSENCE: Duration = Duration::from_secs(2);
const TEST_RUMBLE_TIME: Duration = Duration::from_millis(600);
/// Strength a game would ask for during the rumble test. Below the maximum, so
/// that settings above 100 % can be felt.
const TEST_RUMBLE_STRENGTH: u8 = 150;

/// The controller and the virtual gamepad: real ones or a demonstration.
pub trait Backend: Send + 'static {
    type Source: InputSource;
    type Pad: VirtualPad;
    type Device: Device;

    fn open(&self) -> (Self::Source, Self::Device);
    /// `rumble` holds the strengths of the current profile.
    fn plug(
        &self,
        kind: OutputKind,
        device: &Self::Device,
        rumble: &SharedRumble,
    ) -> Result<Self::Pad, String>;
}

/// Slow commands to the controller.
pub trait Device: Clone + Send + 'static {
    fn set_leds(&self, leds: LedState);
    fn set_rumble(&self, left: u8, right: u8);
}

#[derive(Clone)]
pub struct SharedRumble(Arc<Mutex<Rumble>>);

impl SharedRumble {
    pub fn new(rumble: Rumble) -> Self {
        Self(Arc::new(Mutex::new(rumble)))
    }

    #[cfg(windows)]
    pub fn get(&self) -> Rumble {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn set(&self, rumble: Rumble) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = rumble;
    }
}

enum Request {
    Apply(Box<(Profile, Mapper)>),
    Stop,
}

enum DeviceRequest {
    Leds(LedState),
    TestRumble(Rumble),
}

pub struct Engine {
    requests: Sender<Request>,
    device: Sender<DeviceRequest>,
    thread: Option<JoinHandle<()>>,
}

impl Engine {
    /// `connected` hears about every new connection of the controller. It is
    /// dropped when the engine stops.
    pub fn start<B: Backend>(
        backend: B,
        profile: Profile,
        live: Arc<SharedLive>,
        connected: Sender<()>,
    ) -> Self {
        let (requests, receiver) = mpsc::channel();
        let (device, device_requests) = mpsc::channel();
        let leds = device.clone();
        let thread = thread::Builder::new()
            .name("input".into())
            .spawn(move || {
                let runner = Runner {
                    rumble: SharedRumble::new(profile.rumble),
                    profile,
                    live: &live,
                    requests: &receiver,
                    device: leds,
                    leds: None,
                    started: Instant::now(),
                    connected,
                    absence: Absence::Always,
                };
                runner.run(&backend, device_requests);
            })
            .expect("the system can start a thread");
        Self {
            requests,
            device,
            thread: Some(thread),
        }
    }

    pub fn apply(&self, profile: Profile) {
        // Prepared here, so that the input thread does less.
        let mapper = Mapper::new(&profile);
        let _ = self
            .requests
            .send(Request::Apply(Box::new((profile, mapper))));
    }

    pub fn test_rumble(&self, rumble: Rumble) {
        let _ = self.device.send(DeviceRequest::TestRumble(rumble));
    }

    /// Releases all buttons, stops the motors and removes the virtual gamepad.
    pub fn stop(&mut self) {
        let _ = self.requests.send(Request::Stop);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Lets one source outlive the sessions that read it.
struct Source<S>(Rc<RefCell<S>>);

impl<S: InputSource> InputSource for Source<S> {
    fn poll(&mut self, timeout: Duration) -> Poll {
        self.0.borrow_mut().poll(timeout)
    }

    fn reset(&mut self) {
        self.0.borrow_mut().reset();
    }
}

/// A virtual gamepad that is created on first use and again after a failure.
struct Output<'a, B: Backend> {
    backend: &'a B,
    device: &'a B::Device,
    rumble: &'a SharedRumble,
    live: &'a SharedLive,
    kind: OutputKind,
    pad: Option<B::Pad>,
    retry_at: Option<Instant>,
    refused: u32,
}

impl<B: Backend> Output<'_, B> {
    fn plug(&mut self) {
        if self.retry_at.is_some_and(|at| Instant::now() < at) {
            return;
        }
        let error = match self.backend.plug(self.kind, self.device, self.rumble) {
            Ok(pad) => {
                self.pad = Some(pad);
                self.refused = 0;
                None
            }
            Err(error) => Some(error),
        };
        self.retry_at = Some(Instant::now() + PLUG_RETRY);
        self.live.update(|live| live.output_error = error);
    }
}

impl<B: Backend> VirtualPad for Output<'_, B> {
    fn send(&mut self, state: &PadState) -> bool {
        self.live.offer(|live| live.pad = *state);
        if self.pad.is_none() {
            self.plug();
        }
        let Some(pad) = &mut self.pad else {
            return false;
        };
        if pad.send(state) {
            self.refused = 0;
            return true;
        }
        self.refused += 1;
        if self.refused >= MAX_REFUSED {
            self.pad = None;
        }
        false
    }
}

struct Runner<'a> {
    profile: Profile,
    rumble: SharedRumble,
    live: &'a SharedLive,
    requests: &'a Receiver<Request>,
    device: Sender<DeviceRequest>,
    leds: Option<LedState>,
    started: Instant,
    connected: Sender<()>,
    absence: Absence,
}

/// Since when the controller is away.
enum Absence {
    /// It has not been connected yet.
    Always,
    Since(Instant),
    /// It is here.
    No,
}

/// What to do after a request.
enum Next {
    Continue(Option<Box<Mapper>>),
    /// The virtual gamepad must be replaced by one of another kind.
    Replug,
    Stop,
}

impl Runner<'_> {
    fn run<B: Backend>(mut self, backend: &B, device_requests: Receiver<DeviceRequest>) {
        raise_priority();
        let (source, device) = backend.open();
        let source = Rc::new(RefCell::new(source));
        // Commands may take a while, so input does not wait for them. The
        // thread ends together with the engine, when all senders are gone.
        let worker = device.clone();
        thread::spawn(move || serve_device(&worker, &device_requests));

        if self.wait_for_controller(&source) {
            while self.play(backend, &source, &device) {}
        }
        device.set_rumble(0, 0);
    }

    /// Games see no gamepad until a real one is connected for the first time.
    /// Returns `false` if the engine must stop.
    fn wait_for_controller(&mut self, source: &RefCell<impl InputSource>) -> bool {
        loop {
            if matches!(self.next_request(), Next::Stop) {
                return false;
            }
            let poll = source.borrow_mut().poll(Duration::from_millis(100));
            if matches!(poll, Poll::Report(_)) {
                return true;
            }
        }
    }

    /// Runs until the kind of output changes. Returns `false` to stop.
    fn play<B: Backend>(
        &mut self,
        backend: &B,
        source: &Rc<RefCell<B::Source>>,
        device: &B::Device,
    ) -> bool {
        let rumble = self.rumble.clone();
        let output = Output {
            backend,
            device,
            rumble: &rumble,
            live: self.live,
            kind: self.profile.output,
            pad: None,
            retry_at: None,
            refused: 0,
        };
        let mapper = Mapper::new(&self.profile);
        let mut session = Session::new(Source(Rc::clone(source)), output, mapper);
        loop {
            match self.next_request() {
                Next::Continue(None) => {}
                Next::Continue(Some(mapper)) => session.set_mapper(*mapper),
                Next::Replug => {
                    session.release();
                    return true;
                }
                Next::Stop => {
                    session.release();
                    return false;
                }
            }
            match session.step() {
                Event::Connected(input) => {
                    self.live.update(|live| live.input = Some(input));
                    self.leds = None;
                    self.update_leds(&input);
                    self.report_connection();
                }
                Event::Input(input) => {
                    self.live.offer(|live| live.input = Some(input));
                    self.update_leds(&input);
                }
                Event::Disconnected => {
                    self.absence = Absence::Since(Instant::now());
                    self.live.update(|live| {
                        live.input = None;
                        live.pad = PadState::default();
                    });
                }
                Event::None => {}
            }
        }
    }

    /// A session that replaces another one also starts with a connection, but
    /// the controller was never away then.
    fn report_connection(&mut self) {
        let new = match self.absence {
            Absence::Always => true,
            Absence::Since(at) => at.elapsed() >= MIN_ABSENCE,
            Absence::No => false,
        };
        self.absence = Absence::No;
        if new {
            let _ = self.connected.send(());
        }
    }

    fn next_request(&mut self) -> Next {
        match self.requests.try_recv() {
            Ok(Request::Apply(update)) => {
                let (profile, mapper) = *update;
                let replug = profile.output != self.profile.output;
                self.rumble.set(profile.rumble);
                self.profile = profile;
                if replug {
                    Next::Replug
                } else {
                    Next::Continue(Some(Box::new(mapper)))
                }
            }
            Ok(Request::Stop) | Err(TryRecvError::Disconnected) => Next::Stop,
            Err(TryRecvError::Empty) => Next::Continue(None),
        }
    }

    fn update_leds(&mut self, input: &ds3_core::input::InputState) {
        let leds = LedState::from_profile(self.profile.leds, input.battery, self.started.elapsed());
        if self.leds != Some(leds) {
            self.leds = Some(leds);
            let _ = self.device.send(DeviceRequest::Leds(leds));
        }
    }
}

fn serve_device(device: &impl Device, requests: &Receiver<DeviceRequest>) {
    let mut rumble_ends: Option<Instant> = None;
    loop {
        let request = match rumble_ends {
            None => requests.recv().map_err(|_| RecvTimeoutError::Disconnected),
            Some(end) => requests.recv_timeout(end.saturating_duration_since(Instant::now())),
        };
        if let Some(end) = rumble_ends
            && (Instant::now() >= end || request.is_err())
        {
            rumble_ends = None;
            device.set_rumble(0, 0);
        }
        let mut next = match request {
            Ok(request) => Some(request),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => return,
        };
        // Only the newest lights matter: after a slow command the older ones
        // must not hold up the rest.
        let mut leds = None;
        while let Some(request) = next {
            match request {
                DeviceRequest::Leds(state) => leds = Some(state),
                DeviceRequest::TestRumble(rumble) => {
                    let (left, right) = rumble.scale(TEST_RUMBLE_STRENGTH, TEST_RUMBLE_STRENGTH);
                    device.set_rumble(left, right);
                    rumble_ends = Some(Instant::now() + TEST_RUMBLE_TIME);
                }
            }
            next = requests.try_recv().ok();
        }
        if let Some(leds) = leds {
            device.set_leds(leds);
        }
    }
}

#[cfg(windows)]
fn raise_priority() {
    use windows_sys::Win32::System::Threading::{
        GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_HIGHEST,
    };
    // SAFETY: the pseudo handle of the current thread is always valid.
    unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST) };
}

#[cfg(not(windows))]
fn raise_priority() {}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};

    use ds3_core::input::REPORT_LEN;
    use ds3_core::profile::{LedAnimation, LedEffect, LedSpeed, Leds, PadButton};

    use super::*;

    /// A controller that holds the cross button, with switches for failures.
    #[derive(Clone, Default)]
    struct Fake {
        unplugged: Arc<AtomicBool>,
        no_bus: Arc<AtomicBool>,
        log: Arc<Mutex<Vec<String>>>,
    }

    struct FakePad(OutputKind, Fake);

    impl Fake {
        fn log(&self, line: String) {
            self.log.lock().unwrap().push(line);
        }

        fn wait_for(&self, line: &str) {
            wait(|| self.log.lock().unwrap().iter().any(|l| l == line), line);
        }
    }

    fn wait(done: impl Fn() -> bool, what: &str) {
        let started = Instant::now();
        while !done() {
            assert!(started.elapsed() < Duration::from_secs(5), "no {what}");
            thread::sleep(Duration::from_millis(2));
        }
    }

    impl InputSource for Fake {
        fn poll(&mut self, _: Duration) -> Poll {
            thread::sleep(Duration::from_millis(1));
            if self.unplugged.load(Ordering::Relaxed) {
                return Poll::Gone;
            }
            let mut raw = [0; REPORT_LEN];
            raw[0] = 1;
            raw[3] = 0x40;
            raw[6..10].fill(128);
            raw[24] = 255;
            raw[30] = 5;
            Poll::Report(raw)
        }
        fn reset(&mut self) {}
    }

    impl VirtualPad for FakePad {
        fn send(&mut self, state: &PadState) -> bool {
            for button in [PadButton::A, PadButton::B] {
                if state.is_pressed(button) {
                    self.1.log(format!("{:?} {button:?}", self.0));
                }
            }
            if *state == PadState::default() {
                self.1.log(format!("{:?} released", self.0));
            }
            true
        }
    }

    impl Drop for FakePad {
        fn drop(&mut self) {
            self.1.log(format!("{:?} removed", self.0));
        }
    }

    impl Device for Fake {
        fn set_leds(&self, leds: LedState) {
            self.log(format!("leds {:?}", leds.on));
        }
        fn set_rumble(&self, left: u8, right: u8) {
            self.log(format!("rumble {left} {right}"));
        }
    }

    impl Backend for Fake {
        type Source = Fake;
        type Pad = FakePad;
        type Device = Fake;

        fn open(&self) -> (Fake, Fake) {
            (self.clone(), self.clone())
        }
        fn plug(&self, kind: OutputKind, _: &Fake, _: &SharedRumble) -> Result<FakePad, String> {
            if self.no_bus.load(Ordering::Relaxed) {
                return Err("no bus".into());
            }
            Ok(FakePad(kind, self.clone()))
        }
    }

    fn start(fake: &Fake) -> (Engine, Arc<SharedLive>) {
        let (engine, live, _) = start_connected(fake);
        (engine, live)
    }

    fn start_connected(fake: &Fake) -> (Engine, Arc<SharedLive>, Receiver<()>) {
        let live = Arc::new(SharedLive::default());
        let (sender, connected) = mpsc::channel();
        let profile = Profile::xbox360("x");
        let engine = Engine::start(fake.clone(), profile, Arc::clone(&live), sender);
        (engine, live, connected)
    }

    #[test]
    fn only_real_connections_are_reported() {
        let fake = Fake::default();
        let (mut engine, live, connected) = start_connected(&fake);
        let wait_time = Duration::from_secs(5);
        connected.recv_timeout(wait_time).expect("the first one");

        // Another kind of output starts a new session.
        let mut profile = Profile::xbox360("y");
        profile.output = OutputKind::DualShock4;
        engine.apply(profile);
        fake.wait_for("DualShock4 A");

        let unplug = |time| {
            fake.unplugged.store(true, Ordering::Relaxed);
            wait(|| live.get().input.is_none(), "disconnect");
            thread::sleep(time);
            fake.unplugged.store(false, Ordering::Relaxed);
            wait(|| live.get().input.is_some(), "input");
        };
        unplug(Duration::ZERO);
        thread::sleep(Duration::from_millis(50));
        assert_eq!(connected.try_recv(), Err(TryRecvError::Empty));

        unplug(MIN_ABSENCE);
        connected.recv_timeout(wait_time).expect("the second one");
        engine.stop();
        assert_eq!(connected.try_recv(), Err(TryRecvError::Disconnected));
    }

    #[test]
    fn a_new_profile_works_at_once() {
        let fake = Fake::default();
        let (engine, _live) = start(&fake);
        fake.wait_for("Xbox360 A");
        let mut profile = Profile::xbox360("y");
        let cross = profile
            .buttons
            .get_mut(&ds3_core::input::Button::Cross)
            .unwrap();
        cross.digital = Some(PadButton::B);
        profile.leds = Leds::Custom([false, false, false, true]);
        engine.apply(profile);
        fake.wait_for("Xbox360 B");
        fake.wait_for("leds [false, false, false, true]");
    }

    #[test]
    fn an_animation_runs_and_goes_on_during_the_rumble_test() {
        let fake = Fake::default();
        let (engine, _live) = start(&fake);
        let mut profile = Profile::xbox360("y");
        profile.leds = Leds::Animation(LedAnimation {
            effect: LedEffect::Blink,
            speed: LedSpeed::Fast,
        });
        let rumble = profile.rumble;
        engine.apply(profile);
        fake.wait_for("leds [true, true, true, true]");
        engine.test_rumble(rumble);
        fake.wait_for("rumble 0 0");
        let log = fake.log.lock().unwrap();
        let start = log.iter().position(|l| l.starts_with("rumble")).unwrap();
        let end = log.iter().position(|l| l == "rumble 0 0").unwrap();
        let steps = log[start..end].iter().filter(|l| l.starts_with("leds"));
        assert!(steps.count() >= 2, "{log:?}");
    }

    #[test]
    fn changing_the_output_releases_and_replaces_the_pad() {
        let fake = Fake::default();
        let (engine, _live) = start(&fake);
        fake.wait_for("Xbox360 A");
        let mut profile = Profile::xbox360("y");
        profile.output = OutputKind::DualShock4;
        engine.apply(profile);
        fake.wait_for("DualShock4 A");
        let log = fake.log.lock().unwrap();
        let at = |line: &str| log.iter().position(|l| l == line).unwrap();
        assert!(at("Xbox360 released") < at("Xbox360 removed"));
        assert!(at("Xbox360 removed") < at("DualShock4 A"));
    }

    #[test]
    fn a_missing_bus_is_reported_and_input_stays_visible() {
        let fake = Fake::default();
        fake.no_bus.store(true, Ordering::Relaxed);
        let (_engine, live) = start(&fake);
        wait(|| live.get().output_error.is_some(), "error");
        wait(|| live.get().input.is_some(), "input");
        fake.no_bus.store(false, Ordering::Relaxed);
        fake.wait_for("Xbox360 A");
        assert_eq!(live.get().output_error, None);
    }

    #[test]
    fn unplugging_clears_the_view_and_returning_restores_it() {
        let fake = Fake::default();
        let (_engine, live) = start(&fake);
        wait(|| live.get().input.is_some(), "input");
        fake.unplugged.store(true, Ordering::Relaxed);
        wait(|| live.get().input.is_none(), "disconnect");
        assert_eq!(live.get().pad, PadState::default());
        fake.unplugged.store(false, Ordering::Relaxed);
        wait(|| live.get().input.is_some(), "input");
    }

    #[test]
    fn stopping_releases_everything() {
        let fake = Fake::default();
        let (mut engine, _live) = start(&fake);
        fake.wait_for("Xbox360 A");
        engine.stop();
        let log = fake.log.lock().unwrap();
        for line in ["Xbox360 released", "Xbox360 removed", "rumble 0 0"] {
            assert!(log.iter().any(|l| l == line), "{line}");
        }
    }

    #[test]
    fn rumble_test_uses_the_given_strength_and_ends() {
        let fake = Fake::default();
        let (engine, _live) = start(&fake);
        engine.test_rumble(Rumble {
            enabled: true,
            left: 100,
            right: 0,
        });
        fake.wait_for("rumble 150 0");
        fake.wait_for("rumble 0 0");
    }
}
