#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod acts;
mod app;
mod app_motion;
mod arrange;
mod calculator;
mod clips;
mod clock;
mod desktops;
mod drop;
mod features;
mod glide;
mod guard;
mod icons;
mod input;
mod install;
mod jobs;
mod layout;
mod lyrics;
mod music;
mod overlay;
mod pick;
mod render;
mod search;
mod session;
mod shelf;
mod spaces;
mod state;
mod surface;
mod take;
mod ui;
mod uia;
mod update;
mod views;
mod win;

use smooth_platform::{taskbar, util};
use std::time::{Duration, Instant};
use windows::Win32::System::Console::{AttachConsole, ATTACH_PARENT_PROCESS};
use windows::Win32::UI::HiDpi::*;

const HELP: &str = "smooth [option]
  (nothing)     start, or open the settings of the running copy
  --try         start beside the Windows taskbar: nothing is hidden, no keys are taken
  --quit        end the running copy
  --restore     bring the Windows taskbar back
  --install     copy to your programs, with a shortcut
  --uninstall   remove that copy
  --version";

/// How long to wait for Explorer where there is nothing else to do.
const PATIENCE: Duration = Duration::from_secs(2);

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let arg = |i: usize| args.get(i).map_or("", |s| s.as_str());
    let first = arg(0);
    if matches!(first, "--render" | "--help" | "-h" | "/?" | "--version") {
        // A program without a console can still write to the one it was started from.
        let _ = unsafe { AttachConsole(ATTACH_PARENT_PROCESS) };
    }
    let end = |r: windows::core::Result<()>| {
        if let Err(e) = r {
            install::failed(&e);
            std::process::exit(1);
        }
    };
    let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    smooth_core::i18n::set_language(util::system_look().language);
    match first {
        "" | "--try" | "--settings" => run(first == "--try", first == "--settings"),
        "--desktop-wallpaper" => {
            if args.len() != 2 || !desktops::set_picture(arg(1)) {
                std::process::exit(2);
            }
        }
        "--shell-companion" => {
            let pid = arg(1).parse().unwrap_or(0);
            if !guard::follow_files(pid) {
                std::process::exit(2);
            }
            COMPANION.store(true, std::sync::atomic::Ordering::Relaxed);
            run(false, false);
        }
        "--render" => {
            if let Err(e) = render::run(&args[1..]) {
                eprintln!("{e}");
                std::process::exit(1);
            }
        }
        "--guard" => guard::detach(arg(1).parse().unwrap_or(0)),
        "--watch" => guard::watch(arg(1).parse().unwrap_or(0)),
        "--handover" => update::hand_over(arg(1).parse().unwrap_or(0), arg(2), &args[3.min(args.len())..]),
        "--restore" => taskbar::restore(),
        "--quit" => {
            // Come back only when it is gone, so that whatever follows can start a new one.
            if let Some(pid) = win::call(win::Call::Quit) {
                guard::ended(pid, Duration::from_secs(10));
            }
        }
        "--install" => end(install::install()),
        "--uninstall" => end(install::uninstall()),
        "--claude-statusline" => install::claude_line(),
        "--version" => println!("{} {}", smooth_core::APP, env!("CARGO_PKG_VERSION")),
        "--help" | "-h" | "/?" => println!("{HELP}"),
        other => {
            eprintln!("unknown option: {other}\n{HELP}");
            std::process::exit(2);
        }
    }
}

static COMPANION: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
pub fn companion() -> bool {
    COMPANION.load(std::sync::atomic::Ordering::Relaxed)
}
pub fn is_files(path: &str) -> bool {
    const SUFFIX: &str = r"\rustyfiles\current\rustyfiles.exe";
    path.get(path.len().saturating_sub(SUFFIX.len())..).is_some_and(|tail| tail.eq_ignore_ascii_case(SUFFIX))
}

#[test]
fn installed_file_browser_has_its_own_switcher_icon() {
    assert!(is_files(r"C:\Programs\Rustyfiles\current\RustyFiles.exe"));
    assert!(!is_files(r"C:\Other\rustyfiles.exe"));
    assert!(!is_files("Explorer"));
}

pub fn files() -> Option<std::path::PathBuf> {
    let dir = std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join(r"Programs\rustyfiles\current");
    let exe = dir.join("rustyfiles.exe");
    (exe.is_file() && dir.join("smooth-companion").is_file()).then_some(exe)
}

fn run(trial: bool, settings: bool) {
    let since = Instant::now();
    while !guard::alone() {
        if companion() || (!settings && win::guarded()) {
            return;
        }
        // The other copy may be about to end. Then this one takes its place.
        match win::call(win::Call::Show) {
            Some(pid) if !guard::ended(pid, Duration::from_millis(1500)) => return,
            _ if since.elapsed() > Duration::from_secs(5) => return,
            _ => std::thread::sleep(Duration::from_millis(50)),
        }
    }
    let var = |k: &str| std::env::var(k).ok();
    let screens = var("SMOOTH_SCREEN").map_or(0, |s| s.split(',').filter_map(|n| n.trim().parse::<u32>().ok()).filter(|n| *n < 32).fold(0, |bits, n| bits | 1 << n));
    let how = app::Run { trial, hands_off: var("SMOOTH_TEST").is_some(), screens };
    if !trial && !companion() {
        // A copy that did not end properly may have left the taskbar hidden.
        taskbar::give_back(PATIENCE);
        guard::start();
    }
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |p| {
        let text = format!("{} {}\n{p}\n{}\n", smooth_core::APP, env!("CARGO_PKG_VERSION"), std::backtrace::Backtrace::force_capture());
        let _ = std::fs::write(util::data_dir().join("crash.txt"), text);
        before(p);
    }));
    match std::panic::catch_unwind(|| app::start(how)) {
        Ok(Ok(())) => {}
        Ok(Err(e)) => {
            if !companion() {
                taskbar::give_back(PATIENCE);
            }
            install::failed(&e);
            std::process::exit(1);
        }
        Err(_) => {
            if !companion() {
                taskbar::give_back(PATIENCE);
            }
            std::process::exit(guard::PANIC as i32);
        }
    }
}
