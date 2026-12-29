# Reviewing and running the fork

The installed evaluation build comes from **main**. Keep feature branches small enough to propose independently against [upstream](https://github.com/fursonek/smooth). New feature work starts with `git fetch upstream main`, then `git switch --no-track -c feature/name upstream/main`. For a dependent change, record the prerequisite branch and compare against its tip.

## Review index

| Branch | What to review | Check |
| --- | --- | --- |
| Multi-display snapping | feature/multi-display-snapping on 7a93974 | Cross a display with and without Alt. Win+Arrow moves through the most recently applied zones on that monitor. Adjacent tiles swap when both fit. |
| [Music and volume](REFRACT-PLAN.md#music-and-volume) | feature/music-volume on 9146cb3 | Choose players independently, scroll dock volume, check duplicate sessions and opt-in timed lines |
| [Search and calculator](REFRACT-PLAN.md#search-and-calculator) | feature/search-calculator on 6fb3a06 for the shared shell and glass panel | Filter and page, check percentage changes, repeat, copy, reuse and clear, and return to the query |
| [Features](REFRACT-PLAN.md#features) | feature/bar-panels on 385a92c for the existing shell, window controls and switcher | Check hidden pill fallback, multi-display reordering and Review, Apply and Undo in both shell modes |
| [Alt+Tab layouts](REFRACT-PLAN.md#alttab-layouts) | feature/switcher-search on aefb397 for the existing switcher springs, glass and close handling | Cycle all six with F6, filter, check reduced motion and native handoff |
| [Reversible app motion](REFRACT-PLAN.md#reversible-app-motion) | feature/app-transitions on d7ef797 with dock handoff and genie effects | Reverse a spring mid-flight and cancel a close at a save prompt |
| Glass handoff | feature/mission-glass-handoff on feature/adaptive-drag | Rustyfiles keeps its last glass frame while SmoothMissionBackdrop is set on SmoothShellHost, through the return on every display. |
| Dock handoff | feature/dock-native-handoff on the combined fork after feature/dock-window-springs | Keep a single spring during a dock minimize and restore |
| Portrait snapping | feature/portrait-snap on feature/dock-native-handoff | Test corners, top and bottom halves on a secondary display without a dock |
| Adaptive dragging | feature/adaptive-drag on feature/portrait-snap | Drag with Alt, release Alt to undo, or drop to keep the new layout |
| Dock window springs | feature/dock-window-springs on feature/mission-island-motion | Click the focused app's only window in the dock to minimize it, then click again to restore from the same icon. The ignored native_dock_round_trip test temporarily takes focus. Reduced motion, unavailable previews and windows on other displays use native actions. |
| [Island motion](MISSION-CONTROL.md) | feature/mission-island-motion on feature/desktop-wallpaper-crop | Compare direct keyboard switches, cancelling the picker and selecting a desktop |
| [Wallpaper framing](MISSION-CONTROL.md) | feature/desktop-wallpaper-crop on the combined fork after feature/mission-spaces | Compare landmarks through a desktop switch on portrait and ultrawide screens |
| [Mission Control Spaces](MISSION-CONTROL.md#spaces) | feature/mission-spaces on the combined fork after feature/saved-spaces and feature/desktop-move | Hover a dragged preview over Spaces and drop on a layout, then try the right-click actions |
| [Saved Spaces](REFRACT-PLAN.md#saved-spaces) | feature/saved-spaces on feature/window-states | Recall two instances, try a missing display, check Jump Lists |
| Window states | feature/window-states on feature/window-management, with test/window-management on feature/window-states | Explicit restore to tile, caption hits, scale, motion and size limits |
| Desktop synchronization | feature/desktop-provider on feature/mission-control, then feature/desktop-move on feature/desktop-provider | Native notifications, loss of shell service and guarded removal |
| [Mission Control](MISSION-CONTROL.md) | [Win+Tab overview](https://github.com/tdw46/smooth/tree/feature/mission-control) and native desktop names | Check rename, live previews, switching and the shortcut toggle |
| [Switcher spring](https://github.com/fursonek/smooth/compare/main...tdw46:smooth:feature/alt-tab-spring) | Centered glass and thumbnail motion | Cycle quickly, release, repeat with reduced motion |
| [Task close controls](https://github.com/fursonek/smooth/compare/main...tdw46:smooth:feature/task-close-controls) | × in Alt+Tab and usage lists, guarded actions and tooltips | Use disposable apps, include a stale PID and Explorer |
| [File integration](https://github.com/fursonek/smooth/compare/main...tdw46:smooth:feature/rustyfiles-integration) | Optional file routing, icon, settings and shell coordination | Test with and without the companion |
| [Window management](https://github.com/fursonek/smooth/compare/main...tdw46:smooth:feature/window-management) | Title bar and preview snapping, size recovery, tiling | Test maximized and normal drags across display seams |
| integration/liquid-snap | Stacked on the combined fork, includes [rf-glass](../vendor/rf-glass/README.md) | Check glass and compositor fallback |
| plan/refract and plan/native-desktop-overview | [Milestones](REFRACT-PLAN.md) and [desktop overview](NATIVE-DESKTOP-OVERVIEW.md) | Design only |
| maintenance/eval-main | Fork build and installation workflow | Keep separate from upstream feature proposals |

## Evaluation cycle

From a clean main checkout in PowerShell, run the following after reviewing the local branch tips. Use the branch names you want to integrate. Omit FeatureBranch to reevaluate the current main. Omit Install for a build and isolated trial only.

```powershell
git switch main
.\scripts\Evaluate-Main.ps1 -FeatureBranch feature/alt-tab-spring,feature/task-close-controls -Install
```

The script merges the supplied local branches, runs formatting checks, Clippy and tests, builds release, and opens one isolated trial. An unresolved merge stops the run for manual review. Failed checks leave the local merge available for correction and keep the installed binary unchanged. Installation requires an existing Smooth installation. It saves the previous executable alongside the installed copy, runs Smooth’s installer and verifies the hash and process. The local evaluation.json records the installed revision and SHA-256. Use the printed backup path with `--install` for rollback.

Review the merged diff and push only approved refs. The script does not fetch, publish, open pull requests or monitor remote commits. Existing GitHub CI checks main on pushes when Actions is enabled. Keep upstream automatic binary updates disabled on the evaluation machine to retain fork features.

Run the following compositor check separately in a signed-in session.

```powershell
cargo test --locked --profile fast -p smooth-shell switcher_reopens_during_its_spring -- --ignored
```
