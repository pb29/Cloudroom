# `app/` architecture deepening: plan and status

Last updated: 2026-11-12. Scope: the GPUI client in `app/` (and how it uses `logic/` and `core/`). `client/`, `client-apk/` and `server/` are out of scope. Migration status lives in `PLAN.md`; this file only tracks the structural work that came out of the 2026-11-12 architecture review.

Status marks: `[x]` done, `[~]` partly done, `[ ]` not started.

## How to work on this

- Vocabulary: **module** (interface + implementation), **interface** (everything a caller must know), **deep** / **shallow**, **seam** (where behaviour can be swapped without editing there), **adapter** (a concrete thing at a seam), **leverage**, **locality**. One adapter is a hypothetical seam; two make it real.
- Work split, as in `PLAN.md`: design, integration and review stay with the lead session; small independent packages (one example, one module, one test port) go to Sonnet subagents.
- Rules that still apply: comments and commit messages in Korean, one short line per comment; never start the real binary from an unattended session; verify with `tools/e2e.sh` (macOS) or `tools/e2e.ps1` (Windows), `cargo test -p cloudroom-app --lib`, `cargo test -p cloudroom-app --test host` and `cargo test -p cloudroom-app --test layers`.
- On Windows build examples with `-j 2` to `-j 4` (O-44: linking many debug binaries at once runs out of memory).
- When a candidate is taken up, settle its interface first (two or three alternatives, pick one), record the decision under the candidate here, then implement.
- Order: 1 → 2 → 4 (independent of 2, can run alongside) → 5 → 3 (all taken up; see each for what is left). Take 6 and 7 when something changes in their area. Smaller findings can be picked up at any time.

## Candidates

### 1. One harness module behind the examples — `[~]` (done on Windows; macOS run outstanding)

**Why.** `host.rs` and `root.rs` have no unit tests, so the examples are their only safety net. Boot, local-server guard, capture, check and wait code was copy-pasted across about 18 examples; `e2e_session` had 39 fixed sleeps; the runner scripts piped everything through `|| true`, so a failed check could not fail a run.

**Decisions (2026-11-12).**
- The harness is `app/examples/common/mod.rs`, pulled in with `mod common;`. It is not part of the library, because capture needs GPUI's `test-support` feature, which is a dev-dependency only (spike 7).
- Interface: `start_core()` (guard + `core::start`), `Stage::open` / `Stage::open_with` (Host + window + Root + `begin`), `capture`, `wait`, `until` (poll a condition with a timeout), `check` / `skip` / `report` / `finish` (tally in process-wide counters; a failed check makes the process exit 1), `window_options` / `app_window_options`, `themes` / `next_theme`.
- `until` replaces a fixed sleep only where the next check waits for something to become true. Fixed waits stay before checks that something did *not* happen, for deliberate durations (cooldowns, counting windows) and before a capture that needs an animation to settle.
- Capture always draws twice before `render_to_image` (some examples drew once).
- The scripts keep reading `PASS` / `FAIL` lines, write one log per check, and exit 1 when an example exits non-zero or prints `FAIL` or `panicked`.

**Steps.**
- [x] `app/examples/common/mod.rs`.
- [x] `e2e_settings` converted (the reference conversion).
- [x] `e2e_session`, `soak` (`soak` keeps its fixed 2.5 s start wait and its own exit; it is a measuring tool).
- [x] `e2e_account`, `e2e_prompt`, `e2e_shell`. The macOS half of `e2e_shell` was converted by mirroring the Windows half and has never been compiled.
- [x] Ten galleries (window options, capture, theme list). `gallery_button` and `gallery_field` use their own window sizes and timers and were left as they are.
- [x] `tools/e2e.sh` and `tools/e2e.ps1` return a failing exit code.
- [x] Full run of `tools/e2e.ps1` on Windows after the conversion (2026-11-12): 91 checks pass (settings 12, shell 17, account 22, resume 1, session 39), exit code 0. `e2e_settings` gained one check ("홈에서 시작함"). `e2e_prompt` and the galleries compile but were not run.
- [x] Force a failing check once and confirm the script exits 1. Done on Windows 2026-11-12 with a temporary `check(.., false)` in `e2e_settings` (not committed): the example printed `FAIL`, reported "통과 12, 실패 1" and exited 1; `tools/e2e.ps1` printed "실패: … (종료 코드 1)", still ran the rest (the other 91 checks passed) and exited 1. The script's two triggers (non-zero exit code, a `FAIL` line) fired together; neither was tried alone, and `tools/e2e.sh` was not tried.
- [ ] Full run of `tools/e2e.sh` on macOS after the conversion (also the first compile of the macOS half of `e2e_shell`).
- [x] `PLAN.md` mentions the harness and the new exit code; its dated check counts (88 on macOS, 90 on Windows) are left as the record of those runs.

**Later, not part of this step.** `e2e.sh` and `e2e.ps1` are still two copies of the same flow (server lifecycle, resume check). A single runner (a small Rust tool next to `tools/package`) would remove that; decide after candidate 2, when fewer checks need a real server.

