use super::*;
use windows::Win32::{
    Foundation::{HWND, LPARAM},
    System::{Com::*, Variant::VARIANT},
    UI::{
        Accessibility::*,
        WindowsAndMessaging::{EnumWindows, IsWindowVisible},
    },
};

const APPLE: &str = "AppleInc.AppleMusicWin_nzyj5cx40ttqa!App";

pub(super) fn apple(id: &str) -> bool {
    id.eq_ignore_ascii_case(APPLE)
}

fn apple_windows() -> Vec<HWND> {
    unsafe extern "system" fn add(h: HWND, l: LPARAM) -> BOOL {
        unsafe {
            if IsWindowVisible(h).as_bool() && crate::wins::process_aumid(crate::wins::pid(h)).is_some_and(|id| apple(&id)) {
                (*(l.0 as *mut Vec<HWND>)).push(h);
            }
        }
        true.into()
    }
    let mut windows = vec![];
    unsafe {
        let _ = EnumWindows(Some(add), LPARAM(&mut windows as *mut _ as isize));
    }
    windows
}

fn scrubber(duration: f64) -> Option<IUIAutomationRangeValuePattern> {
    unsafe {
        let ui: IUIAutomation2 = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER).ok()?;
        ui.SetAutoSetFocus(false).ok()?;
        ui.SetConnectionTimeout(500).ok()?;
        ui.SetTransactionTimeout(600).ok()?;
        let cond = ui.CreatePropertyCondition(UIA_AutomationIdPropertyId, &VARIANT::from("LCDScrubber")).ok()?;
        for hwnd in apple_windows() {
            let Ok(root) = ui.ElementFromHandle(hwnd) else { continue };
            let Ok(slider) = root.FindFirst(TreeScope_Descendants, &cond) else { continue };
            if slider.CurrentControlType().ok()? != UIA_SliderControlTypeId || !slider.CurrentIsEnabled().ok()?.as_bool() || slider.CurrentProcessId().ok()? as u32 != crate::wins::pid(hwnd) {
                continue;
            }
            let range = slider.GetCurrentPatternAs::<IUIAutomationRangeValuePattern>(UIA_RangeValuePatternId).ok()?;
            if !range.CurrentIsReadOnly().ok()?.as_bool() && range.CurrentMinimum().ok()? == 0. && (range.CurrentMaximum().ok()? - duration).abs() < 1.5 {
                return Some(range);
            }
        }
    }
    None
}
pub(super) fn send(s: &Session, track: &Track, seconds: f64) -> bool {
    if !track.can_seek || !seconds.is_finite() || track.duration <= 0. {
        return false;
    }
    let seconds = seconds.clamp(0., track.duration);
    if apple(&track.app) {
        if let Some(range) = scrubber(track.duration) {
            let result = unsafe { range.SetValue(seconds) };
            if result.is_ok() {
                return true;
            }
        }
    }
    if !s.GetPlaybackInfo().and_then(|i| i.Controls()).and_then(|c| c.IsPlaybackPositionEnabled()).unwrap_or(false) {
        return false;
    }
    s.GetTimelineProperties()
        .and_then(|line| line.StartTime())
        .and_then(|start| s.TryChangePlaybackPositionAsync(start.Duration.saturating_add((seconds * TICKS) as i64)))
        .and_then(|op| op.join())
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn apple_control_is_bound_to_the_packaged_player() {
        assert!(apple("AppleInc.AppleMusicWin_nzyj5cx40ttqa!App"));
        assert!(!apple("AppleMusic"));
        assert!(!apple("Browser!AppleMusic"));
    }
    #[test]
    #[ignore = "requires an active Apple Music track"]
    fn native_apple_scrubber() -> Result<()> {
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
            let m = Manager::RequestAsync()?.join()?;
            let s = m.GetSessions()?.into_iter().find(|s| s.SourceAppUserModelId().is_ok_and(|app| apple(&app.to_string()))).unwrap();
            let t = read(&s, 1, &Default::default(), 1)?;
            let slider = scrubber(t.duration).unwrap();
            assert!((slider.CurrentValue()? - t.now()).abs() < 1.5);
            assert!(scrubber(t.duration + 5.).is_none());
            Ok(())
        }
    }

    #[test]
    #[ignore = "moves playback on an active Apple Music session and restores it"]
    fn native_player_seek_round_trip() -> Result<()> {
        use std::{sync::mpsc, time::Duration};
        if std::env::var("SMOOTH_TEST_APPLE_SEEK").as_deref() != Ok("restore") {
            return Ok(());
        }
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        }
        let m = Manager::RequestAsync()?.join()?;
        let s = m.GetSessions()?.into_iter().find(|s| s.SourceAppUserModelId().is_ok_and(|app| apple(&app.to_string()))).unwrap();
        let (tx, rx) = mpsc::channel();
        let cmd = start(
            Arc::new(move |t| {
                let _ = tx.send(t);
            }),
            Arc::new(|_| {}),
        );
        let original = rx.recv_timeout(Duration::from_secs(4)).unwrap().unwrap();
        assert!(apple(&original.app) && original.can_seek);
        let range = scrubber(original.duration).unwrap();
        let saved = unsafe { range.CurrentValue()? };
        assert!(original.duration - saved > 6. && (saved - original.now()).abs() < 1.5);
        let target = if saved > 13. { saved - 10. } else { saved + 10. };
        let check = |seconds: f64| {
            if cmd.send(Cmd::Seek(original.key, seconds)).is_err() {
                return false;
            }
            let until = Instant::now() + Duration::from_secs(2);
            while Instant::now() < until {
                let Ok(Some(t)) = rx.recv_timeout(Duration::from_millis(180)) else { continue };
                if t.key != original.key || t.title != original.title {
                    return false;
                }
                let Ok(player) = (unsafe { range.CurrentValue() }) else { return false };
                let Ok(native) = read(&s, original.key, &Default::default(), 1) else { return false };
                println!("target={seconds:.2} slider={player:.2} session={:.2} smooth={:.2} playing={}", native.now(), t.now(), t.playing);
                if [player, native.now(), t.now()].iter().all(|v| (v - seconds).abs() < 1.5) && t.playing == original.playing {
                    return true;
                }
            }
            false
        };
        let moved = check(target);
        let same = s.TryGetMediaPropertiesAsync()?.join()?.Title()?.to_string() == original.title;
        let restored = same && check(saved);
        assert!(moved && restored);
        Ok(())
    }
}
