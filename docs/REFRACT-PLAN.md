# Smooth UI · Windows that move together

**Smooth desktop roadmap** · Baseline Smooth 0.6.0

Smooth owns desktop controls. Rustyfiles remains the file manager. Preserve the current sign-in shell, native Windows shortcuts, Explorer recovery, existing pins, app close controls and file associations.

## 1. Window management

Drag windows directly. Settings → Bar → Window management contains the switches.

| Gesture | Result |
| --- | --- |
| Drag a title bar | Wait for maximized windows to restore. Check the Windows caption hit and move loop before taking over. Spring toward 78% of the dimensions, subject to minimum size, keeping the grip under the pointer. Resize borders remain native. |
| Reach the left or right edge, a corner or top center | Spring open a tinted glass half, quarter or fill. Tolerate up to 32 DIP across the seam. Release to land with an 8 DIP gap. A free drop restores the pre-snap dimensions even after consecutive snaps. |
| Snap on a portrait display | Either side edge selects the upper or lower half by pointer height. The top and bottom edges select the corresponding half. Corners still select quarters. Displays without a dock get a temporary drag surface and use the Windows work area. |
| Hold Alt while dragging a title bar | Enter tiling even with edge snapping off. With three or more windows, approach any screen edge to select Desk, Centre and rails or Rows for this drag. The zones run left to right across the top and bottom, and top to bottom along either side. The closest zone within reach wins. Pull away from the edge to keep the layout and target the nearest pane. Move across panes to swap. Pull inward to grow your pane or outward to shrink it. Pairs split from one third to two thirds on either side, or from top to bottom on portrait displays. Window minimum sizes take precedence. Drop to commit. Esc restores the preview. Include covered and maximized apps on the destination screen, leaving minimized windows alone. |
| Hold Shift before starting | Keep Windows behavior. Shift during Smooth movement suppresses the target. Esc cancels. |
| Drag an app preview | Use the same seven zones. Maximized and minimized previews can restore into a zone. Return to the bar to cancel. |
| Quick settings → Tiling | Pick a display and click Desk, Centre and rails, or Rows. Give the last focused eligible window on that display the largest pane. Adjust splits to respect minimum sizes. Resolve equal areas by proximity and remember the preset for Alt-drag. Opening and closing apps leaves placements alone. |
| Resize a shared edge | Drag a native inside border. One spring drives both sides of the joint, constrained by the minimum sizes of all connected windows. Slow windows receive the latest divider position as they respond during the drag. |

### Implementation