### 2. A real seam between Host and core — `[x]` (done on Windows 2026-11-12; macOS run outstanding)

**Why.** The three reducers are tested (313 tests); the module that turns their effects into core calls is not. `Host::new` takes the concrete `AppHandle` from `core::start`, calls 33 distinct core functions directly and reads the clock itself (`now_ms`, `host.rs:130`). Untested today: the pump's re-entrancy (`pump` / `dispatch`), `mirror_room` ordering, the cross-reducer wiring (`was_joined`, `resume_waiters`, `offline_changed`), the roughly 55 effect arms in `run_startup` / `run_account` / `run_session`, the JSON parsing in `on_core_event`, the chat and profile timers.

**Direction.** Host takes its backend and its clock instead of reaching for them. Two adapters make the seam real: the real core, and a recording one that answers calls and replays core events. Host tests then run without a window or a server. Core's process-wide statics (finding 2.4) are why the substitute is an adapter and not a second `core::start`.

**Open questions for the design step (answered below).** Where exactly the seam sits (one trait over all 33 calls, or a few grouped by area: connection, audio, settings files, system); how async calls return (today `Host::call` wraps a future and maps the result to a `Msg`); whether timers go through the same seam as the clock; whether `Host` tests can run on GPUI's `TestAppContext` (nothing in the crate uses it yet; note O-19 about the `test` macro clash).

**Decisions (2026-11-12).**
- **Where the seam sits: one trait, `Backend`, in `app/src/host/backend.rs`; Host holds `Rc<dyn Backend>`.** It speaks `logic` types only. Everything core-shaped moves behind it: `AppHandle`, the `state::<T>()` lookups, the tokio runtime, `JoinError`, and the serde conversions between core and logic types (`UpdateInfo`, `OutputDevice`, `Preferences`, `assets::core_catalog` / `core_sound_state`). `host.rs` stops importing `cloudroom_core` except for `CoreEvent`.
  - Rejected: one trait per area (connection, audio, files, system). Nothing ever swaps one area alone, so it would be four seams with the same two adapters each and four things to pass in.
  - Rejected: calls as data (`backend.run(Call)`). The recording adapter becomes trivial, but replies lose their types and every `done` closure has to unpack a reply enum.
  - The trait is narrower than the 33 core functions where Host always passes the same thing: `play_sound(url, gain)`, `send_text(text)`, `connect(Box<session::ConnectParams>)`, `set_sound_state(&AudioSettings, &RoomState)`. 36 methods, grouped by area in the source.
- **How async calls return: the method starts the work and returns a future.** `type Reply<T> = Pin<Box<dyn Future<Output = Result<T, String>>>>`. The real adapter spawns on core's runtime before returning (work starts at call time, as today; dropping the reply does not cancel) and flattens the join error and the inner result into one `Result`. `Host::call` awaits the reply and maps it to a `Msg`. The seven hand-written spawn blocks become `call`.
  - Rejected: callbacks (the real adapter would need a GPUI handle to get back to the main thread). Rejected: results arriving as events with request ids (changes ordering on the real path, and several calls have no request id today).
- **Timers do not go through the seam; the clock does.** Timers stay on `cx.background_executor().timer`, which `TestAppContext` already fakes (`advance_clock`). Wall time becomes `Backend::now_ms()`, next to `local_utc_offset_seconds()`. The recording adapter derives its time from the test executor (`fixed epoch + executor.now() - start`), so advancing the test clock moves timers and `now_ms` together. A monotonic clock is not used in the app itself, because chat timestamps and the day roll-over need wall time.
- **Host tests run on `TestAppContext`, as integration tests in `app/tests/`.** A throwaway test (a timer shaped like `start_job` and a pending call shaped like `call`) passed on Windows: nothing fires before `advance_clock` reaches the deadline, and a call resumes on `run_until_parked` after the test answers it. The dev-dependency `gpui-pre` is imported as `gpui`, so `use gpui::TestAppContext` works without the `gpui_kit::*` glob and O-19 does not apply. Tests use Host's public interface only. Answers must be sent from the test thread; a reply finished on a tokio thread would not be picked up by `run_until_parked`.
- **Construction.** `Host::new(backend, events, catalog, notices, cx)` takes everything it used to fetch. `Host::with_core(handle, events, cx)` builds the real adapter, loads the catalog and notices, and registers the main-thread dispatcher; `main.rs` and the harness call that. Core events keep arriving on the `UnboundedReceiver<CoreEvent>`; a test keeps the sender. `Host::core()` goes; `shell::install` gets the `AppHandle` from its caller.
- **Recording adapter.** `app/tests/support/recording.rs`: a log of calls as an enum (assertable with `assert_eq!`), plain values for the synchronous queries, and one pending slot per async call that the test answers. Move it next to the example harness if a gallery wants to run without core.
- **Out of scope.** Root's own clock (`root.rs:28`) and the room decisions made in Root stay as they are until candidate 5 (done there). `shell::flash_taskbar` and `cx.quit()` stay in Host; without a window they do nothing in a test.

