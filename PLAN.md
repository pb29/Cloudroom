# Cloudroom → GPUI migration: plan and status

Last updated: 2026-11-12. Branch `dev` (the local `gpui-migration` branch stops at `55bfaf3`), based on `origin/dev` `c7a5d21`.

This file tracks what is done, what is left, and what was found along the way. It merges three sources:

- the migration plan: https://claude.ai/artifact/TDmECYJk31mgvzsRdpozXJ
- the findings list (about 70 items; IDs such as `1.2` or `7.5` below refer to it): https://claude.ai/artifact/ShZ1ZYHGaqvJvxEw5EArbH
- `HANDOFF.md` and the work done since.

Status marks: `[x]` done, `[~]` partly done, `[ ]` not started.

Structural work on `app/` (the harness, the Host–core seam and the other results of the 2026-11-12 architecture review) is tracked in `PLAN-architecture.md`.

## Where things stand (2026-11-12)

Every screen, overlay and platform piece of the old client now exists in the GPUI client on macOS, and `tools/e2e.sh` passes 88 checks against a local server. What is left needs a person or a Windows machine:

1. **Hand checks on Windows.** It builds, links and passes its tests and `tools/e2e.ps1` on Windows since 2026-11-12 (O-42, O-44). Still to check by hand in the real app: tray and close-to-tray, single instance against the old client (0.1.5 is not installed on the Windows machine), the resize clamp and blocked maximise, raw input (`WM_INPUT`), taskbar flash, the exe icon, fonts (O-13), and `cargo run -p cloudroom-package -- win` with the installer it writes.
2. **Hand checks on macOS** that an unattended run cannot do: mouse and keyboard on every screen (the lists under Phase 2 say which), a real tray and Dock click, dragging the window edges, the input-monitoring prompt, a real notification with its avatar, Korean IME in the chat box, a Retina display.
3. **Open the packaged app** (`cargo run -p cloudroom-package -- mac`) and try a real update from one version to the next.
4. **Measure with the display on** (Phase 5): the first numbers were taken with the displays asleep.
5. **Decisions waiting for the user:** whether to re-show one-time notices after the upgrade (Phase 1); whether to fix any of the original-behaviour bugs listed at the end; the DMG background (Phase 4).
6. **Cutover** (Phase 5): opt-in dev build, then the auto-update switch, then removing `client/`.

Never start the real binary or the packaged app from an unattended session: it uses the real settings and server, can raise the macOS permission prompt, and a release build shares the single-instance lock with the installed app. Use `tools/e2e.sh` and the examples, which run in scratch `HOME`s.

## Decisions in force

- Faithful recreation, not pixel-exact. Drift in font rendering, edges and shadows is acceptable. Screenshots are a review reference, not an automated per-pixel gate.
- Performance is the main goal. It should be faster, and lighter on both CPU and RAM than the old client.
- Keep styling simple (decided 2026-11-11). Lay out with flexbox (rows with `items_center` / `justify_between`, columns with a gap) instead of porting the old client's absolute `top`/`left` numbers, and let GPUI do alignment, wrapping and hover styles where it can. Absolute coordinates stay only where the design really is free-form: the sky and clouds, things placed on the cloud art, and geometry that is scaled per frame for hover. A few pixels of drift from the baseline shots is acceptable under the rule above.
- Targets: Windows and macOS.
- Build on `core/` (backend without Tauri), `logic/` (pure logic) and `app/` (GPUI used directly — official `gpui =0.3.0` with `gpui_platform =0.3.0`, plus `gpui-base` 1.0 (`gpui-component` was dropped on 2026-12-22: only its re-exports of the `gpui-base` input were used); no `gpui-kit` dependency — its open-window behavior is replicated in `app/src/lib.rs`, and the gpui sources are vendored from a clone of zed-industries/gpui at tag v0.3.0, see O-37). `client/` stays untouched and shippable until cutover.
- Code comments and commit messages are Korean, one short line per comment.
- Keep bundle ID `com.cloudroom.desktop`, the update file names, the version JSON shapes and the `settings.json` key names.
- Work split: design, integration and review stay with the lead session; small independent packages (one primitive, one dialog, one settings tab, one test port, one script) go to Sonnet subagents.

## Crates today

| Crate | Role | Tests |
| --- | --- | --- |
| `logic/` (`cloudroom-logic`) | Pure reducers, rules, layout, palette, settings model. No clock, I/O or platform deps. | 313 |
| `core/` (`cloudroom-core`) | Backend: network, audio, input hook, updater, settings files. Emits events on one channel. | 51 + 1 against a local server |
| `app/` (`cloudroom-app`) | GPUI app, built as a library plus a thin binary so examples and tests can use its modules: host glue, assets, notices, `ui/` primitives, home screen, prompt card, settings shell and its five tabs, emoji picker, changelog dialog, session screen with its member menu, profile dialog and chat panel, update popup and dev-build badge, platform shell, embedded assets, notification icons. | 108 |
| `tools/package/` (`cloudroom-package`) | Builds and packages the GPUI client: macOS app, DMG and update archive; Windows setup exe; dev build. | 4 |
| `tools/ui-baseline/` | Runs the real `main.js` in headless Chrome with a mocked Tauri bridge: 101 scenarios × 3 themes × 4 viewports. Lives on the local branch `ui-baseline-tool` (commit `d1c6af1`), not on `gpui-migration`. | n/a |

Run tests per crate (`cargo test -p cloudroom-logic`, and so on).

`tools/e2e.sh [out-dir]` (macOS, added 2026-11-12) runs every end-to-end check in one go with scratch `HOME`s and a local server on port 58231: `guest_rejoin`, `e2e_settings` (11 checks), `e2e_shell` (15), `e2e_account` (22), resume at startup (1) and `e2e_session` with a second participant (39). All 88 pass as of 2026-11-12. Windows flash on screen while it runs. It never touches the real settings or server, and never starts the real binary.

`tools/e2e.ps1 [out-dir]` (Windows, added 2026-11-12) is the same run for Windows: `powershell -ExecutionPolicy Bypass -File tools\e2e.ps1`. It isolates each check with `CLOUDROOM_HOME` instead of `HOME` and talks to the server as `http://127.0.0.1` (see O-44).

`tools/bench.ps1` (Windows, added 2026-11-12) compares the old Tauri client with the GPUI client from outside: it starts each executable in turn and reports time to window, time to first drawn frame, idle CPU, memory (summed over child processes, so WebView2 is counted), process and thread counts, with medians and a ratio. Unlike the e2e scripts it starts the real binaries, which read the real settings and server; that is on purpose, so both run in the same state. It has only been run against the `soak` example with a scratch `CLOUDROOM_HOME`; the Tauri side has not been run, because no Tauri build exists on the Windows machine.

Since 2026-11-12 the e2e examples and most galleries share one harness, `app/examples/common/mod.rs` (boot, local-server guard, capture, `check`, and `until`, which polls a condition instead of sleeping). An example exits 1 when a check fails, and both scripts exit 1 when an example does or prints `FAIL` or `panicked`. After the conversion `tools/e2e.ps1` passes 91 checks; `tools/e2e.sh` has not been run since, and the macOS half of `e2e_shell` has not been compiled since. See `PLAN-architecture.md`.

Examples that need a scratch `HOME` whose `settings.json` points at `http://localhost`: `e2e_prompt` (needs a local server), `e2e_settings` and `e2e_shell` (work offline; give them `"isGuest": true` and a nickname so they land on Home) and `e2e_session` (needs a local server and the same guest settings). On macOS the file is `$HOME/Library/Application Support/Cloudroom/settings.json`. On Windows `HOME` has no effect: set `CLOUDROOM_HOME` to the scratch folder and put `settings.json` directly inside it (this also works on macOS). Run the built binary (`target/debug/examples/<name>`) with the scratch `HOME`, not `cargo run`, so cargo keeps its own home.

## Housekeeping

- [x] Re-authored all local commits with the local git identity (2026-11-11). Nothing is pushed.
- [x] `HANDOFF.md` is not in the tree any more; this file is the only status document.

## Phase 0: baseline, harness, spikes

- [x] Fixture harness for the old UI. Moved off this branch to the local branch `ui-baseline-tool`; check that branch out (or `git checkout ui-baseline-tool -- tools/ui-baseline`) to regenerate shots.
- [x] Capture matrix from the harness (`tools/ui-baseline/shots/`, 951×692 set and contact sheets). The shots are 47 MB, exist only on this machine, and are hidden from `git status` through `.git/info/exclude`. They are the visual reference for Phase 2, so do not delete the folder.
- [~] Real-app captures. Six macOS captures exist in `shots/real-macos/`. None from Windows.
- [~] GPUI capture mode: `cloudroom-app --fixture <name> --screenshot <png>`. The method is settled (spike 7); the mode itself is not built.
- [ ] Diff script (heatmap per region). Lower priority now that the gate is visual review.
- [~] Seven spikes. All ran on macOS on 2026-11-11 and have a verdict. The manual checks for text input, hover, window limits, tray and cloud shadow were done by hand the same day and passed. Nothing ran on Windows. Examples live in `app/examples/spike_*.rs` (throwaway) and need the `[dev-dependencies]` block in `app/Cargo.toml`.

### Spike verdicts

1. **Cloud shadow → blurred alpha mask drawn as an image.** (`spike_cloud_shadow`)
   - Rasterise the cloud silhouette on the CPU, blur with three box passes, and paint it under the cloud with `window.paint_image`. Hand-written, no crate.
   - Bake once per (theme, cloud kind) at about 1 texel per cloud unit: 519×353, 715 KB, about 1.5 ms in release. The blur radius is constant in cloud-local units, so resizing the window or changing scale factor needs no re-bake; the GPU stretches it.
   - `RenderImage` takes BGRA, not premultiplied. Write a constant theme colour with coverage in alpha.
   - The current stacked strokes leave a visible dark rim, worst in darkcloud. Replace them.
   - The new shadow looks weaker than the old one. That is correct: the real app's shadow is barely visible (6–9% opacity). Decided 2026-11-11 to keep it faithful.
   - Landed 2026-11-11: `app/src/shadow.rs` (CPU mask, tested) and a per-thread cache in `sky.rs`. The cache keeps one shadow colour at a time and frees the old textures with `window.drop_image` on theme switch; dropping the `Arc` alone leaks the atlas entry.
   - Theme switch re-bakes and repaints correctly in offscreen captures (`gallery_home`). A hidden window does not redraw by itself, so a capture must call `window.draw(cx).clear(cx)` before `render_to_image()`; that was the cause of the earlier "did not re-render" note.
   - Unverified: Retina, Windows.
