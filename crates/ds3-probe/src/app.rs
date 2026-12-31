use std::io::Write;
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use std::{env, fs, thread};

use ds3_core::input::{Battery, Button, InputState};
use ds3_core::mapper::Mapper;
use ds3_core::profile::{OutputKind, Profile};
use ds3_core::session::{Event, InputSource, Poll, SILENCE_LIMIT, Session};
use ds3_driver::protocol::{Command, LedState};
use ds3_driver::{Commands, Connection, Reader};
use ds3_pad::{RumbleEvents, VigemPad};
use windows_sys::Win32::System::Console::SetConsoleCtrlHandler;
use windows_sys::Win32::System::Threading::{
    GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_HIGHEST,
};

const HELP: &str = "\
ds3-probe: проверка DualShock 3 без окна

  ds3-probe status                 что установлено и что подключено
  ds3-probe monitor                показывать нажатия
  ds3-probe rumble                 проверить вибрацию и светодиоды
  ds3-probe profile                напечатать стандартный профиль
  ds3-probe run [параметры]        работать как геймпад для игр
      --output xbox360|ds4         какой геймпад видит игра
      --profile файл.json          взять раскладку из файла

Остановить: Ctrl+C. В конце run показывает задержку и число переподключений.";

type Result<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;

static STOP: AtomicBool = AtomicBool::new(false);

pub fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = match args.as_slice() {
        ["status"] => status(),
        ["monitor"] => monitor(),
        ["rumble"] => rumble(),
        ["profile"] => {
            println!("{}", Profile::xbox360("Xbox 360").to_json());
            Ok(())
        }
        ["run", options @ ..] => run_options(options).and_then(run),
        _ => {
            println!("{HELP}");
            Ok(())
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("Ошибка: {error}");
            ExitCode::FAILURE
        }
    }
}

fn status() -> Result {
    match Connection::open() {
        Ok(connection) => {
            let slots: Vec<u32> = connection.occupied_slots().collect();
            println!("DsHidMini: работает, геймпадов: {}", slots.len());
            match connection.execute(Command::Ping) {
                Ok(()) => println!("Команды драйверу: проходят"),
                Err(error) => println!("Команды драйверу: {error}"),
            }
        }
        Err(error) => println!("DsHidMini: не отвечает или геймпад не подключён ({error})"),
    }
    match VigemPad::plug(OutputKind::Xbox360) {
        Ok(_) => println!("ViGEmBus: работает, виртуальный геймпад создаётся"),
        Err(error) => println!("ViGEmBus: {error}"),
    }
    Ok(())
}

fn monitor() -> Result {
    handle_ctrl_c()?;
    println!("Жду геймпад. Остановить: Ctrl+C");
    let mut reader = Reader::new();
    let mut connected = false;
    let mut last_report = Instant::now();
    let mut last_line = String::new();
    while !stopped() {
        let mut poll = reader.poll(Duration::from_millis(100));
        if poll == Poll::Timeout && last_report.elapsed() >= SILENCE_LIMIT {
            reader.reset();
            poll = Poll::Gone;
        }
        match poll {
            Poll::Report(raw) => {
                last_report = Instant::now();
                let Some(input) = InputState::parse(&raw) else {
                    continue;
                };
                if !connected {
                    connected = true;
                    println!("\nПодключён, батарея: {}", battery(input.battery));
                }
                let line = describe(&input);
                if line != last_line {
                    print!("\r{line:<110}");
                    std::io::stdout().flush()?;
                    last_line = line;
                }
            }
            Poll::Gone if connected => {
                connected = false;
                println!("\nОтключён");
            }
            Poll::Gone | Poll::Timeout => {}
        }
    }
    println!();
    Ok(())
}

fn rumble() -> Result {
    handle_ctrl_c()?;
    let mut reader = Reader::new();
    wait_for_controller(&mut reader);
    let commands = reader.commands();
    for (name, left, right) in [("левый", 255, 0), ("правый", 0, 255)] {
        if stopped() {
            break;
        }
        println!("Мотор: {name}");
        commands.set_rumble(left, right)?;
        thread::sleep(Duration::from_millis(800));
        commands.set_rumble(0, 0)?;
        thread::sleep(Duration::from_millis(300));
    }
    for led in 0..4 {
        if stopped() {
            break;
        }
        println!("Светодиод: {}", led + 1);
        let on = std::array::from_fn(|i| i == led);
        commands.set_leds(LedState {
            on,
            flashing: false,
        })?;
        thread::sleep(Duration::from_millis(500));
    }
    Ok(())
}

fn run_options(options: &[&str]) -> Result<Profile> {
    let mut profile = Profile::xbox360("Xbox 360");
    let mut output = None;
    let mut rest = options;
    while let [option, value, tail @ ..] = rest {
        match (*option, *value) {
            ("--output", "xbox360") => output = Some(OutputKind::Xbox360),
            ("--output", "ds4") => output = Some(OutputKind::DualShock4),
            ("--profile", path) => {
                let json = fs::read_to_string(path)
                    .map_err(|error| format!("не удалось прочитать {path}: {error}"))?;
                profile = Profile::from_json(&json)?;
            }
            _ => return Err(format!("непонятный параметр: {option} {value}").into()),
        }
        rest = tail;
    }
    if let [option] = rest {
        return Err(format!("у параметра {option} нет значения").into());
    }
    if let Some(output) = output {
        profile.output = output;
    }
    Ok(profile)
}

