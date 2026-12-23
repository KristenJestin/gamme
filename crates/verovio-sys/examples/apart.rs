//! Temporary (#153): what engraving in a process of its own costs.
//!
//! `apart <gamme> <score>...` starts itself again and again, and says how long each takes.

use std::io::{Read as _, Write as _};
use std::process::{Command, Stdio};
use std::time::Instant;

use verovio_sys::ffi;

fn ms(since: Instant) -> f64 {
    since.elapsed().as_secs_f64() * 1e3
}

/// The child: an engraver that starts, engraves a score if it is given one, and writes what Gamme
/// takes from it.
fn child(resources: &str, score: Option<&str>) {
    let started = Instant::now();
    let mut toolkit = ffi::new_toolkit(false);
    let mut toolkit = toolkit.pin_mut();
    assert!(ffi::set_resource_path(toolkit.as_mut(), resources));
    assert!(ffi::set_options(
        toolkit.as_mut(),
        r#"{"pageWidth": 2200, "adjustPageHeight": true, "scale": 50, "breaks": "auto", "footer": "none"}"#
    ));
    let ready = ms(started);
    let mut out = Vec::new();
    if let Some(score) = score {
        let text = std::fs::read_to_string(score).unwrap();
        assert!(ffi::set_input_from(toolkit.as_mut(), "musicxml"));
        assert!(ffi::load_data(toolkit.as_mut(), &text).unwrap());
        for page in 1..=ffi::page_count(toolkit.as_mut()).unwrap() {
            out.extend(
                ffi::render_to_svg(toolkit.as_mut(), page, false)
                    .unwrap()
                    .into_bytes(),
            );
        }
        let map = ffi::render_to_timemap(toolkit.as_mut(), r#"{"includeMeasures": true}"#);
        out.extend(map.unwrap().into_bytes());
        out.extend(ffi::render_to_midi(toolkit.as_mut()).unwrap().into_bytes());
        out.extend(ffi::get_mei(toolkit.as_mut(), "{}").unwrap().into_bytes());
    }
    let status = std::fs::read_to_string("/proc/self/status").unwrap();
    let of = |name: &str| {
        let line = status.lines().find(|line| line.starts_with(name)).unwrap();
        line.split_whitespace().nth(1).unwrap().to_owned()
    };
    eprintln!(
        "{ready:.1} {:.1} {} {} {}",
        ms(started) - ready,
        of("VmHWM"),
        of("VmPeak"),
        out.len()
    );
    std::io::stdout().write_all(&out).unwrap();
}

/// How long the process took, seen from here, and what it said.
fn run(command: &mut Command) -> (f64, String) {
    let started = Instant::now();
    let mut child = command
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut out = Vec::new();
    child.stdout.take().unwrap().read_to_end(&mut out).unwrap();
    let mut said = String::new();
    child
        .stderr
        .take()
        .unwrap()
        .read_to_string(&mut said)
        .unwrap();
    assert!(child.wait().unwrap().success(), "{said}");
    (ms(started), said.trim().to_owned())
}

/// The middle one of many runs, and the longest.
fn often(name: &str, times: usize, command: impl Fn() -> Command) {
    let mut all: Vec<_> = (0..times).map(|_| run(&mut command())).collect();
    all.sort_by(|a, b| a.0.total_cmp(&b.0));
    let (middle, said) = &all[times / 2];
    println!(
        "APART {name}: {middle:.1} ms in all, {:.1} at most; ready, engraved (ms), resident, reserved (KiB), written (bytes): {said}",
        all[times - 1].0
    );
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|it| it == "child") {
        return child(&args[1], args.get(2).map(String::as_str));
    }
    let resources = std::env::temp_dir().join("apart-resources");
    std::fs::create_dir_all(&resources).unwrap();
    let started = Instant::now();
    verovio_sys::DATA.extract(&resources).unwrap();
    println!("APART resources unpacked: {:.1} ms", ms(started));
    let this = std::env::current_exe().unwrap();
    let child = |score: Option<&String>| {
        let mut command = Command::new(&this);
        command.arg("child").arg(&resources).args(score);
        command
    };
    often("gamme --version", 21, || {
        let mut command = Command::new(&args[0]);
        command.arg("--version");
        command
    });
    often("an engraver, no score", 21, || child(None));
    for score in &args[1..] {
        let name = score.rsplit('/').next().unwrap();
        often(name, 5, || child(Some(score)));
    }
}