2. **Hover scale → scale geometry ourselves each frame.** (`spike_hover_scale`)
   - GPUI has a transform only for SVG elements; none for `div`, text, `canvas` or children. `with_animation` is one-shot with no reverse from the current value, and there is no cubic-bezier easing.
   - Primitive: `HoverScale { scale, ms, origin, bezier }` holding from/to/start. Each frame recompute position, size, radius, font size and icon stroke about the origin, and call `request_animation_frame` while running. Each button is its own entity, which keeps its hover state and transition to itself. Correction (2026-11-11, from the GPUI source): this does not stop the screen from re-rendering. A child's notify marks every ancestor view dirty, so the parent screen re-renders on each hover frame; only siblings wrapped in `.cached()` are skipped. If hover frames get expensive, make the sky layer a cached view.
   - Deliberate differences from CSS: the hit area is the unscaled rect; a reversal takes the full duration. Shadows, borders and bitmaps need their own scaling.
   - Manual check: hover the three buttons and judge smoothness.
3. **Text input → `gpui-base` input engine, rendered bare.** (`spike_text_input`)
   - Put the `InputState` / `TextareaState` entity directly inside our own rounded rect and set colours once with `set_editor_style`. The styled `Input` widget resets colours from the global theme every frame, so it cannot be styled per field. Writing our own on `EntityInputHandler` would be roughly 1,500–2,500 lines.
   - Covered: masking, 1–5 line auto-grow, Enter sends and Shift+Enter inserts a newline (`submit_on_enter`, which is `#[doc(hidden)]`), caret, selection, clipboard, undo, IME marked text. `marked_text_range()` tells whether a composition is in progress.
   - The colour of typed text is not part of `InputEditorStyle`: the engine uses the inherited text colour, so the wrapper must set `text_color`. The style only covers placeholder, caret and selection. `ui::field` does this.
   - Workarounds: single-line max length through `validate`; upper-casing and the chat box's 200-character cap through `set_value` in the change handler, which moves the caret; the password eye toggle is our own button.
   - Manual check (Korean 2-set), not yet done by anyone:
     1. Setup field: type `안녕`. The preedit is underlined and the result is masked.
     2. Type past 16 characters. Input stops at 16 and no syllable is duplicated or lost.
     3. Room code: type `ab12cd` → `AB12CD`; a 7th character is rejected; the placeholder returns when empty.
     4. Chat box: type `안녕` and press Enter while the last syllable is still underlined. Nothing is sent and `안녕` is committed. A second Enter prints `SEND: "안녕"`.
     5. Enter on text sends and clears; Enter on an empty box does nothing.
     6. Shift+Enter four times: the box grows to 5 lines, then scrolls; it shrinks back after sending.
     7. Mouse selection, Cmd+C/V/A/Z, arrow keys and Option+arrow with Hangul.
     8. Closing the window exits the process.
4. **Font metrics → close enough on macOS.** (`spike_font_metrics`)
   - Apple SD Gothic Neo resolves to real Regular, Bold and ExtraBold for 400/700/800; no synthetic bold. A missing weight falls to the nearest face.
   - Shaped widths match Chrome within 0.015 px over 105 cases. Against WebKit only a long mixed sentence at 44 px differs (2.56 px, kerning).
   - Baseline follows CSS half-leading and matches WebKit within 0.1 px. Always set line height explicitly; GPUI's default box (1.2 em) differs from the browser's.
   - GPUI's line wrapper sums unkerned character widths, so a wrap point can flip when a line lands within about 0.5 px of the limit. Korean-only text is unaffected.
   - No letter-spacing in GPUI. The room-code input (0.08em) and code display (0.02em) need per-character placement and manual upper-casing.
   - Unverified: glyph appearance, Retina, and all of Windows (Malgun Gothic has no ExtraBold, so 800 becomes Bold there, as in WebView2).
5. **Window limits and raw input → the Tauri approach carries over on macOS; Windows is a plan.** (`spike_window_limits`)
   - Rules from the Tauri code: frame aspect ratio (title bar included) stays within 930/810 ≈ 1.148 and 951/641 ≈ 1.484; no fullscreen, no zoom or maximise.
   - macOS: GPUI's window is its own delegate (class `GPUIWindow`) and lacks `windowWillResize:toSize:` and `windowShouldZoom:toFrame:`, so both can be added with `class_addMethod`. The clamp runs before the frame changes. Minimum size comes from `WindowOptions.window_min_size`. Fullscreen and the green button are disabled after open through `collectionBehavior` and the zoom button.
   - The NSWindow or HWND comes from `raw_window_handle::HasWindowHandle::window_handle(window)` (call it as the trait method).
   - Windows plan: `SetWindowSubclass` inside the open callback; handle `WM_SIZING` with the same clamp and forward `WM_INPUT` to `core::input::handle_raw_input`, then `DefSubclassProc`. GPUI already honours the minimum size. Clear `WS_MAXIMIZEBOX` and block the title-bar double-click, because GPUI always adds a maximise box to resizable windows.
   - Manual check: drag every edge and corner; the ratio and 714×519 hold without jitter; the green button is grey; title-bar double-click and Cmd+Ctrl+F do nothing. Programmatic resizes bypass the clamp, so only a real drag proves it.
   - Unknown on Windows: whether the `WM_SIZING` rectangle is still the whole window now that GPUI hides the OS title bar.
6. **Tray → `tray-icon` 0.25 coexists with GPUI on macOS.** (`spike_tray`)
   - Create the tray inside `application().run`. Register its event handlers before `run`; each handler only sends into a `futures` channel that a `cx.spawn` task awaits. No polling.
   - GPUI cannot hide a single window. Hide with `orderOut:` from `on_window_should_close` (return false) and show with `makeKeyAndOrderFront:` after `cx.set_activation_policy(Regular)` and `cx.activate(true)`. Dock hiding is `cx.set_activation_policy(Accessory)`. Reopen is `Application::on_reopen`, registered before `run`.
   - Self-test passed for close → hide, show, Dock policy switch and quit. A real tray click, the menu items and a Dock reopen were not exercised.
   - What the Tauri client does: the tray menu has one item, "Cloudroom 종료"; a left click shows the window; macOS always hides on close; Windows hides only when minimise-to-tray is on, otherwise quits.
   - Trap: a close triggered while our code is updating the window makes GPUI's close hook fail open, and the window closes.
   - Suggested, not built: `auto-launch` for autostart; a local socket or named pipe for single instance.
7. **Screenshot capture → `Window::render_to_image()`.** (`spike_screenshot`)
   - Re-renders the last frame offscreen and returns RGBA pixels. No Screen Recording permission and no visible window needed.
   - Needs GPUI's `test-support` feature, enabled on the `gpui` dev-dependency directly; enabling it through `gpui-kit` broke resolution with a `taffy` version conflict. For the real `--screenshot` mode it has to become an optional feature of the main binary, which is not tried yet.
   - Works on Windows (2026-11-12): the `e2e_session` captures come out complete there. Unverified: Retina output, capture while minimised.

## Phase 1: foundations

- [x] Build and test on macOS. Nothing needed fixing.
- [~] Gaps in `core/` (plan section 4, findings section 3):
  - [x] `run_on_main_thread` dispatcher (3.1). Compiles on macOS; the host registers it.
  - [x] Eight missing unit tests restored (3.2).
  - [x] `--minimized` (3.3). `main.rs` minimises the window; the visibility observer tells core.
  - [x] `build.rs` for the dev-build hash (3.4). Confirmed on macOS: debug builds report a hash and skip auto-update.
  - [x] `set_window_shown` wired through GPUI's window-visibility observer (3.7). See O-3.
  - [x] `exit` and `flash-taskbar` events handled (3.8). See O-4.
  - [x] Server URL reaches `background_checks` at startup through the sound state (3.17).
  - [x] Tray, menu-bar-only, start-with-system and sleep-on-minimise (3.5, 3.6) are handled by the platform shell in `app/` (2026-11-12); core only gained `set_sleep_on_minimize`. The minimum window size is fixed at window creation; the value never changes.
  - [~] `WM_INPUT` forwarding to `register_raw_input` / `handle_raw_input` (3.9). Written in `shell/windows.rs`, never run.
  - [x] `macos_window::restrict` works on a GPUI window as it is (3.10): GPUI's window is its own delegate and the two methods are added to its class.
  - [~] Stale `/assets/...` URLs (3.11): the comment is fixed; the soundcore tests still build `/assets/...` URLs, which is harmless there.
  - [~] Exe icon (3.15, 2026-11-12): `app/build.rs` embeds `cloudroom-icon.ico` with `winresource` when built on Windows; it needs the Windows SDK's `rc.exe`, as the installer already does. It no longer embeds a manifest: GPUI embeds its own (common controls v6, per-monitor-v2 DPI, segment heap), and a second one stops the linker with `CVT1100 duplicate resource MANIFEST`. `main.rs` has `windows_subsystem = "windows"` for non-debug builds. Builds and links on Windows; nobody has looked at the icon in Explorer or the taskbar yet.
  - [x] Notification avatar rasteriser (3.16, 2026-11-12): `app/src/chat_icons.rs` draws each picker emoji to a 128 px PNG with `resvg` 0.46 (the version GPUI already links) and saves it through `core::save_chat_icon`. The host runs it on a background thread 3 s after start, as `EnsureChatIcons` asks. A test renders all 172 emoji. Not checked: a real notification showing the avatar.
  - [x] Removed dead `WEBVIEW_LOW` (3.14).