- [x] **A · Direct snapping.** [Title drags](../crates/shell/src/arrange.rs) and preview drops share the [glide controller](../crates/shell/src/glide.rs) and [snap zones](../crates/core/src/layout.rs).
- [x] **B · Solve groups.** The [layout solver](../crates/core/src/arrange.rs) transposes two through six panes for portrait displays. Larger groups use a balanced grid. Try alternate layouts for minimum-size constraints, then fit as many as possible.
- [x] **C · On-demand tiling.** Preview placement during Alt-drag or apply once from Quick settings. No background reflow or separate enable switch.
- [x] **D · Additional states.** Restore eligible maximized peers on demand and put them back on cancellation. Physical disconnect testing remains below.
- [x] **E · Workspace recall.** Use the existing spring and reduced motion preference to restore Saved Spaces. Verify final placements against native bounds.
- [x] **App transitions.** [Reversible dock motion and safe icon feedback](#reversible-app-motion).

**Verification.** Run `cargo +1.98.1 test --locked --profile fast -p smooth-shell native_open_close_and_drag -- --ignored --nocapture` for two cross-process fixtures. Run the same command with `real_window_glides_to_a_zone` for compositor and placement checks, including maximized and minimized preview destinations. Render `--render layouts` and `--render layouts-portrait` for the selector. Test title bar input separately on a temporary foreground window. Never move personal windows during verification.

### Motion contract

| Situation | Initial choice | Why |
| --- | --- | --- |
| Released preview, tile, swap, restore layout | `Motion::follow()` · ω 22, ζ 0.82 at Normal | Already used for things finding their place. Apply to position, with restrained travel near screen edges. |
| Expanding controls | `Motion::panel()` · 15, 0.78 | Keep Smooth’s familiar opening gesture. |
| Shrink, dismiss or reduce a tile size | `Motion::retreat()` · 19, 1.0 | Land cleanly without bouncing through a neighbor or violating minimum size. |
| New target during motion | `Animated::go` on the existing tracks | Carry current position and velocity forward. Rebase on measured bounds if the app has diverged. |
| Calm, speed, or animations off | Existing Calm and Relaxed / Normal / Snappy preferences, plus an Off override | Honor Windows reduced motion immediately. Commit once without intermediate frames. |

Use desktop pixels for native placement and monitor-relative DIPs for user settings. Animate shared tile boundaries once and round the result once. Allocate residual pixels deterministically. Clamp outer edges, sizes and overshoot. Swapping paths may cross briefly. Final tiles must neither overlap nor leave accidental seams.

### Where it belongs in this fork

| Existing owner | Planned change |
| --- | --- |
| [Shell input](../crates/shell/src/input.rs) and [overlay](../crates/shell/src/overlay.rs) | Preview drops use the glide controller for eligible windows and direct placement for fallback. Keep the original drag cancellation and hands-off policy. Activate once only for explicit foreground drops. Group arrangements preserve focus. |
| [Motion](../crates/motion/src/lib.rs) and [core layout](../crates/core/src/layout.rs) | Reuse the analytical springs and the existing landing constraints. Add a pure arrangement module for eligibility inputs, slots, gaps, swaps, stable ordering and undo. Keep Windows handles outside the solver. |
| [Window platform](../crates/platform/src/wins.rs) | Extend `Landing` so drops and calculated rectangles share the visible-frame versus invisible-border conversion. Separate intermediate movement from final placement. Keep the existing DPI correction and show-state handling out of the frame loop. |
| [Shell loop](../crates/shell/src/app.rs) and [thumbnails](../crates/compose/src/thumbs.rs) | Own active transitions, redraw requests and cleanup in the shell. Use compositor visuals for glass and previews. Never treat a thumbnail as the moved window. |
| [Config](../crates/core/src/config.rs), [keys](../crates/platform/src/keys.rs), [settings](../crates/shell/src/views/settings.rs) and [translations](../crates/core/src/pl.txt) | Add opt-in controls, per-app exclusions, remapping, Restore layout and Off. Preserve old configs and AltGr input. Expose actions to keyboard, screen reader and Polish users. |

### Native movement experiment

Smooth’s compositor moves its own visuals. A live [DWM thumbnail](https://learn.microsoft.com/en-us/windows/win32/dwm/thumbnail-ovw) shows another window’s content. Its hit area and actual placement still belong to that app. Test the following narrow exception to the compositor rule in [DESIGN.md](DESIGN.md) before expanding it.

1. Read the current visible frame, normal placement, show state, monitor work area and DPI. Exclude Smooth, shell surfaces, cloaked or off-desktop windows, owned dialogs, tools, fullscreen games, minimized windows, elevated or unresponsive apps. Leave fixed-size windows out of tiling. Check window identity against process and creation time before applying or restoring.
2. Sample with a monotonic clock on active frames only. Use a bounded, latest-target-only queue. For plain translation, try [SetWindowPos](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-setwindowpos) with no activation, no Z-order changes and no resizing. Do not block the shell on a foreign message loop. Limit pending requests per window and drop stale frames. The existing 50 ms foreground movement notification throttle is unsuitable as a frame clock.
3. Compare live resizing against a spring-animated outline followed by one real resize. Keep the latter for expensive redraws, lost frames or incompatible apps. Avoid duplicate images, hiding windows, process injection and OS-wide animation changes. A fallback preview must be identified as such in test results.
4. Cancel on native move/size start, user override, destroyed handle, display change or ignored requests. Distinguish self-generated movement events from user intent. Recheck the final visible frame and allow one bounded correction, never an endless fight with the app. Release drag timers and thumbnails on exit.
5. Maintain a small, expiring undo record for the current session, without titles or document paths. Offer recovery after an interrupted batch only for a verified match. Never auto-restore over subsequent user changes. Disabling the feature releases its keys immediately and leaves normal Windows movement usable.

### Release checks for window management

- [x] **Geometry.** Test 0, 1, 2, 3, 4 and 9 windows, unequal minimum sizes, odd pixel widths, negative monitor origins, portrait and ultrawide screens, 100–200% scaling, top and bottom bars, auto-hide and reserved work areas. Subtract the bar only if the work area does not already reserve it.
- [x] **Motion.** Test reversal at multiple timestamps, missed frames, speed changes, zero animation, exact final placement and no extra work after settling. Target ≤1 physical pixel of final visible-edge error for cooperative windows. Record actual results and explicit exceptions.
- [ ] **Real Windows.** Use task-owned test windows first. Test sequentially with a simple editor, browser, rustyfiles and a heavy redraw app. Check native Snap, Win+arrows, Alt+Tab, independent windows from one app, focus, typing, manual interruption, an app closing during a swap and a monitor disconnect. Never tile the user’s whole live session during QA.
- [ ] **Performance.** Compare idle CPU before and after. Record frame intervals, outstanding requests and settle time for one and four windows at the available refresh rates. Aim for one placement at most per display frame per window, no accumulating requests and zero idle animation ticks. Mark untested hardware explicitly.
- [x] **Delivery.** Rust 1.98.1 formatting, strict workspace Clippy and 300 automated tests passed. The isolated trial exited normally. Light, dark and Polish settings renders came from the installed executable. Its hash matched the tested release and the previous executable was verified for rollback.
- [ ] **Live bindings.** Verify actual bindings separately in a controlled normal session. The isolated trial does not take hotkeys.
- [ ] **Recovery.** Test disabling mid-animation and forced termination of a disposable instance. Verify the existing taskbar recovery path independently. Keep the prior fork executable and config for rollback. `smooth --restore` recovers the native taskbar. Preserve the sign-in shell.

The native two-window fixture checks exact final rectangles after drags, consecutive snaps, tiling and restoring two instances from the same process in reverse enumeration order. Geometry tests cover 0–9 windows, different minimums, top and bottom bars, zero or already-reserved bands, portrait and ultrawide layouts, and scales from 100% through 200%. Motion tests change speed at five timestamps, skip frames, check zero duration, bound outstanding requests and verify exact settling.

On Windows 11 build 26300.10253 the combined build passed the native spread, desktop snapshot, switcher reentry, one-window glide and two-window restore tests. The last run recorded 65 distinct placements on one window and 281 on the two-window test sequence with 21 distinct shrink frames. Final native bounds matched exactly. Two 15-second process CPU samples measured 0% before and 0.0043% after, normalized across logical processors. These short desktop samples are sensitive to timer resolution and other activity. They do not establish a performance difference. The four-window frame timing check remains open.

## 2. Workspaces and app transitions

- [x] [Mission Control and native desktop synchronization](NATIVE-DESKTOP-OVERVIEW.md) — native change events, rename conflict checks and reconnect logic. See its separate release checks.
- [x] [Saved Spaces](#saved-spaces) — nine named slots with explicit destinations, local storage and spring recall.
- [x] [Resume previous session](#resume-previous-session) — opt-in local snapshots and explicit restore.
- [x] [Reversible app motion](#reversible-app-motion) — interruptible dock springs and icon feedback for confirmed launches and closes.
- [x] [Alt+Tab layouts](#alttab-layouts) — six views with shared selection, live previews and a native fallback.
- [x] [Features](#features) — one page for the bar, Start, notifications and reversible Windows controls.
- [x] [Search and calculator](#search-and-calculator) — filtered search, keyboard and keypad input, percentages, copy and reusable session history.
- [x] 3C · Music and volume. See [Music and volume](#music-and-volume).
- [x] 3D · Clock and activity. See [Clock and activity](#clock-and-activity).
- [ ] **Next milestone** — [5D · Standalone iMessage](#standalone-imessage-client). Verify a real connection, a private incoming alert and opening the correct client before starting 3E.
- [ ] **After iMessage** — [3E · Codes and notifications](#messaging-sources-for-3e). Plan for ArtCraft email as a later provider. Keep automatic copying opt-in.

### Saved Spaces

Press **Win+Tab** and open **Spaces** above the desktop thumbnails. The [Mission Control controls](MISSION-CONTROL.md#spaces) include capture, recall, management and drag assignment. For specific slots, folders and links, right-click the bar and choose **Saved Spaces**, or open **Settings → Saved Spaces**. Pick an empty number, name the layout, select up to nine restored, resizable windows and choose the primary window. Optional destinations accept existing local folders or HTTP(S) links. Add each one before saving. Switching numbers clears the unsaved draft. A dot marks each occupied slot. Open a saved number to recall it, or choose Delete twice to free the number. Windows Jump List shortcuts stay unchanged.

The diagram shows relative placement on each display. A recall targets the current Windows desktop. Smooth remembers process identity in memory, reuses the same live windows and uses a unique matching executable after a restart. A missing app requires a unique installed shortcut. Launches are sequential with a six-second window discovery limit per app. Two browser windows are safe to reuse while their identities survive. If a match becomes ambiguous, Smooth reports it and leaves the windows alone. Unavailable monitors and incompatible window sizes also count as skipped. Explicit links and folders use the configured Windows handler and have no guaranteed window position.

Slots live in local settings. The saved fields include executable paths, display names, geometry and any destinations you enter in plain text. Do not enter secrets. Smooth never scrapes page addresses, document titles or launch arguments. Quiet mode pauses Smooth notifications until Resume, the next non-quiet recall or app exit. Cancel stops pending recall work and leaves already opened apps running. Layout selection stays paused during recall.

### Resume previous session

Enable **Settings → Saved Spaces → Resume previous session**. It starts off. Smooth keeps up to nine eligible, non-minimized app windows on the active Windows desktop. A three-second pause after window changes lets placement settle. A minute check catches missed events. Smooth stops sampling during Windows shutdown, so a last-second change might miss the snapshot.

At the next Windows sign-in, the bar offers **Restore** for 45 seconds. Nothing opens without a click. Dismiss with **×** or let the offer expire. **Win+Tab → Spaces → Previous session** and **Settings → Saved Spaces** retain manual restore. **Cancel** stops pending launches. **Forget** removes the previous layout. Switching the feature off clears both layouts and leaves all named slots intact.

The local file `previous-session.json` holds the sign-in time plus current and previous sets of executable paths, display identifiers and relative bounds. Smooth reads the [Windows logon time](https://learn.microsoft.com/en-us/windows/win32/api/wtsapi32/ns-wtsapi32-wtsinfow) so a shell restart in the same sign-in keeps both layouts. App paths may include a user name. The file contains no titles, document names from windows, command lines or URLs. Browser tabs and unsaved work depend on the app.

Recall uses the Saved Spaces coordinator. It reuses unambiguous windows, tries unique installed shortcuts sequentially and waits up to six seconds for each newly launched window. A maximized layout uses the work area. Incompatible windows, ambiguous matches and missing displays can yield partial results. Review the counts in Saved Spaces. No virtual desktops are created or switched.

**Verification** · Feature commit `a2711e7` on `feature/session-resume` builds on evaluation main `dd540b0`. The workspace suite, formatting, strict Clippy, a real Windows sign-in time read and the native two-window geometry fixture passed. Isolated snapshots simulated sign-in changes, dismissal, same-session restart, invalid data, forgetting and cleanup. A full sign-out and real application relaunch remain untested. Render the demo with `--render pill-session prompt.png`, `--render settings-spaces settings.png session` or `--render mission overview.png spaces=open session`. Screenshots are delivered in chat. The evaluation install retains the prior executable as `smooth-before-B871C87A62C3.exe`. Disable the feature before rolling back to clear its data.

### Reversible app motion

Click a single-window app in the dock again during minimize or restore to turn the genie effect around. The same live preview follows the return path from its current position and bend. Windows receives the restore at the end if focus and window identity still match. Multi-window apps keep their existing cycling controls.

When a dock launch produces one identifiable new window on the same display, its icon springs toward that window. For a regular close requested through Smooth, the icon travels back only after the window is gone. A prompt, disabled owner, timeout or uncertain match cancels the cue. The app owns its save dialog and native open and close behavior. Smooth never ends a process for an animation. Reduced motion skips these effects.

**Verification** · Feature commit `4cbdd51` on `feature/app-transitions` depends on the dock and shell integrations in evaluation main `d7ef797`. Formatting, strict Clippy, the workspace suite and three native compositor checks passed. Run `cargo test -p smooth-shell native_dock_reversal -- --ignored` in a signed-in Windows session. The fixture disables a disposable owner to simulate a save prompt and closes it normally afterward. A real unsaved document remains untested. Render sample frames with `--render dock-launch launch.png elapsed=75` and `--render dock-close close.png elapsed=86`. The prior evaluation binary is `smooth-before-23890566B89E.exe`.

### Alt+Tab layouts

Open **Settings → Shortcuts → Alt+Tab**. Choose Grid for equal cards, Carousel for a large current preview, Ribbon for a horizontal strip, List for compact rows, Spatial map for relative desktop positions or Stack for one large preview and the next few windows. Grid is the default. Turn off Alt+Tab to give the shortcut back to Windows without losing the layout.

With Alt held, press Tab or Shift+Tab to move through all windows. Press F6 to change and save the layout without losing the current selection or filter. Type to search, use 1–9 with an empty filter, release Alt to switch or press Escape to cancel. Arrows follow the window positions in Spatial map. Delete asks the selected window to close. The × button keeps the existing per-app End task or Close action shown in its tooltip.

The glass follows the bar material settings and reduced motion skips springs. Large sets page with the selection. Hover keeps preview positions stable. Spatial map samples window bounds once per opening and uses Grid if the previews would be too small for controls.

**Verification** · `feature/switcher-search` at `0156b70` builds on evaluation main `aefb397` for shared glass, motion and safe close handling. Run `cargo test -p smooth-shell switcher_reopens_during_its_spring -- --ignored` on a signed-in Windows desktop. This exercises all layouts with a real offscreen window. Use `--render switcher sample.png layout=carousel` for demo previews. The other layout values are `grid`, `ribbon`, `list`, `spatial` and `stack`. The prior evaluation executable is `smooth-before-F22AF8E5DF7C.exe`.

### Features

Open **Settings → Features** to control Start, the center pill, the switcher, Mission Control, snapping, alerts and individual islands. Hiding the pill pauses its alerts and volume controls without dropping its position. The notification list can keep receiving updates independently. Smooth suppresses repeated title and body pairs for four seconds. **Windows banners** opens the separate system settings to choose a single source for banners.

Choose **Windows defaults → Review**. In a standalone session, Apply returns the taskbar and shortcuts to Windows. Run Smooth again to reopen Settings. In a rustyfiles shell session the dock and Start stay available. **Desktop shell** opens the separate shell preferences in rustyfiles. Review never changes sign-in. **Undo** restores affected switches until Smooth restarts. Pins, island order and saved layouts remain intact.

**Verification** · `feature/bar-panels` at `96a10e3` builds on evaluation main `385a92c` for the shell bridge, switcher and window controls. Run `cargo test -p smooth-shell native_pill_controls -- --ignored` on a signed-in Windows desktop for drag ownership, hidden surfaces and panel fallback. Use `--render settings-features sample.png companion mission` with optional `more` or `review` for sample views. The prior evaluation executable is `smooth-before-ED427C76D78B.exe`.

**Recovery checks** · In an isolated Explorer session, disable replacement while the cover timer is pending. Verify that a subsequent taskbar recreation leaves the original bar and auto-hide state intact. Exercise crash recovery with and without an available Explorer taskbar. Repeat after a Windows update. These checks remain outside the live companion test.

### Search and calculator

Open Start and type. Choose **All**, **Apps**, **Files** or **Settings** with the buttons or Ctrl+1 through Ctrl+4. Up and Down cycle across result pages. Settings includes Windows pages and Smooth preferences. File search uses the existing Windows index and respects the file search preference.

Select the calculator beside search, press Ctrl+K or type = in an empty field. A calculation in ordinary search also gives a live answer. Enter copies the answer and leaves the keypad ready. Press = to calculate without copying. Repeat = to apply the last operation again. For example, 80 + 15% gives 92 and 15% of 80 gives 12. Escape or Back restores the previous query.

Choose a history row to reuse its answer, or edit the expression with the pencil. Ans reuses the latest result. Clear removes all 32 possible history entries. AC resets only the input. The calculator works offline. History stays in memory until cleared or Smooth exits. Copied results are subject to your normal clipboard history settings.

**Verification** · `feature/search-calculator` at `933ceb4` builds on evaluation main `6fb3a06` for the shared glass, Start panel and shell controls. Run `cargo test -p smooth-shell native_pill_controls -- --ignored` on a signed-in Windows desktop to check the glass surfaces, keypad and history hit targets in both panel modes with normal and reduced motion. Use `--render calculator sample.png`, `search-math`, `search-settings`, `search-files` or `search-apps` for demo views. The prior evaluation executable is `smooth-before-C95CB8BE1C50.exe`.

### Music and volume

Open the media card in Home and choose Lyrics or Players. Select a player row to follow it, or use the separate transport controls on each row. Seeking depends on player support. Volume controls the output and individual Windows audio sessions. Scroll over an app in the dock to change its active session. Multiple matches open the mixer for a manual choice.

Lyrics are disabled by default. Enabling lookup sends the artist and title to [LRCLIB](https://lrclib.net/docs) while the Lyrics page is open. Smooth checks duration locally, follows the playback clock and discards stale replies. Turn off clears the result. An unanswered match can be retried manually.

### Clock and activity

Open Home and select the time. The clock follows the local 12- or 24-hour setting. Select Alarms and use + to add one. Click a time to edit or delete it. Click a wheel value, scroll or drag a column to adjust the time. Alarms support one-time, daily, weekday and weekend schedules. The alarm pill offers a nine-minute snooze and dismissal.

Timers shares one countdown with Home, Focus and the middle pill. The orange stopwatch in Home opens the picker. A preset sets the duration. Start runs it until completion, pause or cancellation, even with the panel closed. Timers are in memory. Saved alarms persist across launches. Smooth cannot wake a sleeping or powered-off PC. When it resumes checking local time, alarms up to ten minutes late can still alert. Older occurrences are skipped. The chime uses the Windows system sound and respects system audio settings.

The download arrow opens activity. Choose Sources to opt in per integration. Active records from running Edge, Chrome or Brave profiles come from the local Chromium downloads table. Browser updates depend on writes to that table and may lag. Steam reads local app manifests. qBittorrent requires an existing local Web UI that permits its incomplete-torrents request on 127.0.0.1 port 8080. Smooth sends no credentials. Keep authentication enabled. Other clients are unsupported.

The status ring opens the list. No percentage appears for unknown totals. Byte counters provide sampled speed and estimated time when possible. Pause status needs an explicit client flag. Completed transfers leave the list. Smooth keeps filenames in memory and saves only source preferences and alarm state.

For isolated checks run the clock, alarms, alarm-editor, timers, timer-running, alarm-ringing, downloads, download-sources and activity-bar scenes with the normal --render command. These use sample records. The Windows graphics test native_clock_actions checks controls in both themes. Source tests use fixtures and an in-memory database.

### Review order

Each milestone starts on its own branch from current upstream. Keep independent changes separate. Target a dependency branch for stacked reviews and document the base. Merge tested changes into the evaluation main branch.

| Work | Future branches in review order |
| --- | --- |
| Window state and motion | feature/window-states, feature/app-transitions |
| Workspaces | feature/saved-spaces, feature/session-resume |
| Switcher refinements | feature/switcher-search |
| 3A–3D | feature/bar-panels, feature/search-calculator, feature/music-volume, feature/clock-activity |
| 5D before 3E | Standalone client in its own repository, then feature/message-detection, then feature/notification-codes |
| 4A–4B | feature/notes, feature/calendar |
| 5A–5C | feature/calls, feature/phone, feature/mail |
| 6A–6D | feature/context-menus, feature/appearance, feature/cursors, feature/setup |

Build these on the same placement coordinator. A workspace is a named set of windows and launch targets. It does not replace Windows virtual desktops.

| Milestone | Scope | Acceptance |
| --- | --- | --- |
| Saved spaces | Capture selected apps, explicitly chosen web pages and folders, display-relative geometry, primary slot, optional quiet mode and a name. Offer a picker and nine assignable slots. | A Create space can put Blender on the left and two browser windows on the right. Reopening it reuses eligible instances and reports ambiguous or missing targets. |
| Resume previous session | Save a rolling local snapshot before shutdown. Offer restore or dismiss on next sign-in and a separate recall command. Launch sequentially, wait for each window with a timeout, then place it. | Decline opens nothing. Missing display, app or page leaves a useful partial result. Never promise recovery of unsaved documents. Do not store raw command lines or infer private browsing URLs. |
| Reversible app motion | Anchor launch and restore to the real icon on the right display. Reverse direction if the user changes their mind. For minimize or close, animate only where the native state and app response allow. | No double animation, blocked clicks or phantom frame. A save prompt cancels the closing visual. Never terminate a process to finish an animation. |
| Switcher | Retain the existing live previews, search, number keys, Delete and × semantics. Offer six styles including carousel, ribbon, list and spatial map. Try the existing grid and a compact stack for the remaining two. | All six share one selection model and accessible navigation. Hand Alt+Tab back to Windows on demand. Only four styles are named publicly. |

**Shortcut policy.** Refract uses Win+Alt+0 for resume and Win+Alt+1–9 for spaces. [Windows assigns these combinations to Jump Lists](https://support.microsoft.com/en-us/accessibility/windows/keyboard-shortcuts-in-windows). Preserve them by default. Offer configurable alternatives, test [hotkey registration](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-registerhotkey) and show conflicts. Include a per-panel F1 shortcut sheet and editable actions for notes, clock, calendar, reminders and calculator. Keep a menu route for every action.

## 3. Remaining desktop features

The first column gives the proposed delivery order. **Keep** means exercise existing behavior before adding anything. **Extend** identifies an existing Smooth surface to improve. **Add** describes a proposed capability. These are planned outcomes, not claims of installed parity.

| Area | Starting point and work | Completion check |
| --- | --- | --- |
| 3A · Bar, Start and notifications | **Keep** the islands, expanding pill, Start, reorder gestures, top/bottom position, auto-hide, fullscreen behavior and local recovery. **Extend** with a single Features page to toggle each module and restore Windows defaults. | Reordering moves neighbors smoothly across displays. No duplicate banners or stranded hidden taskbar after a crash, Windows update or exit. |
| 3B · Search and calculator | **Extend** app, file, settings and math search. Copy a result with Enter. Add keypad and keyboard entry, reusable tape and clear history. | Percentages, errors and repeat calculations work offline. Results can be reused without losing focus. |
| 3C · Music and volume | **Extend** the live waveform, artwork, seeking, playback and session mixer. Scroll over a playing app for its own volume. Offer synchronized lyrics via opt-in LRCLIB lookup. | Two players stay independent. Ambiguous sessions show a picker. Lyrics off sends nothing. |
| 3D · Clock and activity | **Keep** timer-to-pill and focus mode. **Add** alarms and a download ring for supported browsers, Steam and torrent clients. Show progress, size, speed and ETA where supplied. | Timer remains active when closed. Document sleep limits. Test pause, resume, unknown totals and completion. Mark unsupported sources instead of guessing from network traffic. |
| 3E · Codes and notifications | **Extend** the login-code pill with optional automatic copying, expiry and an explicit copy action. Preserve the existing notification list and dismissal behavior. | Default to manual copy. Keep codes out of logs, saved clipboard history and phone forwarding. Only clear an unchanged clipboard entry. |
| 4A · Notes | **Add** local notebooks with headings, checkboxes, autosave and cross-notebook search. Keep one readable text file per note, distinct from the notifications tab. | Notes reopen outside Smooth. Rename, external edits, recovery and search work offline. |
| 4B · Calendar and reminders | **Extend** the existing month, tasks and natural-language input with a day timeline, free intervals, reminders, bills, subscriptions and recurrence. | Confirm parsed time before saving. Exercise time changes and missed reminders. Keep data local. No background wake guarantee or implied Google/Outlook sync. |
| 5A · Calls | **Extend** microphone activity and audio controls into a call pill. Show mute, deafen, microphone/headphone selection, return and hang up only for supported integrations such as Discord. | A session volume change never masquerades as call mute. Hide unsupported controls. Test disconnect and device changes. |
| 5B · Phone | **Add** optional paired Android support over KDE Connect on the LAN. Include notifications, replies, canned replies, read/dismiss, bidirectional files, pictures, explicit clipboard sharing, ring device, caller display and silencing. | Check capabilities per device and app, including SMS, WhatsApp, Telegram and Instagram. No automatic pairing, iPhone promise, VoIP forwarding or PC answering of phone calls. |
| 5C · Mail | **Add** optional direct inbox access with provider sign-in for Gmail and supported IMAP accounts including iCloud and Yahoo. Store credentials in Windows Credential Manager. | Test sign-in, inbox, revoked access, offline and account removal. No credentials in config or logs. Verify each provider separately before listing support. |
| 5D · iMessage | **Add** a standalone Windows client, independently installable and usable with or without Smooth. Smooth can discover it as a messaging provider alongside other apps. | Verify notification grouping, opening the client and optional conversation actions. Turning either app off leaves the other usable. See [the client plan](#standalone-imessage-client). |
| 6A · Menus | **Extend** Smooth and rustyfiles context menus with spring opening and closing for desktop, file and folder actions. Preserve native verbs, third-party commands, keyboard invocation and a route to the original menu. | Check menu stacking above the bar, submenus, mixed DPI and Escape. Keep Explorer’s own menu where no supported integration exists. |
| 6B · Appearance | **Extend** Look with live, reversible per-panel and global styling, eight accents, transparency, background image and a gallery of original presets. Keep the current Smooth look as default. | Preview on the live panel, apply locally or everywhere, then reset. Check contrast, reduced transparency and matching rustyfiles accents. |
| 6C · Cursor set | **Add** an optional original family covering 17 pointer roles. Start inside Smooth. Evaluate system-wide replacement only with reliable restoration. | Prove the exact previous custom scheme survives normal exit, crash and reboot before offering system-wide use. |
| 6D · Updates and setup | **Keep** local install, optional startup and recovery. Plan an optional fork-owned update channel, gallery refresh, offline use, help, feedback and uninstall with keep-data choice. | Verify provenance, stage updates for a later launch, support rollback and opt-out. Keep upstream auto-update off so it cannot overwrite this fork. No silent shell restart. |

### Messaging sources for 3E

Gate 3E on a real, authorized iMessage session. Test receiving an ordinary message, one alert for a new arrival, opening the right app from the notification and disconnecting. Use synthetic codes for verification. A sample inbox, an installed app ID or a test notification alone cannot pass this gate.

Use one provider contract for Smooth Messages and, later, the ArtCraft email client. Identify each installation by its verified Windows sender ID. Do not guess the mail provider from an app title, the ArtCraft launcher or a browser profile. Treat opening the app, opening a specific message, unread totals and code access as separate capabilities. Scope message IDs and deduplication by provider and account.

Keep private alerts generic. For future code handling, require the user to enable that provider and a trusted local channel for a short-lived code. Never put the code in a toast, launcher argument, log, saved history or sync payload. Existing notification and manual-copy behavior must keep working when either provider is missing. Test the mail integration with a synthetic inbox before connecting a real account.

### Standalone iMessage client

**Product boundary.** Keep the client in a sibling repository with its own executable, installer, updates, settings, account state and uninstall path. Smooth should build and run when the client has never been installed. The client should work with the stock Windows desktop. This is independent of the Android pairing feature in 5B.

**Starting points.** The standalone desktop work uses a local fork of [WinMessages](https://github.com/riftaway7-code/winmessages) for its Tauri, React and Rust desktop UI. Preserve the [MIT notice](https://github.com/riftaway7-code/winmessages/blob/main/LICENSE) and review vendored dependencies separately. Upstream documents activation failures and Mac hardware impersonation. Keep the UI independent of that backend. Require a verified, authorized messaging connection before calling the client functional. Use [ehmo/imsg](https://github.com/ehmo/imsg) as a reference for attachments, incoming events and delivery feedback. It lists macOS and Linux and has a [custom MITNC license](https://github.com/ehmo/imsg/blob/main/LICENSE). Evaluate Windows support and reuse terms separately before adopting any code.

**Current implementation.** Smooth recognizes the installed client by its Windows app ID and checks the per-user Start shortcut, target and arguments when the shell inventory lags. Verify with the optional Windows test `native_message_discovery`. The separate Smooth Messages client uses a Rust and React desktop host. Its Rust Bluetooth backend can request recent messages from a nearby paired iPhone while the Mac is offline. Group by sender and confirm the direct recipient before sending. The phone chooses between iMessage and SMS. History may be incomplete. Keep the live check open until a real message arrives and alert routing works. A connection timeout or a successful simulation cannot pass it. The optional Mac transport speaks the [imsg JSON-RPC interface](https://github.com/openclaw/imsg/blob/main/docs/rpc.md) over SSH. This connector is distinct from the earlier ehmo/imsg research. Only an explicit connection loads real threads. Shared notification previews are generic and disabled by default. Live pairing, verification of alert routing, attachment transfer and the ArtCraft mail integration remain open.

1. **Standalone experience.** Start with synthetic conversations, compose and drafts, unread badges, attachments, delivery states and reconnect errors. Match Smooth’s visual style without linking its shell. Keep credentials, contacts, history and delivery logic inside the client. Validate live messaging separately from UI and discovery.
2. **Detect without launching.** Use Smooth’s [installed app inventory](../crates/platform/src/apps.rs) and [notification sender IDs](../crates/platform/src/notify.rs). Give the installed client a stable Windows AppUserModelID. Verify the actual ID in a packaged test, since the [Tauri identifier](https://github.com/riftaway7-code/winmessages/blob/main/app/src-tauri/tauri.conf.json) alone is insufficient evidence. Distinguish installed, connected and unavailable. Never infer a connection from the window title or a toast.
3. **Open first, actions later.** Initially group standard Windows notifications by sender and offer Open app. When identity is missing, fall back to ordinary notifications. Open a thread only with a client-issued opaque reference. Dismissing a toast must not mark the conversation read.
4. **Optional messaging features.** Reuse one versioned local provider interface for iMessage and other apps. With explicit opt-in and verified peer identity, let the client advertise unread count, open thread, mark read and reply independently. Hide unsupported actions. Show the intended thread and require an explicit Send. Keep message text and recipient details out of launch arguments, logs and persistent Smooth state. Default to private previews.

**Acceptance.** Test stock Windows with only the client, Smooth alone, and both together in either startup order. With synthetic notifications verify one alert per message, denied notification access, a misleading app name, offline behavior, stale thread IDs, reconnect, upgrade and uninstall. Verify an unavailable provider cannot send or silently queue a reply. Use synthetic screenshots for review. Record real account and delivery results separately.

## 4. Scope and evidence

- The [Refract product page and FAQ](https://refract.refract-engine.workers.dev/), [Help](https://refract.refract-engine.workers.dev/help.html) and [Privacy](https://refract.refract-engine.workers.dev/privacy.html) describe the reference behavior. The public page describes both seven designs and 61 panel designs. Treat those as an unresolved count. Design the gallery to accommodate 61 entries and verify the inventory before claiming parity.
- Refract is closed source. Implement the behavior independently with Smooth’s own code and visual language. Purchase flows, licensing, device fingerprints, vendor accounts and sales infrastructure are outside this personal fork. No Refract installation or account is required.
- Use [Smooth’s local build guide](../README.md), [architecture](DESIGN.md) and [contribution checks](../CONTRIBUTING.md) as the baseline. Preserve native Rust, event-driven idle behavior, opt-in network features and existing recovery. Benchmark memory, CPU, notification latency and fullscreen impact locally. Vendor figures are not measurements of this fork.
- Track progress here. For each installed iteration record the commit, checks, observed limitations, rollback path and screenshot delivery.