**Steps.**
- [x] `Backend` trait (36 methods) and `CoreBackend` in `app/src/host/backend.rs`; `Host::new` / `Host::with_core`; `main.rs` and `app/examples/common/mod.rs` call `with_core`. `host.rs` no longer calls core, except `with_core` registering the main-thread dispatcher. Verified with no behaviour change: 108 lib tests pass, `tools/e2e.ps1` exits 0, all examples build without warnings.
- [x] Inside Host: the seven spawn blocks use `call` or the new `after` (wait for a reply, then act on Host); one `play` helper and `speaker_gain`. Timer keys stay strings: the reducers' timer ids do not derive `Hash`, and `logic/` was left alone.
- [x] Recording adapter and test stage in `app/tests/support/mod.rs`: `Recording` (call log as `Call`, a `Slot` per async call that either answers at once or waits for `answer`), `Stage` (`started`, `in_room`, `send`, `settle`, `advance`, `core_event`, `server`, `events`, `toasts`). Connect, disconnect and API calls wait for the test by default; the rest succeed at once.
- [x] First tests in `app/tests/host.rs`, 14 passing: guest reaches home; startup returns to the saved cloud; the room is mirrored on entry; rapid re-entry waits for the disconnect; mute-others is cleared outside the cloud; unreachable server opens the offline popup and a later reachable check clears it; a slider drag does not save; changed settings reach the backend once; a failed output device is reported; the eleventh quick chat message is blocked until the cooldown ends; an unsent message comes back; a received message is appended; profile timeout is reported once; an unsendable profile request fails at once.
- [ ] Run on macOS (`tools/e2e.sh` and the two test commands). Nothing in this step was compiled there.

**Where the code differs from the decisions above.**
- `play_sound` and `ensure_chat_icons` return nothing instead of a `Reply`; Host never looked at their results. `ensure_chat_icons` now runs on core's blocking pool instead of GPUI's background executor; the delay before it stays in Host.
- `shell.rs` takes the core handle from `cloudroom_core::shim::current()` instead of from its caller, so `shell::attach` keeps its signature. If core was never started it skips `native::restrict`.
- A failed conversion of the update info in `apply_update` now arrives as a failed reply on the next turn instead of being queued at once.

**Not covered yet.** Notification sounds (the test stage uses an empty sound catalog, so no `PlaySound` is recorded), the update flow, the account flow with a token (API replies), `session-binary` and `global-input` events, `attach_window`.

**First tests planned at the design step (all written).** Rapid re-entry waits for the previous disconnect (PLAN.md phase 1 says only `e2e_session` covers it); resume at startup; the offline popup path; `edit_settings` fan-out (drag does not save); chat rate limit and the cooldown timer.

### 3. Collapse Root's dialogs into one overlay stack — `[~]` (stack done on Windows 2026-11-12; the single droplet of O-28 and the macOS run outstanding)

**Why.** `Root` tracks about 14 overlay slots (`guest_confirm`, `account_dialog`, `reset_confirm`, `leave_confirm`, `input_access`, `notice`, `pin_tip`, `return_dialog`, `offline`, `settings`, `changelog`, `profile`, `profile_picker`, `waiting_notice`). The rules for what closes what are spread over `sync`, `sync_session`, `on_host_event` and `render`; z-order is the hand-ordered child list in `render`; the theme fan-out lists every modal by hand; each dialog repeats build → subscribe → clear the slot → match the string `"ok"`.

**Direction.** One module owns the open overlays, their order, dismissal rules, Escape and focus return, and theme. `Root` asks for a dialog and gets a typed answer. Folds in O-23 (one layering order), O-28 (four settings droplets at the same spot) and the focus-return item of O-39.

**Decisions (2026-11-12).**
- **One module, `app/src/layers.rs`, with three parts.** `Layer` is an enum whose declaration order is the z-order and whose methods are the rules (`takes_keys`, `owner`, `session_only`, `closes_on_escape`). `Stack<T>` holds the open layers and answers the questions that need no window (`visible`, `hidden`, `holder`, `close` with dependants); it is generic so the rules are tested without GPUI. `Layers` is the GPUI entity that owns the views, draws them in order, moves the keyboard, passes the theme on and emits `Answer`. `Root` draws two children: the screen and `Layers`.
  - Rejected: a plain struct inside `Root` with a table of slots. `Root` would still write one subscription per dialog, and the "ok" string would stay in `Root`.
  - Rejected: drawing the stack through `deferred` with one priority band per layer. Settings holds dropdowns and tips that are themselves deferred with priorities 1 and 2; inside a deferred layer with a higher priority they would paint under their own panel.
  - Rejected: `Root` keeping a typed handle next to each layer (`settings: Option<Entity<SettingsPanel>>`). Two places to clear is the shape this candidate removes; `Layers::get::<V>(layer)` downcasts instead.