fn run(profile: Profile) -> Result {
    handle_ctrl_c()?;
    println!("Жду геймпад. Остановить: Ctrl+C");
    let mut reader = Reader::new();
    wait_for_controller(&mut reader);
    if stopped() {
        return Ok(());
    }

    let commands = reader.commands();
    let pad = VigemPad::plug(profile.output)?;
    let events = pad.rumble_events()?;
    println!("Работает. Профиль: {}", profile.name);

    // SAFETY: the pseudo handle of the current thread is always valid.
    unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST) };

    let mut session = Session::new(reader, pad, Mapper::new(&profile));
    let mut latency = Latency::default();
    let mut connections = 0u32;

    thread::scope(|scope| {
        let forward = commands.clone();
        let rumble = profile.rumble;
        scope.spawn(move || forward_rumble(&events, &forward, rumble));

        while !stopped() {
            match session.step() {
                Event::Connected(input) => {
                    connections += 1;
                    println!(
                        "Подключён (раз: {connections}), батарея: {}",
                        battery(input.battery)
                    );
                    let commands = commands.clone();
                    let leds = LedState::from_profile(profile.leds, input.battery, Duration::ZERO);
                    // On its own thread: the input loop must not wait for it.
                    scope.spawn(move || report_error("светодиоды", commands.set_leds(leds)));
                }
                Event::Disconnected => println!("Отключён, кнопки отпущены"),
                Event::Input(_) | Event::None => {}
            }
            if let Some(time) = session.processing_time() {
                latency.add(time);
            }
        }
        session.release();
    });

    report_error("вибрация", commands.set_rumble(0, 0));
    println!("\nПереподключений: {}", connections.saturating_sub(1));
    latency.print();
    Ok(())
}

fn forward_rumble(events: &RumbleEvents, commands: &Commands, rumble: ds3_core::profile::Rumble) {
    let mut last = (0, 0);
    while !stopped() {
        let Ok(event) = events.next(Duration::from_millis(100)) else {
            return;
        };
        let Some((left, right)) = event else { continue };
        let strengths = rumble.scale(left, right);
        if strengths != last {
            last = strengths;
            report_error("вибрация", commands.set_rumble(strengths.0, strengths.1));
        }
    }
}

fn wait_for_controller(reader: &mut Reader) {
    while !stopped() {
        if matches!(reader.poll(Duration::from_millis(100)), Poll::Report(_)) {
            return;
        }
    }
}

fn describe(input: &InputState) -> String {
    let pressed: Vec<String> = Button::ALL
        .into_iter()
        .filter(|button| input.is_pressed(*button))
        .map(|button| {
            if button.has_pressure() {
                format!("{button:?} {:.0}%", input.pressure(button) * 100.0)
            } else {
                format!("{button:?}")
            }
        })
        .collect();
    // Rounded, otherwise sensor noise would redraw the line all the time.
    let [lx, ly, rx, ry] = input.sticks.map(|raw| raw / 8 * 8);
    let [x, y] = input.tilt();
    format!(
        "L {lx:3} {ly:3} | R {rx:3} {ry:3} | наклон {x:+.1} {y:+.1} | {}",
        pressed.join(", ")
    )
}

fn battery(battery: Battery) -> String {
    match battery {
        Battery::Level(level) => format!("{level} из 5"),
        Battery::Charging => "заряжается".into(),
        Battery::Charged => "заряжена".into(),
        Battery::Unknown => "неизвестно".into(),
    }
}

fn report_error(what: &str, result: std::result::Result<(), ds3_driver::DriverError>) {
    if let Err(error) = result {
        eprintln!("Не сработало ({what}): {error}");
    }
}

/// Histogram with 1 µs steps, so measuring needs no memory while running.
struct Latency {
    counts: Vec<u32>,
    total: u64,
    max: Duration,
    started: Instant,
}

impl Default for Latency {
    fn default() -> Self {
        Self {
            counts: vec![0; 10_000],
            total: 0,
            max: Duration::ZERO,
            started: Instant::now(),
        }
    }
}

impl Latency {
    fn add(&mut self, time: Duration) {
        let bucket = (time.as_micros() as usize).min(self.counts.len() - 1);
        self.counts[bucket] = self.counts[bucket].saturating_add(1);
        self.total += 1;
        self.max = self.max.max(time);
    }

    fn percentile(&self, percent: u64) -> usize {
        let wanted = (self.total * percent).div_ceil(100);
        let mut seen = 0;
        self.counts
            .iter()
            .position(|count| {
                seen += u64::from(*count);
                seen >= wanted
            })
            .unwrap_or(0)
    }

    fn print(&self) {
        if self.total == 0 {
            println!("Отчётов не было, задержку не измерить");
            return;
        }
        let rate = self.total as f64 / self.started.elapsed().as_secs_f64();
        println!("Отчётов: {} (в среднем {rate:.0} в секунду)", self.total);
        println!(
            "Обработка одного отчёта: половина до {} мкс, 99% до {} мкс, максимум {} мкс",
            self.percentile(50),
            self.percentile(99),
            self.max.as_micros()
        );
    }
}

fn stopped() -> bool {
    STOP.load(Ordering::Relaxed)
}

fn handle_ctrl_c() -> Result {
    unsafe extern "system" fn handler(_: u32) -> i32 {
        STOP.store(true, Ordering::Relaxed);
        1
    }
    // SAFETY: the handler only touches an atomic.
    if unsafe { SetConsoleCtrlHandler(Some(handler), 1) } == 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    Ok(())
}