- [x] State layer: `session`, `account`, `startup` reducers and the `room`, `chat`, `chat_rules`, `fields`, `links`, `format`, `sounds`, `seat_returns`, `changelog` modules.
  - [x] `guest-rejoin.test.js` is ported (2026-11-12): `core/tests/guest_rejoin.rs` runs the session reducer against the real local server with a small WebSocket transport of its own, and all seven scenarios pass, including the server restart with tickets. It needs `cargo build -p cloudroom-server` first and skips itself when the server binary is missing. Run: `cargo test -p cloudroom-core --test guest_rejoin`.
    - The harness runs each `Disconnect` to the end before the next input, so the "rapid re-entry waits for the previous disconnect" scenario cannot fail in it; the ordering inside `Host` is only covered by `e2e_session`.
    - Found while porting: when the first server message is not `joined` (a new guest's `gid`, or an error), `core::connect_session` returns that one message and the rest arrive as events. So a guest's very first connection shows the "waiting" notice for a moment and the seat key arrives after the call returns. Same code as the old client; not changed.
- [x] One typed settings model. `logic::settings::Settings` replaces `SessionPrefs`, `AccountPrefs`, `StartupPrefs`, `SeatSettings`, and is re-exported as `core::Preferences`. A test pins the full key list. See O-2.
- [x] Event pump and effect executor (`app/src/host.rs`). Core events are drained on the main thread; core futures stay on core's tokio runtime; every reducer effect is either executed or forwarded as a `HostEvent`.
  - Verified in a sandboxed home folder: offline start with retries; guest → home and no account → username prompt against a local `cloudroom-server`.
  - Verified on 2026-11-11 with `e2e_session` against a local server: create a cloud, leave, rejoin by code into the kept seat, and the reconnect popup after the server is killed.
  - Resume at startup is checked by `tools/e2e.sh` since 2026-11-12: it starts a cloud with the `soak` example, kills the process, starts it again and expects the same cloud. Login is covered by `e2e_account`.
  - [ ] Not yet exercised: a real update download and install.
- [x] Layout module (`logic::layout`) and theme tokens (`logic::palette`).
- [x] Assets are inside the binary (2026-11-12). `app/build.rs` writes a table of `include_bytes!` entries for `client/resources/sounds` (111 wav, 8 json, 2.3 MB) and the three `client/assets/emoji_*` folders (174 files, 0.7 MB); `app/src/embedded.rs` looks files up in it. Word lists, changelog, icons and tray icons were already embedded.
  - `assets::resources_dir()` now returns an empty path, which tells core's asset resolver and the catalog loader to use the embedded files. Setting `CLOUDROOM_RESOURCES` to a folder that contains `sounds/` reads from disk instead (for trying new sounds without a rebuild). Emoji have no disk override.
  - A test checks that the embedded catalog matches the one built from the folder.
- [x] One-time notices have a new home: `notices.json` next to `settings.json` (`app/src/notices.rs`).
  - [ ] Decide whether to re-show notices once after upgrade, since the old webview `localStorage` record cannot be read.
- [~] Primitives (`app/src/ui/`), each checked against its baseline crop:
  - [x] `anim`: CSS cubic-bezier easing and a retargetable `Transition`. Reuse it for switch, toast and tip bubble.
  - [x] `button`: hover-scale button. One entity per button; the caller supplies a face closure that receives the current scale, so one primitive serves text buttons, pills, icon buttons and FABs. Sizes are in design units with `Unit::Stage` or `Unit::Fixed`. Used by Home. Hover, press and click hand-checked on macOS 2026-11-11.
  - [x] `field`: `TextField` (single line, one `normalize` hook for max length, upper-casing and filters) and `ChatField` (1–5 lines, Enter submits outside composition, UTF-16 cap). Used by Home's code input and the chat panel. Programmatic typing passes; Korean IME typing hand-checked on macOS 2026-11-11. `ChatField::set_value` now leaves the caret at the end.
  - [x] `tip`: `TipState` (show, hide, timed notice, shake) and a `tip()` element with presets for the `.tip`, surface, `.btn-notice` and `.notice-tip` looks. Paints through `deferred`, so it sits above later siblings. Hand-checked 2026-11-11. A hidden tip is still an empty child, so inside a `justify_between` row it must sit in an absolute wrapper (the session options rows do this).
  - [x] `switch`: both variants (`.switch` 51×27 with pin mark and disabled state; settings `.toggle-row` 50×26). Hand-checked 2026-11-11; the check found the 51 px variant shrinking inside a flex row so the knob overflowed, fixed with `flex_none` (also on `button`). The pin mark's separate CSS timings are collapsed into one 220 ms transition; the disabled look blends with the surface colour, so it is only right on surface-coloured cards. Added for the session screen: `controlled()` (a click only reports the wanted value; the owner sets the real one) and `set_dimmed` (looks disabled but still takes clicks).
  - [x] `slider`: volume slider with thumb hover scale and the following tooltip; emits `Changed` while dragging and `Committed` on release. No keyboard arrows. `without_tooltip()` drops the tooltip. Hand-checked 2026-11-11.
  - [~] `toast`: top-centre toasts, fixed px, auto-hide as in `showToast`. Decided 2026-11-11 after the hand check: toasts stack instead of replacing each other (a deliberate change from the old client); identical text restarts the timer instead of adding a copy; at most four show. Reworked, captured and hand-checked 2026-11-11. `hide_text` removes one toast by its text; `Root` uses it for the "waiting for the cloud" notice, which has no timeout.
  - [x] `modal`: message-and-buttons card with scrim, open animation, `keep-all` word wrapping, optional backdrop and Escape dismissal. Matches `session_leave_dialog_host` and `logout_dialog`. Hand-checked 2026-11-11. A card with no buttons (the offline popup) has no gap under the message.
  - [~] `scroll`: `ScrollArea`, a vertical scroll area with the native bar hidden, the fading 8 px thumb (shows on scroll or hover, hides 2 s later, track click and thumb drag) and 27 px edge fades. Presets for the settings content, emoji picker (`ScrollSpec::emoji(unit)`) and chat input bar positions; `without_bar()` with `ScrollSpec::plain(unit)` gives the fade-only variant; `scroll_to_bottom()` lands on the bottom of content whose height is not known yet; `handle()` gives the `ScrollHandle` for owners that must read or set the position while the area is being drawn (chat). Content is a closure, so a view or plain elements both work. Captured in `gallery_settings`; wheel, hover reveal and thumb drag are not hand-checked. See O-25.
  - [~] `dropdown`: button with chevron (both theme variants), list with selected and hover rows, opens upward when the room below is short (`with_clip` takes `ScrollArea::viewport()`), scrolls the selected row into view, closes on outside press, Escape or a second click. Emits `Opened` (for refilling the speaker list) and `Selected(id)`. Captured in `gallery_settings` through the real `open()` path; mouse interaction is not hand-checked. See O-26.
  - Every gallery takes an output folder to save PNGs and quit; without it the window stays open for hand checks.
  - CSS hover table for wiring (scale, duration; all `ease`, centre origin unless noted): `.create-cloud` 1.03/160ms origin 182,-58; `.droplet` 1.08/140 (fixed px); `.pill` 1.05/140; `.session-fab` 1.08/140; `.search-button` 1.05/140; modal buttons 1.04/140; `.profile-emoji` 1.05/140; `.chat-send` 1.08/140; account, logout, reset, logs, update and toast-action buttons 1.03/140; `.setup-extra`, `.setup-link` 1.03 with no transition; settings tabs 1.04/140; `.toggle-row > .notice-name` 1.07/140 origin left centre. Focus scale 1.012/150ms on `.code-entry` and `.chat-compose`. No `:active` scale anywhere.

## Phase 2: screens

In dependency order. Each screen subscribes to `Host` and handles the `HostEvent`s that belong to it.

- [~] 1. Prompt flow (six steps, error and lockout states). Driven by `account::Account`.
  - `app/src/prompt.rs`: `PromptCard`, a pure function of `account::PromptView` plus theme; it reports `PromptEvent`s and never touches the reducer. Captured for 20 scenarios × 3 themes (`gallery_prompt`) and compared by eye with the `prompt_*` baselines.
  - `app/src/root.rs`: the window's root. It shows the prompt card or Home by `Host::view()`, forwards prompt events to the account reducer, picks random nicknames (word lists are embedded with `include_str!`), opens the guest-confirm modal, focuses the input on `FocusInput`, and shows `Toast` effects. `main.rs` now opens `Root`.
  - Verified end to end on 2026-11-11 with `app/examples/e2e_prompt.rs` against a local `cloudroom-server` in a scratch `HOME`: username → password → confirm → handle → nickname → Home, with the new nickname in the greeting. The example refuses to start unless `settings.json` points at `http://localhost`.
  - `app/examples/e2e_account.rs` (2026-11-12, 22 checks, all pass against a local server): register, logout through its dialog, login of the existing account, a wrong password ("비밀번호가 올바르지 않습니다. (1/5)" in red, the field keeps its text), change nickname and change handle from Home, the lock after five wrong passwords (field disabled, "… 3분 뒤 다시 시도해주세요.", and the "← ID 다시 입력" link still works), and the guest path through its confirm modal.
  - Not yet exercised: the lock hint counting down to zero and unlocking, Back and the links by mouse. Needs a hand check with keyboard and mouse.
  - Known differences: in darkcloud the error hint is never red (a CSS specificity accident in the old client, reproduced on purpose); the submit arrow looks inactive while a request is in flight because `submit_enabled` includes `busy == 0` (the old `.active` class did not). (The butt-cap icon difference is gone: icons are SVGs since 2026-11-11.)
- [~] 2. Home. Rebuilt on `palette`, `layout` and the `ui` primitives: hover-scale create cloud, search and settings droplet, enter button hover, code input with focus scale. Compared by eye against `home_guest` and `home_code_typed` in all three themes (`cargo run -p cloudroom-app --example gallery_home [out-dir]`). Clicks and Enter emit `HomeEvent` (`Create`, `Join`, `Find`, `OpenSettings`); nothing forwards them to the session reducer yet, on purpose, because joining a cloud without a session screen would leave the user in a room they cannot see or leave. Since 2026-11-11 `Root` forwards them to the session reducer (`Enter { Create }`, `JoinClicked`, `FindClicked`). Added 2026-11-12: the "공개된 구름 찾기" and "설정" hover tips, the `returning` look of the search button (`Root` asks `latest_return_seat` on each sync), and notices anchored above the find or join button (`Home::notice`; a notice with no anchor or outside Home is still a toast). `gallery_home` captures five more scenes, compared by eye with `home_notice_empty_code` and `home_find_hover_tip`; `e2e_settings` checks that an empty-code join lands on the join button (11 checks). Not hand-checked: real hover on the two buttons.
- [~] 3. Settings shell, its 5 tabs, emoji picker.
  - [~] Shell (`app/src/settings.rs`, `SettingsPanel`): scrim, mirrored cloud, five tab buttons (hover scale, active state), content `ScrollArea`, version label with its tip, and the close droplet with the X. Closes on the droplet, Escape, or a press on the scrim outside the cloud outline. `Root` opens it from Home's droplet, remembers the last tab, and closes it when the prompt takes over. Compared by eye with `settings_sound`, `settings_sound_device_dropdown`, `settings_sound_scrolled` and `settings_display` in all three themes (`cargo run -p cloudroom-app --example gallery_settings [out-dir]`, which fills the sound tab with a stand-in body). Mouse and keyboard are not hand-checked.
  - [~] Tab bodies (2026-11-11): `app/src/settings/{sound,display,notify,system,account}.rs`, built as flex columns from the helpers in `settings/rows.rs` (heading, toggle row, dropdown row, accent button). The vertical gaps come from the old `top` differences; nothing is absolutely placed.
    - Each tab is a pure view of `settings::Model` (settings, theme, device list, pack choices, notification sounds, `is_mac`) and reports `TabEvent`s; it never touches the host. `SettingsPanel::new(model, ..)` builds all five and re-emits their events as `SettingsEvent::Tab`; `set_model` replaces `set_theme` and `set_body`.
    - `Root` turns the events into host calls: `Host::edit_settings` (diffs old and new settings and tells core about logging, input logging, alpha rows, chat alerts and the output device; a slider drag syncs sound without saving), `reset_settings` (new `Settings::reset_preferences` in `logic`, with the JS defaults 30/100 rather than the file defaults), `refresh_devices`, `preview_notification`, `open_log_folder`. Reset asks through a modal; logout and the two "leave the cloud first" dialogs come from `account.dialog_view()`. `CloseSettings` and `OpenSettingsAccountTab` are handled.
    - Sound: three volume blocks (label and slider left, dropdown right), six toggles, and the channel balance row with its note-shaped thumb (`BalanceSlider`, a small view in `sound.rs`). Display: system-sync toggle, theme dropdowns, the chat sample drawn at real chat px, and the chat size slider. Notify: toggles plus the preview names (hover scale 1.07 and "미리 듣기" tip). System: all toggles, idle dropdown, log rows that appear with logging, open-logs and reset buttons. Account: emoji button with tip, names, change buttons, logout.
    - Compared by eye with `settings_sound`, `settings_sound_scrolled`, `settings_sound_device_dropdown`, `settings_display`, `settings_display_chat_scale_130`, `settings_display_system_sync`, `settings_notify`, `settings_system`, `settings_system_logging_on`, `settings_system_scrolled`, `settings_account` and `settings_account_guest`; rows land within about 2 px. `gallery_settings` now shows the real tabs without a host (edits apply to its own model) and captures 13 scenes × 3 themes.
    - Checked end to end with `app/examples/e2e_settings.rs` in a scratch `HOME` (7 checks pass: edit saves, drag does not save, theme switches live, logging rows appear, reset restores preferences and keeps the account).
    - Not hand-checked: every mouse interaction (switches, sliders, the balance drag, dropdowns inside the scroll area, preview click and sound, buttons), and the logout, change-nickname and change-handle flows against a server. See O-30 to O-33.
  - [x] Version click opens the changelog dialog at the newest release (2026-11-11).
  - [x] Dev-build hash row above the version, with the build-time tip (2026-11-12). `settings::Model::build` carries the hash and build time. The "개발자 도구" button is left out on purpose: it opened the webview's devtools, which do not exist here. Compared by eye with `settings_dev_build`.
  - [~] Emoji picker (2026-11-11): `app/src/emoji_picker.rs`, `EmojiPicker`. A 400×306 card with an 8-column grid in a `ScrollArea`, the current emoji highlighted. It takes a `Unit`, so the session profile can reuse it at fixed px later.
    - `SettingsPanel` owns it: the account tab's `TabEvent::PickEmoji` opens it and is no longer forwarded. A choice goes out as an ordinary `TabEvent::Edit` that sets `settings.emoji`, so `Root` and the gallery needed no new code. Escape closes only the picker; a press outside the card closes it; the close droplet stays above it and still closes settings.
    - The list comes from `emoji::picker_ids()` (the `emoji_profile` folder, then `emoji_profile_custom`, each sorted), read from disk on each open.
    - Compared by eye with `emoji_picker` and `emoji_picker_scrolled` in all three themes (`gallery_settings` captures `emoji_picker`, `emoji_picker_scrolled` and `emoji_picked`). Mouse is not hand-checked. See O-33 and O-35.
- [~] 4. Session: member grid, FABs, options and mute popups, context menu, profile dialog (2026-11-11).
  - Host: `Host` owns `room: RoomState`. After every session input it copies the reducer's values into it (members, code, slots, public, chat, lock time, my emoji from settings and idle state, saved user volumes); seats and this-cloud volumes live only in the room state. It now runs the audio effects (`ResetSeats`, `SyncSeats`, `SyncSoundState`, `Receive`) and the profile effects itself, so the sound state sent to core carries the members, their packs, volumes and seats (closes O-5).
    - Room actions on `Host`: `set_room_public`, `set_room_chat`, `toggle_pin`, `toggle_mute_others`, `set_user_volume`, `toggle_user_mute`, `request_profile` (4 s timeout, then a 1 s refresh while the dialog is open), `close_profile`, `notice_book`.
    - `HostEvent::Spoke(slot)` is emitted for each incoming input event of a member who is not muted, and for my own `global-input` (at most every 100 ms). `session-binary` no longer notifies the whole UI, only this event.
    - `mute_others` is switched off whenever the view is not Session, as the old `render()` did.
  - Screen (`app/src/session.rs`, `SessionScreen`): a pure view of `session::Model` (member rows, options view, per-member menu views, volume, mute) that reports `SessionEvent`s. Fixed px everywhere except the cloud, which follows the stage.
    - `session/cloud.rs`: the cloud is four circles and a rectangle painted as quads. The four-stop vertical gradient is painted band by band under a content mask, because GPUI gradients have two stops. `color_at(y)` gives the cloud colour at a height.
    - Members: a two-column grid (one column while chat is on) inside a bar-less `ScrollArea`, placed by `layout::SessionFrame`. Rows fade in and slide when they enter or move (`room::diff_rows`), the speaking disc fades over 100 ms and stays 160 ms, mute-all shrinks the emoji and draws it in greyscale, offline rows are dimmed. Hovering shows the host / offline tip; a click asks for the profile; a right click opens the member menu.
    - Corner buttons: leave, mute (left click toggles, right click opens the speaker volume popup) and more, with their tips. Options popup: code with the copy hint and "복사 완료 !" tip, public and chat switches with the pin mark, pin tip, blocked tip with shake, and the host-only tip. Popups and the menu close on a press outside them or on Escape.
    - `session/menu.rs` (`MemberMenu`): profile, user volume slider, mute. `session/profile.rs` (`ProfileDialog`): emoji (clickable on my own profile), names, three stat rows; the join date uses the current UTC offset.
  - `Root` shows the screen for `View::Session` and owns the dialogs: leave confirm (tells the reducer through `LeaveDialogChanged`), the first-time public and chat notices followed once by the pin tip (recorded in `notices.json`), the profile dialog and its emoji picker at fixed px.
  - `cargo run -p cloudroom-app --example gallery_session [out-dir]` captures the scenes × 3 themes without a host, named after the `session_*` baselines (29 scenes for this step; 38 with the chat scenes of step 5). About a dozen were compared by eye with their baseline (the 3- and 8-member lists, the options popup with pin tip, host-only tip and locked chat, mute popup, member menu, profile, emoji picker; mostly cloudroom, one or two each in pastel and darkcloud). Where compared, positions match within 1 px, which is the extra window pixel of O-12. Six more were compared side by side on 2026-11-12 (leave dialog as host in pastel, chat notice in darkcloud, copy tip in pastel, muted member menu in darkcloud, non-host options in pastel, mute-all in darkcloud): all match within 1–2 px. The rest of the other-theme captures are still not compared one by one.
  - Checked end to end with `app/examples/e2e_session.rs` and a local server (29 checks pass): create, notices, public and chat switched by the server's answer, pin and blocked switch, volume drag and save, mute-all saved and cleared on leave, profile arrival and refresh, a second participant's row, speaking events, user mute, offline row after they leave, leave, rejoin by code, and the offline popup after the server is killed. The second participant is `cargo run -p cloudroom-core --example e2e_peer <server> <out>` (added 2026-11-12; the earlier Node script was never in the repo): it joins with the code from `<out>/code.txt`, keeps sending key input, and leaves when `<out>/peer-leave.txt` appears. `tools/e2e.sh` starts it, so the four participant checks now run instead of being skipped.
  - Not hand-checked: every mouse interaction (hover tips, right clicks, slider drags, press-outside closing, Escape), the animations, and anything with real audio. See O-36 to O-38.
  - The dev-build input counter needs a dev build to show. The macOS input-monitoring prompt is handled since 2026-11-12 (Phase 3).
- [~] 5. Chat: list, link tips, compose field, rate-limit bubble (2026-11-11).
  - Host: `Host` owns `chat: ChatState` and `limiter: ChatLimiter` and runs every `ChatEffect` itself (`on_chat`): restore from the history in `joined`, receive (sound, unread mark, taskbar flash, notification), server block, clear on leave.
    - Chat actions on `Host`: `send_chat` (returns `Sent`, `Blocked` or `Empty`; a locally blocked message is still sent, as before, see 1.2), `set_chat_draft` (goes to the reducer without notifying the UI, since it runs per keystroke), `chat_seen`, `chat_show_older`, `open_link`, `chat_model`.
    - New `HostEvent`s: `ChatReceived { mine, inactive }`, `ChatRestored { draft }`, `ChatBlocked { restore }`, `ChatSendFailed(text)`. `session::Effect::Chat` is no longer forwarded.
    - "Client active" is window focus (told by `Root`) and window visibility together. Two one-shot jobs re-render when the cooldown ends and when the calm bubble expires.
    - The drawable lines are cached in the host and rebuilt only when the log, the 24-hour setting or the local date changes.
  - Panel (`app/src/session/chat.rs`, `ChatPanel`): a pure view of `chat::Model` that reports `ChatEvent`s (`Draft`, `Send`, `Seen`, `Older`, `OpenLink`); `SessionScreen` re-emits them as `SessionEvent::Chat` and `Root` hands them to the host. Fixed px; only the message list follows the chat-size setting.
    - Layout is a flex column: the list (`ScrollArea` without a bar, fades in the cloud colour) takes the free height and the compose box sits under it at its natural height.
    - List: head row (emoji, nickname cut with `..` by `fit_chat_nick`, time), follow-up lines 4 px apart, the "읽지 않은 메시지" divider. Lines with links are `InteractiveText`: hover underlines and shows "링크 연결" above the link, a click opens it.
    - Scrolling: stays at the bottom while it is there (also across resizes), keeps its place while scrolled up, and stops at the unread divider when a message arrives in a background window. Scrolling within 60 px of the top loads 100 older lines; the new height is measured before painting, so the line being read does not move.
    - Compose: `ChatField` in a rounded box, the focus grow, the send button inside the box for one line and below it from two lines on (the mode is always decided at the narrow width), dimmed while empty or in cooldown, shake, and the "진정하세요" bubble growing out of the button.
    - `SessionScreen` draws the panel as a cached view, so frames caused by the speaking discs do not lay the chat out again (see O-37).
  - `gallery_session` has nine more scenes (38 in all): empty, 12 lines, scrolled up, link hover, one-line and three-line drafts, unread divider, calm bubble, and `session_m3_chat_older_loaded` (250 lines; line 151 must stay at the top after the older 100 load). Compared by eye with the `session_m*_chat_*` baselines in cloudroom and one in darkcloud: rows land within 1–2 px; wrap points and the bubble width differ with the font.
  - `e2e_session` has ten more checks and all pass against a local server: draft remembered, send and echo, input cleared, whitespace ignored, ten in ten seconds allowed, the eleventh blocked with the bubble and the text kept, bubble gone after the cooldown, history back after leaving and rejoining.
  - Not exercised: a chat message from another participant in the running app (the unread divider, sound and notification rest on the logic tests and the gallery; `e2e_peer` sends input only, not chat), the server's own `chat_blocked`, and a failed send.
  - Not hand-checked: typing with the Korean IME in the real box, Enter and Shift+Enter, the send button in both positions (below the box it sits outside the panel's bounds), link hover and click, wheel scrolling and the stick-to-bottom rule, the bubble and shake animations, resizing. See O-39.
- [~] 6. Remaining overlays: update popup, offline, leave/return/notice dialogs, dev-build badge.
  - [x] Leave, public notice, chat notice and pin tip dialogs (2026-11-11, with the session screen).
  - [~] Return dialog (`ViewEffect::ReturnDialog`): a modal with "돌아가기" and "무작위 참가" that closes on a backdrop press. Built 2026-11-11, not exercised: it needs a remembered public seat.
  - [~] Offline popup (2026-11-11): a button-less modal shown while `session.is_offline()`, hidden while settings is open, with a settings droplet drawn above it. Seen in `e2e_session` after killing the server; the reconnect itself (server coming back) is not exercised.
  - [x] Update popup and dev-build badge (2026-11-12): `app/src/overlay.rs`, `UpdatePopup` and `DevBadge`, both fixed px at the top left.
    - `UpdatePopup` is a pure view of `startup.update_popup()` and reports `UpdateEvent::Start`. `Root` turns that into `startup::Input::StartUpdate` with the room code while joined, and re-syncs on `RefreshUpdatePopup`. It is drawn above settings and below every modal.
    - `DevBadge` appears when `startup.build_hash()` is not empty (every debug build). Its tip text is built at the moment the cursor enters, as before.
    - `cargo run -p cloudroom-app --example gallery_overlay [out-dir]` captures the four popup states and the badge tip × 3 themes. Compared by eye with `home_update_*` and `home_dev_build_badge_tip`: positions match within 1–2 px; the popup is about 4 px narrower with the system font.
    - `e2e_settings` has two more checks (9 in all, all pass): an injected `update-info` shows the popup, and a press removes it with the "이미 최신 버전이에요." toast (a dev build answers "no update" without asking the server).
    - Not exercised: a real download and install (progress text, the failure state against a server, restart). Not hand-checked: hover on the button and the badge. See O-40.
  - [~] Changelog dialog (2026-11-11): `app/src/changelog.rs`, `ChangelogDialog`. One release at a time in a 520×480 card: heading (tagline, date, version), sections with bullet items, the close X, top and bottom fades, and the two overscroll hints. Paging is driven by `logic::changelog::ChangelogPager` from wheel events anywhere in the window; the 1.8 s idle reset is a timer in the view.
    - `Root` opens it from the settings version click (newest release) and from `startup::Effect::OpenChangelog` (the running version; see 1.1, which means this never fires today). It closes on the X, Escape or a press outside the card, and hands the keyboard back to settings.
    - Compared by eye with `changelog_dialog` in all three themes; `gallery_settings` also captures a long release scrolled to the bottom with the "older" hint and a release with a tagline with the "newer" hint.
    - Not hand-checked: real wheel and trackpad paging (counts, hint timing, the switch landing at the top or bottom), the close button, Escape. See O-34.

Every effect now has a home. `ApplyTheme` and `ListenSystemTheme` need nothing: `Root` reads the theme on each sync and observes the window appearance.

## Phase 3: platform shell

The shell lives in `app/src/shell.rs` (2026-11-12). `main.rs` calls `claim_single_instance` first, `prepare` before `run`, and `attach` after the window is open and the host has begun. `Shell` observes the host and follows four settings by itself: tray, menu-bar-only, start-with-system and sleep-on-minimise.

- [~] Tray and menu bar item; close and hide behaviour; Dock visibility. `tray-icon` 0.25 with the old icons, one menu item ("Cloudroom 종료"), left click shows the window. Close hides on macOS always and on Windows while the tray is on; otherwise it quits. The Dock icon hides only with "메뉴 막대에서만 표시" and the tray both on, and returns on show or Dock reopen. Cmd+Q and an app menu with one quit item are new (Tauri supplied them before).
  - `e2e_shell` (macOS, scratch `HOME`, no server needed) passes 16 checks: hide on close, show, tray on and off, Dock policy, second instance.
  - Not exercised: a real click on the tray icon and its menu, a real Dock click, Cmd+Q. Windows: `e2e_shell` passes 17 checks there since 2026-11-12 (O-44); a real tray click is not exercised either.
- [~] Autostart with `--minimized`; single instance.
  - Autostart uses `auto-launch` 0.6 with the same name ("Cloudroom"), path rule and LaunchAgent mode as `tauri-plugin-autostart`, so it rewrites the entry the old client made. A failed change rolls the switch back with the old toast. Checked in `e2e_shell`: the plist appears with `--minimized` and is removed again.
  - Single instance uses the same socket (`/tmp/com_cloudroom_desktop_si.sock`) and, on Windows, the same mutex, window class and `WM_COPYDATA` mark as `tauri-plugin-single-instance`, so the old and new clients also exclude each other. Dev builds use their own name (`…_si_dev.sock`, `…-dev`), so a debug build can run next to the installed app. See O-41.
  - `--minimized` now hides the window on macOS (and on Windows with the tray on) instead of minimising it (closes O-11). Smoke-run only: the process stays up; nobody looked at the Dock.
- [~] Taskbar flash: Windows now uses `FlashWindowEx` and can stop (unverified); macOS still only asks for attention (O-4). Notification avatars are generated (see 3.16 above).
- [~] macOS input-monitoring prompt (2026-11-12). `Root` shows the old dialog ("시스템 설정" / "나중에") when `core::input_access()` is false: once when Home first shows and on every entry into a cloud. It asks the system at the same time, polls once a second and closes by itself when access is granted. The button opens System Settings when macOS has already recorded an answer.
  - Only the real binary turns it on (`Root::enable_input_access_prompt` in `main.rs`), so examples never raise the system permission prompt.
  - Compared by eye with `home_mac_input_access_dialog`; `e2e_settings` opens the dialog without asking the system and closes it with "나중에" (10 checks in all).
  - Not exercised: the real flow (system prompt, the poll closing the dialog after access is granted, the System Settings jump). It needs a person at the machine, and a build without the permission.
- [~] Window minimum size (714×519 is set at creation) and aspect limits; no maximise or fullscreen. macOS: `core::macos_window::restrict` is applied to the GPUI window and now also greys the green button. Windows: `shell/windows.rs` subclasses the window (`WM_SIZING` clamp, `SC_MAXIMIZE` and caption double-click blocked, `WS_MAXIMIZEBOX` cleared, `WM_INPUT` forwarded to core, window icons). The clamp maths has tests that run on any platform.
  - Not hand-checked on macOS in the real app: drag every edge and corner (the spike passed the same code path).
  - Windows code compiles and links in the real crate since 2026-11-12 (O-44). The subclass, clamp and raw-input forwarding have not been tried by hand.
- [~] Follow system light/dark theme. `Root` picks the theme with `ThemeId::effective(settings, system_dark)` from `window.appearance()` and re-syncs on `observe_window_appearance` (2026-11-11). Not hand-checked by switching the OS appearance.
- [x] "최소화 시 절전 모드" removed (2026-11-13). It only chose the WebView2 memory mode (and, on macOS, whether display messages were held back while hidden). The GPUI app has no WebView, so the setting, `Settings.sleep_on_minimize`, the startup `SetSleepOnMinimize` step and `core::set_sleep_on_minimize` are gone. Display messages are now always held back while the window is hidden. Old `settings.json` files may still carry `sleepOnMinimize`; it is ignored.

- [x] Hidden-window memory (2026-11-13, Windows, `dist`, local server). After the window has been minimised or hidden to the tray for 30 s (`CLOUDROOM_TRIM_DELAY_MS`), `Host` calls `core::trim_working_set()` (`EmptyWorkingSet`); a show or a new hide cancels the timer. Measured at Home: working set 78 MB -> 9 MB and private working set 21 MB -> 3 MB, and after a restore it settles near 21 MB / 7 MB (not back to 78). Minimised and tray-hidden behave the same. Commit size (about 108 MB) is unchanged. In a cloud with a peer sending a chat line every 2.5 s: 86 MB -> 11-13 MB while hidden. Holding display messages back while hidden saved no memory (13.4 MB with it, 11.8 MB without), so `core` now delivers them at once: no queue, no burst on show, `deferrable_message` and `cachefile::record_ticket` are gone. One run each, so differences of 1-2 MB are noise. Real `dist` exe in a public chat cloud with a peer (`e2e_peer --random --chat 2500`), 15 s trim delay: tray-hidden and minimised alike, 77.8 MB -> 9-10 MB working set and 24 -> 3-4 MB private working set, back to 23-31 MB / 8-9 MB after a restore; commit stays near 116 MB.
- [x] Chat history is kept per account (2026-11-13). `core::cachefile` stores rooms under `"<owner>|<code>"`, where the owner comes from `Settings::chat_owner()` (`user:<name>`, or one shared `guest`) and is pushed to core by `Host` whenever it changes. Logout no longer clears the cache (the `ClearChatCache` effect is gone); another account joining the same code sees nothing of it. A join only gets history for the current owner and a not-signed-in state gets none. History written before this change has no owner: the first account that opens that room takes it over. The 18 h limit after leaving and the 1000-line limit are unchanged.
- [x] Chat history is kept 36 h after leaving (was 18 h). Expired rooms are deleted when the app starts, when a room is joined and when a room is left; there is no timer, so a long-running app keeps an expired file entry until the next of those (it is never shown: a join prunes first).
- [x] Guests have their own emoji (2026-11-13): `Settings.emoji_guest` (`emojiGuest`), read and written through `Settings::emoji()` / `set_emoji()`, which pick by `is_guest`. A settings file from before the split keeps its `emoji` as the guest emoji when it is a guest file.
- [x] The login token lives in the OS vault, not in `settings.json` (2026-11-13). `core::secrets` wraps the `keyring` crate (Windows Credential Manager, macOS Keychain, Linux Secret Service over D-Bus via zbus, no system libdbus). One entry, service `Cloudroom`, account `login-token`. On load a token found in `settings.json` is moved to the vault and the file is rewritten without it; on save the token goes to the vault and is not written to the file; saving without a token (logout) deletes the entry. If the vault is unavailable (for example Linux without a Secret Service) the token stays in `settings.json` so the login survives, and the reason is written to the diagnostic log. Runs with `CLOUDROOM_HOME`, or with `CLOUDROOM_NO_VAULT=1`, never touch the real vault (`tools/e2e.sh` sets it); `CLOUDROOM_VAULT_ACCOUNT=<name>` re-enables a vault entry with an isolated name for the ignored tests (`cargo test -p cloudroom-core --test vault_migration -- --ignored`, `--lib secrets -- --ignored`). Not tried on macOS or Linux.
## Phase 4: packaging and update path

Packaging is one Rust tool, `tools/package` (`cloudroom-package`, 2026-11-12), which replaces the three Node scripts for the GPUI client. The old scripts and `client/release/` are untouched. Output goes to `release-gpui/` (ignored by git) unless `--out` or `CLOUDROOM_RELEASE_DIR` says otherwise. It builds with the new `dist` profile (`release` plus thin LTO, one codegen unit and `strip`), which lives in the root `Cargo.toml` and does not change the old client's release builds.

- [~] Windows: `cargo run -p cloudroom-package -- win` builds the app and the unchanged installer stub, then writes `Cloudroom64Setup.exe` and `client-version.json` in the old format (brotli quality 11, window 24, same trailer). A test reads the file back the way `installer/src/payload.rs` does. Run on Windows 2026-11-12: it builds the app (31 MB exe) and the installer stub and writes a 9.4 MB `Cloudroom64Setup.exe` whose SHA-256 matches `client-version.json`. Nobody has run the setup exe or the installed app yet; that installs over the real client, so it is left for a person.
  - The installer expects the app to be `cloudroom.exe`; the GPUI binary is `cloudroom-app.exe` (the name `cloudroom` is taken by the Tauri crate in the same workspace). The payload is just bytes and the installer writes it as `APP_EXE` (`cloudroom.exe`), so nothing needs renaming.
  - Exe icon and manifest are written but untested (3.15).
- [x] macOS: `cargo run -p cloudroom-package -- mac` assembles `Cloudroom.app` (same bundle ID, executable name `cloudroom`, icon), signs it ad hoc, and writes `Cloudroom.dmg`, `Cloudroom.app.tar.gz` and `client-version-mac.json`. Run on 2026-11-12: signature verifies, the plist lints, the archive holds the bundle at its root as the updater expects. Builds are not notarised, so input-monitoring permission resets on every rebuild (2.6).
  - Sizes on arm64: binary 25.5 MB (37 MB without the `dist` profile; the Tauri binary was 22 MB plus the system WebView), update archive 12.5 MB, DMG 14.3 MB.
  - Not done: the DMG has no background picture or icon layout (Tauri drove Finder with AppleScript for that); it is a plain window with the app and an Applications link. No universal build; the tool builds for the host architecture only.
  - Not done: nobody has opened the packaged app. Launching it from here would use the real settings and server and raise the input-monitoring prompt, so it is left for a person.
- [x] `cargo run -p cloudroom-package -- dev` replaces `dev-build.mjs`: it builds with the git hash in the environment and starts the binary. It does not kill a running copy first.
- [ ] Check dev-build notifications on macOS (hard-coded bundle ID, 3.12).

## Phase 5: parity QA and cutover

- [ ] Full visual pass over the matrix; animation timing check at sampled frames.
- [~] Soak test in a live room for input latency and memory. First numbers, 2026-11-12, arm64 macOS, `dist` profile, **both displays asleep** (so no frames were presented and rendering cost is not included):
  - Tool: `app/examples/soak.rs` opens the window like the real binary but without the single-instance check, tray or input-monitoring prompt, so it cannot disturb the installed app. `HOME=<scratch> target/dist/examples/soak <seconds> [--create <dir>]`; with `--create` it starts a cloud and `e2e_peer` can join it.
  - Memory (`footprint -p`, physical footprint): new client 47 MB in one process at Home, a few seconds after launch. The installed Tauri 0.1.x app, running in the background at the time, was 34 MB + WebKit GPU 16 MB + WebContent 36 MB + Networking 6 MB = about 92 MB. `ps` RSS is not comparable (new 112 MB resident; the old app's pages were mostly compressed after hours in the background).
  - CPU: 0.11 s of CPU over 20 s idle at Home; 0.15 s over 20 s in a cloud with one peer sending about 7 key events a second.
  - Windows, 2026-11-12, display on, `dist` profile, `soak` with a scratch `CLOUDROOM_HOME` and a local server, CPU as a share of one core: Home 0.47 % (30 s), the first-run prompt 0.86 % (20 s), an empty cloud 0.47 % (20 s), a cloud with `e2e_peer` sending a key every 150 ms 3.51 % before and 0.62 % after the O-37 change (20 s each, one run each). With `tools/bench.ps1` on the real binaries and a fresh profile the user measured, as medians: first drawn frame 225 ms against 769 ms for Tauri, memory 58.6 MB against 112.1 MB, idle CPU 1.09 % against 0.62 % (10 s windows, so within noise; a fresh profile shows the prompt, whose caret blinks). The busy-cloud case has no Tauri number.
  - Still to do with a person at the machine: the same measurements with the display on (O-37, the speaking redraw, only costs when frames are drawn), both apps freshly launched and in the same cloud, and input-to-sound latency.
- [ ] Ship as an opt-in dev build before the auto-update cutover.
- [ ] Remove `client/src`, `client/src-tauri` and the Node toolchain after one stable release.

## Open items to revisit

### From this round of work

- **O-1. The three reducers overlap.** Each ported its own copy of the start flow, `/api/me` handling and offline detection. The host assigns one owner per flow (startup: boot and updates; account: prompts; session: connection and offline) and three hooks were added for that: `session::Input::Resume` with `Effect::ResumeFinished`, `session::Input::ShowOffline`, `startup::Input::CheckForUpdate`. `session::Input::Start` is unused. The duplicate code should be removed once the screens settle. `session::View` can also disagree with `account::View` between Home and Prompt; `Host::view()` is the one to trust.
- **O-2. Settings loading changed.** A key with the wrong type (including `null` for a non-optional key) now falls back to its default alone; before, core reset the whole file. Values the old JS tolerated, such as a string `channelBalance` or a number in `mutedUsers`, now read as defaults. Unknown keys are dropped on save, as core always did, so a key added later by the GPUI client would be lost if the Tauri client saves the same file. This supersedes 7.13 and the "unknown keys are preserved" note in the findings.
- **O-3. "Hidden" includes fully covered on macOS.** GPUI reports a fully occluded window as hidden, so messages are deferred and chat notifications fire when the window is merely behind another one. Tauri did this only when minimised or in the tray. Revisit in the platform shell.
- **O-4. Taskbar flash cannot be stopped.** GPUI offers `request_attention` only.
- **O-5. Resolved 2026-11-11.** The host owns the `RoomState` and passes it to the sound state.
- **O-6. `sounds::AudioSettings` is still a separate view of the settings.** It is built from `Settings` by a serde round trip. It could become a method on `Settings`.
- **O-7. Greeting text shadow is not drawn** (light themes). GPUI text has no blur shadow. Accepted deviation unless the shadow spike finds a cheap way.
- **O-8. Home details not yet confirmed against the CSS:** whether the cloud gradient spans cloud-local y 8..318 (4.5), and whether the greeting still uses the hand-rolled local-time helper (4.10).
- **O-9. Resolved 2026-11-11.** `room::tests::placement_json_matches_js_number_format` now sorts keys before comparing, so it passes with or without serde_json's `preserve_order`.
- **O-10. Running the app uses the real settings file and server.** For experiments, run with `HOME` pointed at a scratch folder and `serverUrl` pointed at a local `cloudroom-server` (`PORT=… CLOUDROOM_DATA=…`).
- **O-11. Resolved 2026-11-12.** `--minimized` hides the window on macOS, and on Windows while the tray is on.
- **O-12. The window opened one pixel wide.** The window-limits spike read back a 952×692 content size for a 951×692 request.
- **O-13. Windows font order.** The CSS stack lists NanumBarunGothic before Malgun Gothic, so Windows users with Nanum installed see Nanum in the Tauri app; the GPUI app goes straight to Malgun.
- **O-14. Spike examples are throwaway.** `app/examples/spike_*.rs` and the `[dev-dependencies]` block (`gpui` with `test-support`, `image`, `tray-icon`, `futures`, `objc2`, `raw-window-handle`) are committed for reference. Promote what the real code needs and delete the rest.
- **O-15. No letter-spacing.** The room-code input shows typed text without the 0.08em tracking; the input engine has no hook for it. Options: accept, or draw the code ourselves over a hidden input.
- **O-16. Hover colour changes are instant.** The CSS fades background and colour over 0.15 s (search, enter, pill and others). The button face only gets `hovered`; a face that wants the fade has to run its own `Transition`.
- **O-17. The create-cloud hit area is a rectangle.** The CSS clips it to the cloud outline (`.cloud-hit`). Ours is the 500×330 box around the cloud.
- **O-18. Input caps apply after commit.** A character typed past a field's limit may show for a moment before it is cut, and a Korean syllable being composed at the limit is cut when it commits. Check by hand; the fallback is a `validate` pre-check for pure length rules.
- **O-19. `use gpui_kit::*` breaks `#[test]`.** The glob brings in GPUI's `test` macro and the build fails with a recursion-limit error. In such modules import names explicitly in `mod tests`, or write `#[core::prelude::v1::test]`.
- **O-20. Hand checks for the first primitives passed** (macOS, 2026-11-11): `gallery_home`, `gallery_button`, `gallery_field` including the Korean IME. Still unchecked: the cloud shadow on a Retina display, and everything on Windows.
- **O-21. What scales with the window and what does not.** Only `#stage` (sky, prompt, home, session, settings) is scaled by k. Since 2026-12-22 k covers the window only up to a width of 1600 px (`layout::Stage`); above that the clouds come loose from the edges until they are fully visible, then everything grows again. The droplet, session controls, update popup, offline popup, every modal, the changelog and the toast are siblings of `#stage`, so they stay at fixed px and are placed relative to the window. The real-app captures at 1160×782 confirm it (card 320 px wide, droplet 35 px). Use `Unit::Fixed` and `u = 1` for them and their tips.
- **O-22. GPUI shadow blur is a gaussian sigma.** CSS `box-shadow` blur is twice the sigma. `theme::box_shadow` halves it; any hand-built `BoxShadow` must do the same.
- **O-23. Layering uses `deferred` priorities.** Tips use priority 1, dropdown lists 2 and the toast 10,000; the modal relies on being the last child. Settle one order (tip < modal < toast, as the CSS z-indexes 30/40/30 roughly say) when the first screen combines them. Half settled 2026-11-12: everything `Root` draws above the screen is a layer in `app/src/layers.rs`, and the order of the `Layer` enum is the order on screen (candidate 3 in `PLAN-architecture.md`). Still open: a tip or dropdown list of the screen below is `deferred`, so it paints over a dialog until it has faded.
- **O-24. Hand checks for the second batch passed** (macOS, 2026-11-11) for tip, switch, slider and modal, with the two changes noted under the primitives (switch shrink fix, stacking toasts). The reworked toast and the prompt card (`gallery_prompt`) were hand-checked the same day.

- **O-25. Edge fades are an overlay, not a mask.** GPUI has no `mask-image`, so `ScrollArea` paints a gradient of the background colour over the content. That matches the CSS only on a flat background (settings cloud, cards). The session member area sits on the cloud's vertical gradient, so `ScrollArea::set_fades(top, bottom)` takes one sampled cloud colour per edge (2026-11-11). Over a 27 px fade the gradient still moves a little, so a faint band is possible; not checked with an overflowing list.
- **O-26. Dropdown differences from the CSS.** The list is drawn with `deferred`, so it is not clipped by the settings content area as `.dd-list` is; instead it closes when its button moves (scroll, window resize). It appears two frames after the click (one to measure, one to scroll to the selected row). Its thin scrollbar is a painted thumb that cannot be dragged. The disabled-dropdown tip (css L501) is left to the caller.
- **O-27. Settings closes on press, not on click.** The old overlay closed on a full click whose target was the scrim; ours closes on mouse-down outside the cloud outline (a 12-step flattened polygon of the path).
- **O-28. Home is still live under nothing but the scrim's `occlude`.** Home's own droplet stays drawn under the panel's close droplet at the same spot. If the droplet ever moves to `Root`, drop the panel's copy. There are now four droplets at the same spot (Home, session screen, settings panel, and `Root`'s own above the offline popup); one in `Root` would replace them all. Since 2026-11-12 the fourth is the `OfflineDroplet` view on its own layer; merging the four was left out of candidate 3 because it changes which element a press reaches and needs a hand check (`PLAN-architecture.md`).

- **O-29. Styling simplifications found on 2026-11-11, not yet done.** (Done the same day: colour mixing, hover progress and text measuring moved to `ui::style`; `Unit::k` replaces three copies of the scale lookup; settings tabs are a flex column; icons are the original SVGs drawn with `svg().data(..)` from `ui::icon`, no asset source needed, with round caps; the Home enter button and the prompt submit and eye buttons are plain `div`s with `.hover()`.) Hover scaling of the SVG droplet and search icons re-rasterises per size and is not hand-checked for shimmer.
  - Buttons that scale need a fixed size, so the prompt pills, modal buttons and toast action measure their label first. Letting `Button` size itself from its face would remove the measuring, at the cost of a one-frame-late scale box.
  - The toast stack measures each card and animates a `y` per card. A flex column with a gap would be far less code, but cards below a dismissed toast would jump instead of slide.
  - Home's right column (greeting, "구름 찾기", code entry, search) is absolute. The entry row could be flex; the rest sits on cloud art and should stay.
  - Two ways to name a colour: `t.hl` and `rgba(t.pal.hl_soft)`. Converting the whole palette once in `Theme` would remove the `rgba(..)` calls.

- **O-30. Resolved 2026-11-12.** The four system toggles are followed by the platform shell, including the autostart roll-back with its toast.
- **O-31. Settings details that differ from the old client.** The volume dropdowns sit 2 px lower than a centred row would put them, matched with a margin. The disabled balance slider is covered by an invisible blocker instead of `pointer-events: none`. The chat sample's clock is read at each repaint, not when the tab is drawn. The device and pack dropdowns have no disabled state (the CSS has one, the old markup never used it). The diagnostic log lines for "listen-self" and "logging enabled" are not written.
- **O-32. Every settings change re-syncs all five tabs.** `Root::sync` builds a new `Model` (a full `Settings` clone per tab) on each host notify, including every slider drag step. It is cheap today; if it shows up, pass the model as an `Rc`.
- **O-33. Emoji SVGs are rasterised at a fixed size.** (Since 2026-11-12 they come from the binary, not from disk, so the first-open delay below is only decoding.) GPUI draws an SVG image at its intrinsic size, so `emoji.rs` writes a width and height into the root tag: 96 px for emoji shown at 48 px or less, 144 px above that. Sharpness on Retina is not hand-checked. Images load asynchronously, and the picker's first open is visibly slow in a debug build: after 600 ms only the already-cached emoji was drawn in the capture, the other 47 visible cells were still empty. Later opens are instant. Measure in a release build; if it is still visible, load the images when settings opens. The same delay shows when a member is first drawn muted or small: that is a different raster size, so the emoji is blank for the frames it takes to decode (seen in the `e2e_session` capture `7c_guest_muted_menu`, where the muted row has its disc but no emoji yet). Check by eye whether this flickers in a visible window.
- **O-34. Changelog differences from the old client.** The heading sits outside the scroll area instead of being sticky inside it, so the body alone scrolls (the old top fade also started below the heading, so it looks the same). Item text wraps as whole words laid out with flex-wrap, as in the modal; runs of spaces collapse to one. Tab does not move focus between the X and the body. A mouse wheel on macOS arrives as lines, so one notch counts by the 140 ms gap rule rather than as one notch; check that paging does not feel slow with a mouse.
- **O-35. Emoji picker differences from the old client.** A press on the card's padding or between cells does not close it (the old client closed on any click inside the backdrop). It closes on press, not on click. Resolved 2026-11-11: a new emoji is saved, my member row and open profile follow it, and core sends it to the server with the sound state.

- **O-36. Session screen differences from the old client.**
  - Switches wait for the server. The old client flipped the public switch at once and rolled back on failure; ours moves when the `members` message arrives, and shows the same toast on failure.
  - The speaker icon changes shape at once. The old one animated the waves, the slash and the shift over 140 to 260 ms. Ours picks one of five static SVGs.
  - Anchored notices sit above Home's find or join button since 2026-11-12. An anchored notice does not hide the toasts already showing (the old client hid its single toast). The "구름 생성 응답을 기다리는 중..." notice is removed on the next notice or view change, where the old client removed every toast on any full render.
  - Hover colours of member rows and menu items switch at once (O-16). The label opacity of a locked options row also switches at once.
  - The member menu has fixed widths (154 with the volume row, 128 without) instead of measuring; it closes when its member leaves; the copy tip always says "복사 완료 !" because GPUI's clipboard call reports no failure.
  - A press inside the options or mute popup does not close an open member menu (the popup blocks the press). The profile dialog does not take the keyboard, so Escape closes its emoji picker only while focus is still inside the window's root.
  - The top-padding animation of the member list runs when the row count changes, not on window resize.
  - The profile refresh keeps asking once a second while the window is hidden (the old client paused it).
- **O-37. Speaking redraws the whole session screen.** While anyone types, the screen re-renders every frame for the 160 ms hold plus the fade, because rings live in `SessionScreen` and a child's notify would dirty it anyway (see spike 2). Each frame rebuilds the member rows and repaints the cloud (5 shadows and up to 15 clipped quads). Measure CPU in a busy cloud in a release build; if it shows, cache the cloud layer as its own view and move rings into per-row views. The chat panel is already a cached view (2026-11-11), so its lines are not laid out again on these frames; that has not been measured either. **Measured and mostly fixed 2026-11-12:** the cost was not the fades but the hold. A ring that stays on asked for a frame every frame although nothing changed, so steady typing redrew the screen continuously (3.51 % of a core on Windows with one peer). `SessionScreen` now asks for frames only while a ring is fading and sets one timer for the earliest switch-off (`wake_for_rings`); the same case costs 0.62 %. The fades still redraw the whole screen for 100 ms each; caching the cloud layer is not needed at these numbers. **Animation slots ported 2026-12-13:** the vendored tree was then a third-party 0.3.16 snapshot (`=0.3.16`) and the animation-slot mechanism from its patch 0045 is ported into the core scene/window. The speaking ring paints through `Window::paint_animation_slot` at 30 fps: the closure is registered once, and on a due frame only its quads are swapped in place, so steady typing no longer rebuilds the element tree or re-runs layout and paint over the whole screen. The scene records damage rectangles for the renderer; the Windows renderer half (redrawing only those rects on the GPU) is the next step and needs a separately vendored d3d11 crate, because that snapshot moved the DirectX renderer out of its Windows platform crate. **Renderer half ported 2026-12-14:** The d3d11 crate was vendored separately and its `D3D11Renderer` now draws partial frames — a retained full-frame copy, damage rectangles cleared and redrawn under a scissor rasterizer (depth cleared buffer-wide, cursors advanced exactly as a full frame so pixels match), only the copied rects presented via `Present1`. Frames without usable damage fall back to a full draw into the retained buffer. The vendored examples also had to be fixed to build in the vendor layout (dev-dependencies for `gpui_platform`/`env_logger`/`lyon_extra`, font includes repointed at the vendored assets directory). Still open: pixel-identical verification needs an app run with `GPUI_PARTIAL_VERIFY=1`, and the 30 fps deadline frame scheduling on Windows (the Windows platform crate had no frame-demand machinery yet). **Source management moved to a zed fork clone 2026-12-16:** the vendored trees are now regenerated by `tools\gpui-sync.ps1` from `C:\src\cloudroom-zed-fork` (branch `cloudroom-dev`, based on `344bcda06a` = that third-party 0.3.16 snapshot rev); our edits live as four fork commits exported to `vendor\patches` for review, with base/head/sync recorded in `vendor\UPSTREAM.md`. Upstream updates are fetch + rebase in the fork clone, then a sync run; manifests stay packaging-managed here (the snapshot's package names, `=0.3.16` labels) so `[patch.crates-io]` wiring is unchanged. The migration was output-neutral: the regenerated trees are byte-identical to the committed ones. **Vendoring base moved to official zed-industries/gpui 2026-12-16:** the fork clone is now `C:\src\cloudroom-gpui-fork` (branch `cloudroom-gpui`) based on tag v0.3.0 — the same source as crates.io gpui 0.3.0; both port commits were re-applied there conflict-free, plus one commit repointing example font includes at the vendored assets. Only `gpui` and `gpui_renderer_d3d11` are patched to vendor paths; `gpui_platform`/`gpui_platform_windows` stay registry 0.3.0 (unedited). The app now uses official names: `gpui =0.3.0`, `gpui_platform =0.3.0`, `gpui-base`/`gpui-component` 1.0 — the old third-party lib exported the name `gpui`, so no app import changed. The monorepo-era fork (`C:\src\cloudroom-zed-fork`) stays for reference; its packaging-adaptations commit is obsolete under official naming.
- **O-38. Sounds core did not play are dropped.** `session-binary` events with `played: false` only flash the speaking disc. The old client played them in the webview as a fallback (`receiveSoundEvents`, `playSound`); `logic::sounds` has the pieces. Find out when core reports `played: false` before porting it.

- **O-39. Chat differences from the old client.**
  - Message text cannot be selected or copied (the CSS had `user-select: text`). GPUI's plain and interactive text have no selection.
  - The compose box has no fading scrollbar when it holds more than five lines; the input engine keeps its scroll handle private. It still scrolls.
  - On focus only the box background grows by 1.2%; the text stays the same size.
  - The send button's dimming and the bubble's 20 ms opacity delay are instant (O-16).
  - When a message arrives in a background window, the scroll to the unread divider lands one frame after the line appears.
  - Resolved 2026-11-12: after a dialog closes, the keyboard goes back to where it was before the dialog opened, so to the chat input if it was there (`refocusChat`). Checked by `app/tests/layers.rs` with a stand-in for the input, not by hand in the chat.
  - The taskbar flash cannot be switched off on macOS (O-4).
  - The time texts ("어제 …") are rebuilt when something re-renders after midnight, not at midnight.

- **O-40. Overlay differences from the old client.**
  - In darkcloud the old badge tip was a white bubble with pale text that could hardly be read (`.dev-badge .tip` hard-codes `#fff` under a themed text colour). Ours uses the surface colour, so it is readable. Deliberate.
  - The badge and the update popup overlap at the top left, as before. A dev build never checks for updates by itself, so both only show together when the backend sends `update-info`.
  - The update button's background fade follows the hover scale (O-16).
  - No "개발자 도구" row in settings.

- **O-41. Platform shell notes.**
  - A debug build registers itself for autostart under the name "Cloudroom", replacing the installed app's entry, exactly as the old dev build did. Do not switch "시스템과 함께 자동 실행" on in a debug build with the real `HOME`.
  - Dev builds do not share the single-instance lock with release builds. The old dev build did.
  - A process killed with a signal leaves its socket file in `/tmp`; the next start finds nobody listening, removes it and carries on.
  - If the tray icon cannot be created on Windows, close quits instead of hiding, so the window cannot become unreachable. The old client hid it anyway.
  - `Shell` reads the settings right after `host.begin()`. This relies on the startup reducer loading settings in the same turn, which it does today.
  - Hiding is `orderOut:` on macOS and `ShowWindow(SW_HIDE)` on Windows, because GPUI cannot hide one window. The shell tells the host directly, and GPUI's visibility observer reports the same thing a moment later.
- **O-44. First Windows build and run (2026-11-12).** Windows 11, Rust 1.99.1 MSVC, Visual Studio 2026, SDK 10.0.26100. No extra setup: cargo finds the compiler and `rc.exe` by itself.
  - `cargo check` on app, core, logic, package and server passed with no errors and no warnings; the `native` module in `shell.rs` needed no change. Tests: logic 313, core 45 plus `guest_rejoin`, package 4, app 108, all pass. (Core has 51 on macOS; which six are macOS-only was not looked up.)
  - Three things had to be fixed: the duplicate manifest (3.15), `objc2` as an unconditional dev-dependency (now macOS-only), and `spike_tray` calling a macOS-only function.
  - `HOME` does not move the settings on Windows, because the folder comes from the system's known-folder call. `core` now reads `CLOUDROOM_HOME` (`core::DATA_DIR_ENV`): when set, settings, session, notices, logs and cache all live directly in that folder, and the legacy-settings migration is skipped.
  - `localhost` is slow on Windows: it resolves to `::1` first, the local server listens on IPv4 only, and the refused IPv6 connect takes 2 s before the fallback. Every WebSocket connect paid that, which made the fixed waits in `soak` and `e2e_session` too short. The examples now also accept `http://127.0.0.1` and `e2e.ps1` uses it. Real servers are not affected.
  - Linking many debug binaries at once runs out of memory (`LNK1102`, then misleading "can't find crate" errors) on a 32 GB machine with 28 cores. Use `-j 2` to `-j 4` when building all examples or `cargo test -p cloudroom-app` without `--lib --bins --tests`.
  - Debug info (2026-11-13): `[profile.dev] debug = "line-tables-only"` and `[profile.dev.package."*"] debug = false` in the root `Cargo.toml`. `target/debug` with the app, core, logic, server, package, clean and every example built went from 19.95 GB to 9.0 GB (deps pdb 4.7 GB -> 0.36 GB, rlib 7.4 GB -> 2.4 GB, incremental 4.6 GB -> 1.2 GB); app + clean + test targets alone are 3.9 GB. A cold build of all of it took about 7.5 minutes with `-j 2`. No variants were stale by the `tools/clean` rules, so the old 19.95 GB was deleted by hand because the profile change made it unusable. Line numbers in our own backtraces still work; stepping into a dependency in a debugger does not show its variables.
  - `tools/clean` (`cargo run -q -p cloudroom-clean`, `-- --dry-run` to look) removes only build output that no build can reuse: deps units whose crate version is not in `Cargo.lock` or whose workspace source is gone, and incremental folders of crates or targets that no longer exist. `.claude/settings.json` runs the built binary after Claude Code runs `cargo build/test/run/check/rustc`; builds started from another terminal need the manual command.
  - `tools/e2e.ps1` passes 90 checks: settings 11, shell 17, account 22, resume 1, session 39 with the peer.
  - `e2e_shell` has a Windows half (17 checks, all pass): window visible, tray on and off through `shell::has_tray`, no maximise box, `SC_MAXIMIZE` blocked, a too-wide `WM_SIZING` rectangle clamped to the maximum ratio, close hides and `shell::show` brings it back, a second instance exits and re-shows the first window, the autostart value appears with `--minimized` and is removed, and close quits while the tray is off. So the `shell.rs` `native` module and `shell/windows.rs` ran for the first time and needed no fix.
    - The autostart check writes the real per-user Run value "Cloudroom", which cannot be redirected. It skips itself when a value of that name already exists, so it will not run on a machine where Cloudroom autostart is on.
    - Not covered: a real click on the tray icon and its menu, a real drag of the window edges, `WM_INPUT`, the taskbar flash, and single instance against the old client.
- **O-42. Resolved 2026-11-12 (see O-44); the text below is the earlier state.** Windows code cannot be built on this Mac. `core/` and `app/` pull in C code (`aws-lc-sys` through `reqwest`'s rustls), which needs the MSVC headers, so `cargo check --target x86_64-pc-windows-msvc` stops there. The `x86_64-pc-windows-msvc` Rust target is installed, and `app/src/shell/windows.rs` is written to depend on `windows-sys` alone so that it can be type-checked from a scratch crate that includes it with `#[path]`. Everything else under `cfg(windows)` (the `native` module in `shell.rs`, core's Windows paths) has never been compiled since the migration began. The first Windows build should expect small compile errors there.

- **O-43. Custom emoji were blank until 2026-11-12.** The seven SVGs in `emoji_profile_custom` already carry `width` and `height`, and `emoji::sized_svg` added a second pair, which is invalid XML, so they failed to load without any message. `sized_svg` now replaces an existing size, and a test checks every embedded emoji. The earlier "compared by eye with `emoji_picker_scrolled`" note missed it; the lesson is that a failed image load is silent, so count cells when comparing.

### Likely bugs in the original behaviour (ported as-is, marked `FLAG` in `logic/src/`)

Fixing any of these is a deliberate product choice. Details and line numbers are in the findings list.

- 1.1 `changelog.yaml` has no `showAfterLaunch` key, so the post-update changelog popup never opens.
- 1.2 A chat message blocked by the local rate limit is still sent to the server.
- 1.3 Room code input has no character check; `ß` upper-cases to `SS`.
- 1.4 The update check treats `v0.1.4` and `0.1.4` as different versions.
- 1.5 A registered account named `guest` shares the guest seat-owner key.
- 1.6 The localhost → http check is a prefix match (`localhost.evil.com` gets http; `127.1` gets https).
- 1.7 `rememberSeat` does not validate the code.
- 1.8 Nickname control-character check runs before trimming.
- 1.9 `maxlength` applies before the handle character filter.
- 1.10 Login lock hint shows "60분" at 3599 s.
- 1.11 The "진정하세요" bubble outlives the cooldown by 1150 ms (may be intended).
- 1.13 Session cloud y-position: `main.js` says 130.9, the CSS implies 133.9. Pick one.
- 7.1 `resumeSession` runs with a null code and key after an expired left seat is cleared.
- 7.2 No stale-attempt check after the reachability await in the connect error path.
- 7.3 `resumeSession` returns before `joined` arrives; a second connect can start.
- 7.4 A join with an empty code can trigger a rejoin to the latest public seat.
- 7.5 Every server error clears the resume key, including `room_full` during a resume.
- 7.6 A successful resume skips `startFlow`, so no ping or update check starts.
- 7.7 The first diagnostic log line runs before settings load and is never written.
- 7.8 The change-handle and change-nickname dialogs are dead code.
- 7.9 Enter submits while a request is in flight.
- 7.10 Late API replies apply to whichever screen is current.
- 7.11 Typing clears the error text but leaves the red colour.
- 7.12 Guest confirm does not save settings on its own.
- 7.14–7.23 Room, chat and sound oddities (host-change detection by nickname, missing `chat_lock` locking the toggle, `restore` ignoring the 1000-message cap, JS and backend disagreeing on pack fallback and balance values, and others).

### Security and robustness in `core/`

- 2.1 Fixed 2026-11-12: the asset resolver rejects absolute paths (`/x`, `\\x`, `C:\x`) as well as `..`. With embedded assets the lookup is a table search anyway.
- 2.2 Sound URLs are not percent-decoded.
- 2.3 The core event channel is unbounded. Measure `global-input`, `session-binary` and `update-progress` rates.
- 2.4 About 20 process-wide statics; tests touching them can race.
- 2.5 `shim::init` is once per process and `state::<T>()` panics for an unregistered type.

### Approximations in the Rust port

- 5.1 Hand-written URL parsing; no punycode for internationalised domains.
- 5.2 Seat entries that fail to parse are dropped on load.
- 5.3 YAML parser recursion cap.
- 5.4 `server_block_ms` truncates fractional milliseconds.
- 5.5 Canvas `shadowBlur` → Gaussian sigma uses blur ÷ 2 from the HTML spec.
- 5.6 Compose box height is only clamp and line-height maths; real measurement happens in the UI.
- 5.8 Resolved 2026-11-11: the CSS `zoom` is on `.chat-list` only, so the chat-size setting scales the message list and nothing else.
- Seat assignment and the alpha-row shuffle take randomness from the host; file ordering approximates `localeCompare`.
- Chat has no day separators; the 18-hour retention is backend-only.

## Facts worth remembering

- Effective minimum window is 714×519; `tauri.conf.json` says 517×450.
- Sound URLs sent to core are `snd:<path under resources/sounds>`, with no slash after `snd:`.
- The Windows installer carries exactly one exe.
- The uninstaller removes `%LOCALAPPDATA%\com.cloudroom.desktop` (old WebView2 storage); harmless after migration.
- The tablet/pen volume row is hidden behind `SHOW_TABLET = false`.
- All UI strings are hard-coded Korean; only sound pack names carry `ko`/`en`.
- Harness screenshots use NanumBarunGothic; the real app uses Apple SD Gothic Neo (macOS) or Malgun Gothic (Windows), so wrap points differ slightly.
- Windows: built, tested and run through `tools/e2e.ps1` on 2026-11-12; the real binary and the installer have not been started there.