- **Everything above the screen is a layer, including what never closes.** The toast, the update popup, the dev badge and the droplet above the offline popup are opened once and stay. So `Layer` is the whole order, not only the dialogs': settings < offline < its droplet < update popup < changelog < the confirm dialogs < profile < its emoji picker < dev badge < toast. This is the CSS order (z-index 4, 23, 24, 35, 40, 46, 1000) with the toast kept on top, as before. Tips and dropdown lists stay `deferred` inside their own views.
- **Dialogs are asked, and answer with a type.** `Layers::ask(Ask)` builds the modal from one table (`Ask::card`: text, buttons, wide, backdrop, Escape) and `Ask::answer` turns a `ModalEvent` into an `Answer` (`Leave(bool)`, `Notice(kind, bool)`, `Return(ReturnChoice)`, …). Only the accent button means yes; the button id is compared in that one function. Most dialogs close on their answer. Three do not, and say so in `Ask::closes_on_answer`: the guest and account dialogs follow the account reducer (`Layers::ask_while`), and the input-access dialog stays until access is granted or "나중에" is pressed.
- **A layer's view says how it takes a theme and where it takes the keyboard**, once per type, through the `Surface` trait (`retheme`, `keys`). All the impls sit together in `layers.rs`. `Layers::set_theme` reaches every open layer, so `Root` no longer lists modals.
- **One rule for the keyboard.** A layer that takes keys does so when it is built. `Layers` remembers what had the keyboard before the first such layer opened. When a layer closes and the keyboard was inside it, the keyboard goes to the top remaining layer that takes keys, else back to the remembered place, else to the screen's resting place (`set_rest`: the session screen while in a cloud), else nowhere. If something else took the keyboard meanwhile (the prompt field, when a dialog is withdrawn because the prompt took over), it is left alone. A layer built under one that holds the keyboard gives it back at once.
- **Escape stays with the views that have a keyboard** (modal, changelog, settings). `Layers::escape` closes only layers that do not listen themselves, today the profile's emoji picker; `Root` forwards Escape from its root element, as before.
- **O-28 is not folded in.** One droplet in `Root` would sit above the settings scrim as a sibling instead of inside it, so a press on it would also reach the scrim's "press outside the cloud closes settings" and the click that follows would open settings again; the session screen's own "press elsewhere closes the popups" would stop seeing presses on the droplet. Both are fixable, but only a real pointer shows whether they are fixed, the examples emit events instead of pressing, and three galleries would lose the droplet from their captures. It needs a session where the window can be clicked. What changed: `Root`'s own copy is now the `OfflineDroplet` view on its own layer, so a single droplet has a place to go.

