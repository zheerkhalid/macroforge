//! The real clipboard code and real commands, without touching the user's
//! clipboard: the clipboard test moves this process to a window station of
//! its own, which has a clipboard of its own.

use macroforge::win::clip;
use macroforge::win::real::run_command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::core::PCWSTR;
use windows::Win32::System::StationsAndDesktops::{CreateWindowStationW, SetProcessWindowStation};

#[test]
fn the_clipboard_is_put_back_with_everything_on_it() {
    // SAFETY: a new, unnamed window station for this test process only.
    unsafe {
        let Ok(station) = CreateWindowStationW(PCWSTR::null(), 0, 0x37F, None) else {
            println!("skipped: no window station");
            return;
        };
        SetProcessWindowStation(station).expect("station");
    }
    assert_eq!(clip::get_text(), None, "a clipboard of our own, and empty");
    clip::set_text("before \u{633}").unwrap();
    let mut saved = clip::save();
    assert_eq!(saved.0.iter().filter(|f| f.0 == 13).count(), 1);
    // A picture next to the text: a 1 x 1 bitmap (header and one pixel).
    let mut dib = vec![0u8; 44];
    dib[0] = 40;
    dib[4] = 1;
    dib[8] = 1;
    dib[12] = 1;
    dib[14] = 32;
    dib[40] = 0xAB;
    saved.0.push((8, dib.clone()));
    clip::restore(&saved).unwrap();
    let with_picture = clip::save();
    clip::set_passing("for a moment").unwrap();
    assert_eq!(clip::get_text().as_deref(), Some("for a moment"));
    clip::restore(&with_picture).unwrap();
    assert_eq!(clip::get_text().as_deref(), Some("before \u{633}"));
    let back = clip::save();
    let pic = &back.0.iter().find(|f| f.0 == 8).expect("the picture").1;
    assert_eq!(&pic[..44], &dib[..]);
    clip::restore(&Default::default()).unwrap();
    assert_eq!(clip::get_text(), None);
}

#[test]
fn commands_give_their_output_and_stop_with_what_they_started() {
    let go = AtomicBool::new(false);
    assert_eq!(run_command("echo hi", false, true, &go).unwrap().trim(), "hi");
    assert!(run_command("exit /b 3", false, true, &go).unwrap_err().contains('3'));
    // A program left in the background does not hold the macro up.
    let t = Instant::now();
    let out = run_command("start /b ping -n 8 127.0.0.1 >nul 2>&1 & start /b ping -n 5 127.0.0.1 & echo done", false, true, &go).unwrap();
    assert!(out.contains("done"), "{out}");
    assert!(t.elapsed() < Duration::from_secs(4), "{:?}", t.elapsed());
    // Stopped while a program it started is running.
    let stop = Arc::new(AtomicBool::new(false));
    let s2 = stop.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(400));
        s2.store(true, Ordering::SeqCst);
    });
    let t = Instant::now();
    assert_eq!(run_command("ping -n 20 127.0.0.1", false, true, &stop), Err("Stopped".into()));
    assert!(t.elapsed() < Duration::from_secs(3));
}
