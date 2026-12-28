# Native desktop overview

[Mission Control](MISSION-CONTROL.md) is available under Settings → Shortcuts → Win+Tab. The WacOS layout now spans the full area of each display independently of dock placement. Live previews spring out and back on their home displays. The top strip reads Windows desktop order, names, wallpaper paths and window assignments. The roadmap below tracks verification and follow-up work.

## Current implementation

Merged from feature/mission-control. Windows 11 build 26300.10253 passed native ID and name reads, temporary desktop creation, Unicode rename, independent readback, empty desktop removal and a check that existing desktop names, order and active ID were preserved. The compositor test uses a temporary native preview. The strip uses desktop wallpaper and window previews with per-display layouts. The desktop-provider and desktop-move branches add change notifications and guarded actions. Wider version coverage remains a release check.

## Other references

| Project | Relevant behavior | Integration decision |
| --- | --- | --- |
| [WinDeck](https://github.com/akirousnow/windeck) | Rust and GPUI overview, top desktop capsules, native desktop switching, Alt+Q. Its documented rename action is for soft spaces. | Alternative visual reference. Native rename round trips still need verification. No code import. |
| [WinSpaces](https://github.com/izantech/winspaces) | Win+Tab overview, live previews, drag between spaces and independent monitor layouts. | Study the interactions. Separate spaces would diverge from Windows Task View. |
| [Renku Mission Control](https://github.com/ltouati/RenkuMissionControl) | Exposé-style arrangement for another desktop environment. | Compare layout behavior on uneven windows. |
| [VirtualDesktopAccessor](https://github.com/Ciantic/VirtualDesktopAccessor) and [winvd](https://docs.rs/winvd/latest/winvd/) | Rust API for native desktop [names](https://docs.rs/winvd/latest/winvd/struct.Desktop.html) and [events](https://docs.rs/winvd/latest/winvd/enum.DesktopEvent.html). | Prototype behind an isolated, version-gated adapter. These undocumented interfaces can change with Windows builds. |

The public [IVirtualDesktopManager](https://learn.microsoft.com/en-us/windows/win32/api/shobjidl_core/nn-shobjidl_core-ivirtualdesktopmanager) supports membership, desktop IDs and moving windows. It lacks desktop naming and enumeration. Keep Windows authoritative and never write desktop registry values. Retain the existing Smooth compositor and thumbnail stack.

## Follow-up branches and release checks

- [x] **Desktop provider.** The worker subscribes to native desktop events and reads new snapshots by GUID. Group notifications for up to 75 ms. During service loss, clear the shortcut and reject mutations. An Explorer process change or TaskbarCreated notification reconnects the listener. Tested against native create, rename and removal on this PC. Simulated shell loss and replacement separately.
- [x] **Overview.** Full-display spread, wallpaper picker, live previews, fallback titles and app icons, spring transitions and reduced motion shipped on feature/mission-control.
- [x] **Navigation.** Desktop selection, window activation, arrows, Enter, Escape and opt-in Win+Tab use the native snapshot. The normal shortcut needs available desktop data.
- [x] **Rename.** Use F2 on the current desktop or the pencil on a specific desktop. Commit by ID and check the prior name, reread after writing and cancel stale drafts. Tested Unicode, independent readback and clearing to the Windows default.
- [x] **Move and removal.** Check source window, pinned state and destination before a move. The × action is limited to inactive desktops with no detected app windows. Confirm explicitly, recheck the fallback and destination immediately before asking Windows to remove it. The native test used only its own empty desktop.

### Remaining verification

- [ ] Exercise a real Explorer restart, forced exit, re-login, lock and secure desktop fallback. Check additional Windows builds, including stable releases.
- [ ] Compare Task View and Smooth during external reorder and rename, check keyboard focus on protected and elevated apps, and verify pinned apps, mixed-DPI displays and remote sessions.

## Release gate

Exercise zero windows, multiple monitors, rapid reentry, inaccessible windows and Explorer restart. Compare the strip against Task View before and after rename, switching, reordering and a new login. Record build, adapter revision, latency and idle cost. Keep the shortcut off by default until native round trips and fallback pass. Do not substitute a private desktop database.
