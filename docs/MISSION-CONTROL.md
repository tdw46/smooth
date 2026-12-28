# Mission Control for Smooth

Turn on **Win+Tab** under Settings → Shortcuts. Press Win+Tab to open the overview across displays. Press it again, click empty wallpaper or press Escape to return. The toggle starts off on new installations. Turning it off restores Windows Task View and Windows desktop shortcuts. Alt+Tab remains independent.

- Click a window to activate it. Each display centers a staggered group of previews below its desktop picker. The layout keeps the relative sizes of the windows and leaves space for titles. Live previews spring from their original positions and back on dismissal. Windows retain their native placement. The animation reads the Windows stacking order at entry and dismissal, including any change when you select a window. Minimized or unavailable previews retain an app icon.
- Click a desktop at the top to switch, or use Win+Ctrl+Left/Right with Mission Control enabled. Outgoing previews recede, the wallpaper crossfades and incoming previews spring into place. Select **+** to create and switch to a new desktop. Windows Task View remains the place to delete or reorder desktops.
- Desktop previews use Windows wallpaper paths, miniature windows and app icons. When no separate picture is available, they share the monitor wallpaper. Windows can withhold previews of protected or off-desktop apps. The wallpaper gradually blurs as it approaches the picker from below and reaches full frost at the lower edge of the previews. The transition spans 16% of the display height, bounded between 108 and 216 logical pixels. Wallpapers use a fill crop and a static frame for animated backgrounds. Switches initiated by external apps or Windows Task View use the system transition.
- Select the pencil next to a name or right-click a desktop to edit it. F2 edits the active desktop. Enter saves to Windows. Escape cancels. The name is reread from Windows. An external rename during editing cancels the conflicting write.
- Drag a preview onto another desktop to move the window. Windows can restrict elevated, pinned and protected windows.
- Use Tab or the arrow keys and Enter for keyboard navigation. The spring follows Smooth’s animation settings and Windows reduced motion.

## Implementation and verification

The native provider uses [winvd 0.0.49](https://docs.rs/winvd/0.0.49/winvd/) on Windows 11 from build 26100.2605. The Windows desktop interfaces are undocumented and may change. The shortcut is gated on a successful native read and disabled in trial or game mode. A background thread reads desktop IDs, names and window positions on entry, after actions and periodically while the overview is open. The strip keeps Windows order and uses stable IDs. No desktop registry writes or separate workspace database are involved.

A separate worker prepares monitor-sized crops keyed by desktop ID and display, sharing each decode across sizes. The additional desktop crops share a 12-megapixel budget. Selecting a desktop starts a two-layer wallpaper blend before Windows switches. The compositor applies each incoming window's starting transform and opacity in the same commit as its preview. The display stays covered through the blend and hands back to Windows as the spring settles.

Run the workspace tests and Clippy. The ignored tests named `native_desktop_snapshot` and `native_mission_spread` require an interactive Windows session. The optional `native_temporary_desktop_round_trip` test creates a desktop, verifies a rename on a separate thread and removes only the empty desktop it created. Run that test alone when desktop changes are acceptable. The `--render mission example.png windows=3` command uses three sample windows with placeholder content. Omit `windows=3` to show all sample windows.

## Attribution

The window arrangement and motion are adapted from [WacOS Mission Control](https://github.com/renzyxreal/WacOS/blob/a3b23a4c0bf41bf5ab3d21323777216c496dc336/rust-teste/shell/src/missioncontrol.rs) by renzyxx, copyright 2026, under separate permission for this GPL-3.0-only port. The permission applies to this port. The [WacOS source license](https://github.com/renzyxreal/WacOS/blob/a3b23a4c0bf41bf5ab3d21323777216c496dc336/LICENSE) still governs the original project. Smooth supplies the compositor, input handling, text fields and artwork.