**Steps.**
- [x] `app/src/layers.rs`: `Layer` (18 layers), `Stack`, `Ask` / `Answer`, `Surface`, `Layers`. 11 unit tests in the file: declared order whatever the opening order; offline not drawn under settings and its droplet following it; the keyboard belonging to the top layer that takes it; a hidden offline popup not holding it; dependants closing with their owner; which layers close on leaving a cloud; which close on Escape; every modal layer taking keys; the accent button alone meaning yes; the three answers of the return dialog; which dialogs stay open after an answer.
- [x] `Root` holds `layers: Entity<Layers>` in place of 14 slots, `look` and the droplet button; 755 lines became 579. `sync` asks for what the reducers hold, `on_answer` is the one place answers arrive, `render` is the screen plus `Layers`.
- [x] `app/tests/layers.rs`: 11 tests on a `TestAppContext` window (the first tests in the crate that open one): an answer closes the dialog and reaches the owner; a dismissed return dialog is its own answer; a reducer-following dialog stays until withdrawn and is not rebuilt; a closed dialog is no longer heard; leaving the cloud closes only the cloud's dialogs; the keyboard returns to where it was; it steps down one layer at a time; a dialog opened under another does not take it; the screen gets it when nothing had it; a new screen forgets the remembered place; a closing dialog leaves it alone if something else took it.
- [x] `Root` no longer imports `cloudroom_core` (left over from candidate 5): `Backend::input_access` and `Backend::built_at` (38 methods now), `Host::input_access`, `Host::log`, `Screen::built_at`.
- [x] Verified on Windows: 330 logic tests, 119 lib tests, 20 host tests and 11 layers tests pass; all examples build without warnings; `tools/e2e.ps1` exits 0 with 91 checks, as before. Its captures were compared with a run on the previous commit (settings 9, account 7, session 16 files): 18 are byte-identical, the input-access dialog among them; the 14 that differ do so only in the minute shown in the chat (and in the display tab's sample), in member rows caught mid-animation, and in a notice caught mid-fade. The offline popup with its droplet, the leave dialog and the profile dialog differ in the clock digits alone; the first-time notice differs by at most 4 of 255 in the member row behind the scrim.
- [ ] One droplet for Home, the session screen, settings and the offline popup (O-28). Needs a hand check with a real pointer; see the decision above.
- [ ] Run on macOS (the three app test commands, `tools/e2e.sh`). The input-access poll now runs through `spawn_in` / `update_in` and has only been compiled here, where the prompt is never enabled.

**Where the code differs from before, on purpose.**
- The offline popup and its droplet sit under the update popup and the changelog, as in the CSS. Before, they covered both.
- The keyboard goes back to where it was, so closing a dialog over the chat returns to the chat input (the `refocusChat` item of O-39). The guest, account, return, input-access and offline dialogs now hand the keyboard back too; before, it stayed on the closed dialog, so for example Escape did not close settings after "취소" in the logout dialog.
- A dialog that appears under an open one (the offline popup while settings is open) no longer takes the keyboard from it.
- Entering a cloud while a dialog holds the keyboard no longer takes it away; the session screen gets it when the dialog closes.
- The pin tip closes on leaving the cloud like the other two cloud dialogs, and the reset confirmation closes with settings.
- A dialog's subscription ends when its layer closes, so an event from a closed dialog is ignored. An answer reaches `Root` one event later than before, in the same flush.
- `Root::settings`, `session_dialog` and `input_access_dialog` take `cx` and return an owned handle; `Root::changelog` had no caller and is gone.

**Not done.**
- A tip or dropdown list of the screen below still paints over a dialog for as long as it takes to fade, because `deferred` elements paint after everything that is not deferred (the other half of O-23). It needs the layers themselves to be deferred, which the rejected alternative above explains.
- The profile dialog still does not take the keyboard, so its picker's Escape depends on `Root`'s root element hearing the key (O-36).
- `settings::Model::build` and `overlay::build_tip` still read core directly (`app_build`, the time zone). They are constructors the galleries call without a Host.
- Not covered by a test: the theme reaching an open dialog, the settings panel and the changelog as layers (the window tests use modals only), and the input-access poll. None of the keyboard changes listed above was checked by hand in a visible window.

### 4. Move the chat scroll-follow rules out of `render()` — `[x]` (done on Windows 2026-11-12; macOS run outstanding)

**Why.** In `app/src/session/chat.rs` seven fields (`stick`, `seen_top`, `suppress_until`, `pending`, `marker_armed`, `loading_older`, `marker_y`) are written from `received`, `restored`, `set_model`, `apply_marker`, `content` and `render`; `render` also emits `Seen` and `Older`. `logic/src/chat.rs` holds only the leaf predicates (`near_bottom`, `scroll_after_receive`, `limited_scroll_top`). The combining rules are checked by gallery screenshots only, and they are all on the "not hand-checked" list.

**Direction.** A pure module in `logic/`: events and measured heights in; scroll target, `Seen` and `Older` out. `ChatPanel` measures and applies. The gallery-only fields (`forced_hover`, `forced_scrolled`, `link_layouts`) should be able to leave the struct afterwards. Independent of candidate 2.

**Decisions (2026-11-12).**
- **A state machine, `Follow`, in `logic/src/chat_scroll.rs`, with one method per thing that happens and a typed answer for each.** `received`, `restored`, `lines_changed`, `frame`, `marker_measured`, `placing` / `placed`, `jumped`, `release`. `ChatPanel` passes what it measured (`Measured { top, max }`, the marker's distance from the top of the content, the new content height) and does what comes back: `Frame { moved, seen, older, to_bottom, measure_marker }` once per render, `MarkerStep` after the divider is measured, a scroll position after older lines are prepended.
  - Rejected: one `handle(now_ms, Input) -> Vec<Effect>` like the three reducers. Each input carries different measurements and each has at most one kind of answer, so the panel would build an enum on the way in and unpack a list on the way out, inside `render`.
  - Rejected: more leaf functions with the fields left in the panel. That is today's shape; the combining rules would stay untested.
- **`frame` is still called from `render`.** GPUI only knows the scroll offset and the content height while drawing, so `render` stays the place where a scroll is noticed. It now measures, asks, and applies; it decides nothing.
- **Time is a `now_ms: u64` passed in**, as in the rest of `logic/`. Only differences matter (the 150 ms after a programmatic scroll), so the panel passes milliseconds since it was created.
- **Measuring stays in the panel.** `marker_y` (written by a canvas during paint) and the probe layout for prepended lines are measurements, not rules. `placing()` exists so the probe layout runs only when a place has to be kept.
- **The leaf predicates stay in `logic/src/chat.rs`** (`near_bottom`, `scroll_after_receive`, `limited_scroll_top`); `Follow` calls them. `OLDER_AT` moved to `chat_scroll.rs`.
- **No behaviour change intended**, including two oddities kept as they were: a message that arrives while older lines are awaited is treated as the prepend, and a marker measurement that arrives while another target is pending clears that target.

**Steps.**
- [x] `logic/src/chat_scroll.rs` with 17 tests: stuck at start; scrolling up releases and coming back sticks; reaching the bottom with unread reports seen; a scroll inside the 150 ms window is not seen; own message always goes down; another's message keeps the place while reading above; an inactive message stops at the divider (asked once, measured once); a divider near the end goes to the bottom without seen; no divider falls back to the bottom; older is asked once below 60 px; prepended lines keep the distance from the bottom; no older request while a place is pending; clamping and a failed measurement; a change without new lines ends the wait; `restored` starts over; `jumped` is not a scroll and `release` is.
- [x] `ChatPanel` holds `follow: Follow` and `born: Instant` in place of `stick`, `seen_top`, `suppress_until`, `pending`, `marker_armed`, `loading_older`. `render` no longer writes scroll state.
- [x] Verified on Windows: 330 logic tests, 108 lib tests and 14 host tests pass; all examples build without warnings; `tools/e2e.ps1` exits 0 with 91 checks. `gallery_session` was captured before and after (38 scenes × 3 themes): 108 of 114 files are byte-identical, including scrolled up, link hover, unread divider and `older_loaded`. The six that differ are the two draft scenes, where only the caret and the focused look of the input differ; the list is in the same place. That depends on whether the window had focus when it was captured, not on this change.
- [ ] Run on macOS (`cargo test -p cloudroom-logic`, the two app test commands, `tools/e2e.sh`).

**Not done.** `forced_hover`, `forced_scrolled` and `link_layouts` are still in the struct. The scroll rules no longer know about them (the forced scroll is `follow.jumped`), but the gallery still needs the last painted text layout to find where a link is, and nothing else keeps that. They can go when the gallery can point at a link another way, for example a real pointer move over a rectangle the panel reports. Still hand-check territory: wheel and drag in the running app, and a message from another participant (see `PLAN.md`).

### 5. Give Host an interface narrower than its struct — `[x]` (done on Windows 2026-11-12; macOS run outstanding)

**Why.** Host has 15 public fields and about 20 public methods, and callers use both. `Root` reads `host.room`, `host.notices`, `host.account`, `host.session`, `host.startup` directly, writes `host.settings` inside `sync` (`latest_return_seat`, `root.rs:205`), and makes room decisions itself (the public / chat switch policy at `root.rs:347–363`, the random nickname at `:674–681`). `session::Model::from_host` takes `&mut Host`. `gallery_session` re-types the model building and the switch policy, so the real path runs only in the app. Raw reducer effects leak out as `HostEvent::Startup(..)` / `HostEvent::Session(..)`, including two equivalent `Toast` variants.

**Direction.** Read-only screen models built by Host; intents on Host for decisions now made in Root; one event shape for the UI, with one list that says which effects Host handles and which it hands on. Fields become private. Best after candidate 2, when Host tests can pin behaviour. The point is the interface, not splitting `host.rs` into files.

**Decisions (2026-11-12).**
- **Four ways in and out, and no public fields.** What to draw (`screen`, `session_model`, `settings_model`, `profile_view`, `chat_model`), reducer input (`send(Msg)`), things Host decides and does (`toggle_switch`, `answer_notice`, `random_nickname`, `start_update`, next to the existing `send_chat`, `edit_settings`, `toggle_pin`, …), and `HostEvent`. All 15 fields are private; nothing outside `host/` can write Host's state.
  - Rejected: a getter per field. Fields would be private in name only, and Root would keep reaching into three reducers and making the decisions.
  - Rejected: one snapshot with everything in it (session model, settings model and profile included). The settings model is only needed while the panel is open and the session model needs the theme, so the single call would take the same arguments and build things nobody looks at.
  - Rejected: an intent method for every reducer input Root sends (`create`, `join`, `leave`, `logout`, …). Those are already one typed value each and Root decides nothing on the way; wrapping them would add about twenty methods that only forward. `send(Msg)` stays the way in for plain input.
- **Models are built by Host, from plain values the galleries can also pass.** `host/view.rs` holds `Screen` (view, nickname, prompt, the two account dialogs, offline, emoji, returning, update popup, build hash) and the `impl Host` methods that build models. The screen modules keep the constructors: `session::Model::build(room, theme, volume, mute_others, pins, chat, now)` and `settings::Model::build(theme, settings, devices, catalog)`. `gallery_session` and `gallery_settings` call the same constructors, so the model-building path is no longer typed twice.
- **Host supplies the time.** Models are built with `Backend::now_ms()` and `utc_offset_seconds()`. Root's own clock and its random generator are gone; a test that advances the clock moves the models too.
- **Decisions move with their data.** The switch policy is `RoomState::toggle_click(kind, pins, notices, now)` in `logic/` (the gallery calls it as well); `Host::toggle_switch` runs it, sends the message when allowed, and answers `SwitchClick::{Done, Blocked(text), Ask(kind)}`. `Host::answer_notice(kind, confirmed)` sends and records the answer and says whether the pin tip is due. `Host::random_nickname` picks with Host's generator and feeds the account reducer. `Host::screen` does the return-seat lookup that used to write `host.settings` from `Root::sync`.
- **One event shape: a flat `HostEvent` in `host/event.rs`.** Reducer effects no longer leave Host as they are. The same file holds the list: `of_startup`, `of_account`, `of_session` match every effect without a wildcard and answer the event to hand on, or `None` when Host handles it alone or nothing is to be done. A new reducer effect stops the build there until it is given an owner. `run_*` emits what the list says, then does Host's own part.
- **Read-only accessors stay for the shell, the tests and the examples**: `settings()`, `room()`, `account()`, `session()`, `chat()`, `profile()`. Root uses only `settings()` (to choose the theme).

**Steps.**
- [x] `host/event.rs`: `HostEvent` (19 variants) and the three lists. `HostEvent::Startup` / `Account` / `Session` / `Core` are gone, and with them the two `Toast` variants.
- [x] `host/view.rs`: `Screen`, `Host::screen`, `session_model`, `chat_model` (no time argument), `settings_model`, `profile_view`. `session::Model::from_host`, `settings::Model::from_host` and `profile::view_from_host` are gone.
- [x] Intents: `toggle_switch`, `answer_notice`, `leave_dialog`, `start_update`, `random_nickname`. `set_room_public`, `set_room_chat`, `notice_book` and `client_active` are private.
- [x] `Root` no longer reads a reducer, a clock or core's time zone; `on_host_event` matches `HostEvent` without a wildcard. `shell.rs`, the examples and the tests use the accessors.
- [x] Six new tests in `app/tests/host.rs` (20 in all): the screen follows the reducers (home, session, returning, `ViewChanged`); the session and settings models come from the room and the settings; the first switch click asks before sending; a declined notice sends nothing and is not asked again; a pinned switch is blocked; a random nickname goes into the prompt and differs on the next draw.
- [x] Verified on Windows: 330 logic tests, 108 lib tests and 20 host tests pass; all examples build without warnings; `tools/e2e.ps1` exits 0 with 91 checks, as before. `gallery_session` (114 files) and `gallery_settings` (55 files) were captured before and after: the only files that differ are the two draft scenes in one theme (caret and focus, as in candidate 4) and seven display-tab scenes whose chat preview shows the time of day.
- [ ] Run on macOS (`cargo test -p cloudroom-logic`, the two app test commands, `tools/e2e.sh`).

**Where the code differs from before, on purpose.**
- Events nobody handled are no longer emitted: `SetView`, `ShowOffline` / `ClearOffline` (Root reads `Screen::offline`), `ApplyTheme`, `ListenSystemTheme`, `SetStartWithSystem`, `SetMinimizeToTray`, `SetSleepOnMinimize`, and core events Host does not use (`HostEvent::Core`).
- `Host::log_path` and `Host::min_window_size` were written and never read; both fields are removed. `SetMinWindowSize` is listed as nothing to do. If the window should follow that size, it needs a consumer first.
- An effect that Host handles and also hands on (`View::Changed`) is now emitted before Host's own part instead of after. Events are delivered after the update either way.

**Not done.**
- `Root` still calls core directly for input access (`cloudroom_core::input_access`, `write_diagnostic_log`) and for the dev badge's build time (`app_build`); `settings::Model::build` reads `app_build` too. They belong with the input-access dialog in candidate 3, or behind `Backend` if a test needs them.
- `Msg` still exposes the three reducers' input types to Root, the examples and the tests (see the rejected alternative).
- The accessors for examples listed under "Smaller findings" are unchanged; this step removed none of the `force_*` / `settle` shims.

### 6. Make Shell's decisions testable behind its platform seam — `[ ]` (speculative)

**Why.** The pure decisions are tested (`close_action`, `start_hidden`, `socket_path`, `clamp_sizing`). The sequencing around them (`Shell::sync` flag diffing, the autostart roll-back, `close_requested`, `start`) needs a real OS. The private `native` module in `shell.rs` already has three compile-time adapters (macOS, Windows, stub); tray, autostart and the single-instance claim are outside it.

**Direction.** Widen `native` to cover tray, autostart and the claim, and make it injectable, with a recording adapter for tests. `e2e_shell` shrinks to a smoke run of the real adapter. Wait until the shell's rules change; today `e2e_shell` passes on both platforms and the remaining shell work is hand checks.

### 7. A setting binding for sliders and dropdowns — `[ ]` (speculative)

**Why.** The write path (`TabEvent::Edit`) is uniform. The read-back is not: switches have `rows::Toggle`, dropdowns have `sync_dropdown`, sliders repeat `if s.value() != v { set_value }` inline, and `BalanceSlider` is a second slider. `SoundTab` indexes its rows by position (`toggles[0..5]`, `volumes[0]`).

**Direction.** Extend `settings/rows.rs` so a slider or dropdown row carries its own get, set and sync, as `Toggle` does. Do it the next time a setting is added (the Windows "최소화 시 절전 모드" decision may be that occasion).

## Smaller findings

- [x] Window-level drag capture was written three times (`Slider`, `ScrollArea`, `BalanceSlider`). Now one function, `ui::drag::follow_pointer(window, entity, moved, released)`, called from each widget's paint while it is dragging. What each widget does on move and release is unchanged. No test or capture reaches this path (it needs a real pointer), so dragging the three by hand is still owed.
- [ ] Theme reaches widgets by fan-out: `set_theme` call sites outside `ui/`, plus `Rc<Cell<Look>>` for button faces. A missed call leaves a stale theme. A GPUI global read at render time would remove the fan-out. Candidate 3 removed `Root`'s share: layers get the theme through `Surface::retheme`.
- [x] Local-time helpers moved to `logic::format`, next to `LocalDateTime`: `local_time`, `local_day` (the day number, used for the chat-lines cache key in `host/view.rs`) and the private `civil_from_days`, with their two tests. `settings/display.rs` and `home.rs` call `local_time`; `home.rs` also dropped its copy of the greeting table for `format::greeting`; the test helper in `logic/src/chat.rs` that re-typed the calendar arithmetic calls `local_time` too. Still in the app: `home.rs`, `settings/display.rs` and `overlay.rs` each read the system clock and core's time zone themselves (the same "constructors the galleries call without a Host" as under candidate 3).
- [x] `Unit` moved to `ui/style.rs`; 28 files import it from there.
- [ ] Emoji picker open / choose / dismiss is written twice (`SettingsPanel::open_emoji_picker`, `Root::open_profile_picker`). Profile name rendering and the emoji-button face are duplicated between `settings/account.rs` and `session/profile.rs`.
- [ ] Session popup rectangles are computed once for layout and again for hit-testing (`session.rs:605` vs `:752`). `MemberMenu::bounds` shows the shape to copy: one function feeds both.
- [~] `ui/toast.rs` no longer shapes text itself. A toast is shown without a window, so `ui::style` gained `measure_without_window(cx, ..)`; it and `measure(window, ..)` share one body. Left: `session/chat.rs` (`wrapped_rows`) is close to it too.
- [x] The two copies of the chat-size clamp are one: `logic::layout::chat_percent` and `chat_zoom` (the same value over 100), with the two old tests merged into one there. `settings/display.rs` and `host/view.rs` call them; `session::chat::zoom` is gone.
- [ ] About 20 public accessors and `force_*` / `settle` shims exist only for the examples. Candidates 1 and 5 shrink this; list what is left afterwards.
- [ ] Async boilerplate inside Host: seven hand-written "spawn on core's runtime, await, update host" blocks beside the `call` helper; string-keyed timers; three identical `play_sound(.., None × 6)` calls. Clean up while doing candidate 2.

## Well shaped; leave alone

The three reducers' shared interface (`handle(now_ms, &mut Settings, Input) -> Vec<Effect>`), `ui/anim.rs`, `Toast`, `ScrollArea`, `TextField` / `ChatField`, `MemberMenu`, `session/cloud.rs`, `NoticeStore`, `theme.rs`, `settings/rows.rs`' `Toggle`, the pure decision functions in `shell.rs` and `shell/windows.rs`.

## Log

- 2026-11-12. Review done by three Sonnet subagents (host / root, screens, widget kit + shell + harness) with the lead session checking the main counts. Candidate 1 started: harness module, `e2e_settings` reference conversion, both scripts fail on a failed check.
- 2026-11-12. Candidate 2 design round: one `Backend` trait, replies as futures, clock through the seam and timers on GPUI's executor, Host tests on `TestAppContext` (checked with a throwaway test, since deleted). Implemented the same day: `Backend` / `CoreBackend`, the recording adapter, 14 Host tests; lib tests and `tools/e2e.ps1` pass on Windows.
- 2026-11-12. Candidate 4: `logic/src/chat_scroll.rs` (`Follow`, 17 tests); `ChatPanel` measures and applies. `gallery_session` captures unchanged apart from caret and focus in the two draft scenes; tests and `tools/e2e.ps1` pass on Windows.
- 2026-11-12. Candidate 5: Host's fields are private; `host/view.rs` builds what the screens draw, `host/event.rs` holds the flat `HostEvent` and the list of which effect goes where; the switch policy, the notice answer, the random nickname and the update start are Host intents. Six more Host tests (20); tests and `tools/e2e.ps1` pass on Windows, gallery captures unchanged apart from caret, focus and the clock.
- 2026-11-12. Candidate 3: `app/src/layers.rs` owns everything above the screen (order, what closes with what, the keyboard, the theme) and answers dialogs with a type; `Root` lost its 14 slots and its last core calls. 11 unit tests and 11 window tests; tests and `tools/e2e.ps1` pass on Windows, e2e captures unchanged apart from the clock and animation timing. The single droplet (O-28) is left for a session with a pointer.
- 2026-11-12. Candidate 1's failing path exercised on Windows (a forced failing check made `tools/e2e.ps1` exit 1; the check was removed again). Five smaller findings done as pure moves: local-time helpers and the chat-size clamp into `logic/`, `Unit` into `ui/style.rs`, the toast measuring through `ui::style`, one `ui::drag::follow_pointer` for the three drag captures. 333 logic tests (three moved in), 115 lib tests (four moved out), 20 host tests and 11 layers tests pass; all examples build without warnings; `tools/e2e.ps1` exits 0 with 91 checks. Its captures against the run before the change: 17 of 32 byte-identical, the rest differing in the clock digits, the caret, member rows mid-animation and a notice mid-fade. Galleries captured before and after: `gallery_home` 9 of 9, `gallery_slider` 3 of 3, `gallery_toast` 12 of 13 (the mid-glide scene differs; the action-button scene is identical), `gallery_settings` 48 of 55 (the seven display-tab scenes with the clock). Dragging was not checked: it needs a pointer.
