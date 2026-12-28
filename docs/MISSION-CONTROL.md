# Mission Control for Smooth

Turn on **Win+Tab** under Settings → Shortcuts. Press Win+Tab to open the overview across displays. Press it again, click empty wallpaper or press Escape to return. The toggle starts off on new installations. Turning it off restores Windows Task View and Windows desktop shortcuts. Alt+Tab remains independent.

- Click a window to activate it. Each display centers a staggered group of previews below its desktop picker. The layout keeps the relative sizes of the windows and leaves space for titles. Live previews spring from their original positions and back on dismissal. Windows retain their native placement. The animation reads the Windows stacking order at entry and dismissal, including any change when you select a window. Minimized or unavailable previews retain an app icon.
- Win+Ctrl+Left/Right keeps visible islands above the wallpaper during a direct switch. Opening the overview sends the islands off their configured edge. Dismissing it or choosing a desktop springs them back, subject to auto-hide, fullscreen and reduced motion settings.
- Click a desktop at the top to switch, or use Win+Ctrl+Left/Right with Mission Control enabled. Outgoing previews recede, the wallpaper crossfades and incoming previews spring into place. Select **+** to create and switch to a new desktop. Windows Task View remains the place to delete or reorder desktops.
- Desktop previews use Windows wallpaper paths, miniature windows and app icons. When no separate picture is available, they share the monitor wallpaper. Windows can withhold previews of protected or off-desktop apps. The wallpaper gradually blurs as it approaches the picker from below and reaches full frost at the lower edge of the previews. The transition spans 16% of the display height, bounded between 108 and 216 logical pixels. In Fill mode, both ends of the crossfade use the full physical display bounds. The image is centered horizontally, with one third of any vertical excess cropped from the top and the rest from the bottom. Animated backgrounds use a static frame. Switches initiated by external apps or Windows Task View use the system transition.
- Click a desktop name or right-click a desktop to edit it. F2 edits the active desktop. Enter saves to Windows. Escape cancels. The name is reread from Windows. An external rename during editing cancels the conflicting write.
- Drag a preview onto another desktop to move the window. Windows can restrict elevated, pinned and protected windows.
- Use Tab or the arrow keys and Enter for keyboard navigation. The spring follows Smooth’s animation settings and Windows reduced motion.

## Implementation and verification

The native provider uses [winvd 0.0.49](https://docs.rs/winvd/0.0.49/winvd/) on Windows 11 from build 26100.2605. The Windows desktop interfaces are undocumented and may change. The shortcut is gated on a successful native read and disabled in trial or game mode. A background thread reads desktop IDs, names and window positions on entry, after actions, on native desktop notifications and periodically while the overview is open. A change of Explorer process invalidates stale data. The shortcut depends on a successful fresh read. A conflicting external rename cancels the draft. The × beside a non-current desktop with no detected app windows asks for confirmation before removal. Windows moves any remaining windows to the current desktop. The strip keeps Windows order and uses stable IDs. No desktop registry writes or separate workspace database are involved.

A separate worker prepares monitor-sized crops keyed by desktop ID and display, sharing each decode across sizes. The additional desktop crops share a 12-megapixel budget. Selecting a desktop starts a two-layer wallpaper blend before Windows switches. The compositor applies each incoming window's starting transform and opacity in the same commit as its preview. The display stays covered through the blend and hands back to Windows as the spring settles.

Run the workspace tests and Clippy. The ignored tests named `native_desktop_snapshot` and `native_mission_spread` require an interactive Windows session. The optional `native_temporary_desktop_round_trip` test creates a desktop, verifies a rename on a separate thread and removes only the empty desktop it created. Run that test alone when desktop changes are acceptable. The `--render mission example.png windows=3` command uses three sample windows with placeholder content. Omit `windows=3` to show all sample windows.

## Spaces

Open Mission Control and click **Spaces ⌄**. The label stays fixed while the glass row opens and the spread makes room. The row starts collapsed on every visit. Dragging an app preview over the label also opens it. You can move off the label and onto a layout without losing the drag.

- With [session saving](REFRACT-PLAN.md#resume-previous-session) enabled, **Previous session** appears above the layouts when a prior sign-in has windows available. Restore is explicit and uses none of the nine slots.
- **Save current space** preselects up to nine restored, resizable windows on the active Windows desktop. Click windows to change the selection. Right-click a window to make it primary. Enter a name, optionally enable Quiet and press Save or Enter.
- Click a layout to recall it on this desktop. The recall waits for the overview to dismiss. [Saved Spaces](REFRACT-PLAN.md#saved-spaces) describes how matching, additional destinations and missing windows work.
- Drop a window on a saved layout to add its current position. Dropping the same live window again updates its position. Drop on the plus tile to start a space with just that window. Only a drop on a native desktop preview sends a window to another desktop.
- Right-click a layout to rename, update, duplicate or delete it. Update starts with the current arrangement and keeps explicit folders and links. Review the selection before saving. Delete requires confirmation and leaves apps running.
- Escape cancels a drag or edit, collapses the row, then dismisses Mission Control. Reduced motion makes expansion instant. The glass uses a cached sample of each display's wallpaper.

The render command accepts `--render mission out.png spaces=open windows=3`. Use `closed`, `new`, `menu` or `drop` for the other sample states. The native overview fixture checks the label, animated layout, drop regions, right-click controls and pagination.

## Attribution

The window arrangement and motion are adapted from [WacOS Mission Control](https://github.com/renzyxreal/WacOS/blob/a3b23a4c0bf41bf5ab3d21323777216c496dc336/rust-teste/shell/src/missioncontrol.rs) by renzyxx, copyright 2026, under separate permission for this GPL-3.0-only port. The permission applies to this port. The [WacOS source license](https://github.com/renzyxreal/WacOS/blob/a3b23a4c0bf41bf5ab3d21323777216c496dc336/LICENSE) still governs the original project. Smooth supplies the compositor, input handling, text fields and artwork.
