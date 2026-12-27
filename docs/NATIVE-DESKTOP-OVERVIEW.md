# Native desktop overview

[Mission Control](MISSION-CONTROL.md) is available under Settings → Shortcuts → Win+Tab. The WacOS layout now spans the full area of each display independently of dock placement. Live previews spring out and back on their home displays. The top strip reads Windows desktop order, names, wallpaper paths and window assignments. The roadmap below tracks verification and follow-up work.

## Current implementation

Merged from feature/mission-control. Windows 11 build 26300.10253 passed native ID and name reads, temporary desktop creation, Unicode rename, independent readback, empty desktop removal and a check that existing desktop names, order and active ID were preserved. The compositor test uses a temporary native preview. The strip uses desktop wallpaper and window previews with per-display layouts. Remaining work includes native change notifications and wider version coverage.

## Other references

| Project | Relevant behavior | Integration decision |
| --- | --- | --- |
| [WinDeck](https://github.com/akirousnow/windeck) | Rust and GPUI overview, top desktop capsules, native desktop switching, Alt+Q. Its documented rename action is for soft spaces. | Alternative visual reference. Native rename round trips still need verification. No code import. |
| [WinSpaces](https://github.com/izantech/winspaces) | Win+Tab overview, live previews, drag between spaces and independent monitor layouts. | Study the interactions. Separate spaces would diverge from Windows Task View. |
| [Renku Mission Control](https://github.com/ltouati/RenkuMissionControl) | Exposé-style arrangement for another desktop environment. | Compare layout behavior on uneven windows. |
| [VirtualDesktopAccessor](https://github.com/Ciantic/VirtualDesktopAccessor) and [winvd](https://docs.rs/winvd/latest/winvd/) | Rust API for native desktop [names](https://docs.rs/winvd/latest/winvd/struct.Desktop.html) and [events](https://docs.rs/winvd/latest/winvd/enum.DesktopEvent.html). | Prototype behind an isolated, version-gated adapter. These undocumented interfaces can change with Windows builds. |

The public [IVirtualDesktopManager](https://learn.microsoft.com/en-us/windows/win32/api/shobjidl_core/nn-shobjidl_core-ivirtualdesktopmanager) supports membership, desktop IDs and moving windows. It lacks desktop naming and enumeration. Keep Windows authoritative and never write desktop registry values. Retain the existing Smooth compositor and thumbnail stack.

## Follow-up branches and release checks

- [ ] **feature/desktop-provider** — Start read-only on a worker with COM initialized. Probe support on Windows 11 build 26300.10253 and supported stable builds. Enumerate by GUID, order, current desktop and native name, including unnamed defaults. Subscribe to desktop change, rename, create, delete and reorder, then reconcile with a fresh snapshot. Reconnect after Explorer restarts. Fail closed on unsupported versions or without Explorer.
- [ ] **feature/desktop-overview** — Begin behind a settings action. Reserve a top strip for desktop previews, active accent, names and a create control. Pack windows below, preserving aspect, relative positions and monitor affinity. Animate from source bounds using the switcher spring. Use one live DWM thumbnail per visible eligible window. Show a title and app icon when minimized, cloaked, protected or unavailable. Stop work while closed. Respect reduced motion.
- [ ] **feature/desktop-navigation** — Click a desktop to switch, click a window to activate it, use arrows and Enter for keyboard access. Escape restores focus. Offer opt-in Win+Tab only after a successful readiness check. Pass through on failure, lock, secure desktop, shutdown or when disabled. Test that Windows Task View still works after a crash.
- [ ] **feature/desktop-rename** — F2 or double-click edits the selected name. Enter commits to Windows by ID and rereads the result. Escape cancels. Reconcile external edits while typing, show errors inline, handle deletion and never silently update a different desktop. Verify Unicode and default-name reset both ways in Task View.
- [ ] **feature/desktop-move** — Add drag to a desktop, creation and explicit removal. Confirm focus, pinned windows, elevated apps, last-desktop behavior, remote sessions and mixed DPI. Defer mutations if the provider cannot verify the destination.

## Release gate

Exercise zero windows, multiple monitors, rapid reentry, inaccessible windows and Explorer restart. Compare the strip against Task View before and after rename, switching, reordering and a new login. Record build, adapter revision, latency and idle cost. Keep the shortcut off by default until native round trips and fallback pass. Do not substitute a private desktop database.
