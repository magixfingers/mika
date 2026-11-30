# Finish/Your-turn Popup and Apple Watch Push Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** When a Claude Code or Codex session finishes or hands back the turn, Mika opens its corner popup, which stays until clicked. Optionally, every attention moment also goes to the user's Apple Watch through ntfy.

**Architecture:** Reuse the existing alert popup (`alert.rs`) with a new calm `Turn` kind next to `Done`, both sticky, and drive it from `alert_on_change` in `lib.rs`. A new `ntfy.rs` module builds the push (pure, tested) and POSTs it with `ureq` on a background thread. New settings fields in `settings.rs` are mirrored in `src/types.ts` and exposed in `SettingsPage.tsx`.

**Tech Stack:** Tauri 2 (Rust 2024 edition, `ureq` 3, `tiny_http` for tests), React + TypeScript (Vite).

**Spec:** `docs/superpowers/specs/2026-12-01-finish-popup-design.md`

## Global Constraints

- Work on branch `feat/finish-popup-watch`, never `main`.
- The working tree has mode-only changes (100644→100755) on ~70 files. Always stage with `git -c core.fileMode=false add <files>` so they stay out of commits.
- The finished/your-turn popup is **sticky**: no auto-dismiss (`DONE_LINGER` goes away).
- A finished/your-turn popup must never replace a needs-you or permission popup for another session (`AlertState::waiting_on_other`).
- The popup adds **no second sound**. The existing `chime()` in `alert_on_change` stays the only sound for Done/Turn. Call `alert::show(.., ring: None)`.
- New setting `popup_on_finish: bool`, default `true`.
- ntfy: `ntfy_enabled` default `false`; `ntfy_server` default `"https://ntfy.sh"`; `ntfy_topic` default `"mika-"` + 22 random `[A-Za-z0-9]` chars.
- ntfy priorities: Waiting (needs you / permission) → `5`; Done and Turn → `3`.
- Push content is agent, state and short folder path only. Never prompts, code, tool names or permission detail.
- Push titles, exact copy: `"{Label} needs you"`, `"{Label} finished"`, `"{Label}: your turn"`, where Label is `Claude Code` or `Codex`. Body = `short_path(cwd)`.
- Push follows quiet hours, the per-agent tracking switches and the once-per-session rule (`Attention::raise` returned `true`).
- A push failure is logged with `eprintln!("mika: ntfy push failed: {err}")` and never blocks the popup. Timeout 5 s.
- All Rust tests: `cd src-tauri && cargo test`. Frontend check: `npx tsc --noEmit` from the repo root.

## Review Focus

1. **Agent resumes work before the user clicks.** The sticky popup for that session must close by itself; a needs-you popup for it must not. Test: `AlertState::is_calm_for` in Task 3.
2. **Existing settings file without the new fields.** It must load with `popup_on_finish = true`, `ntfy_enabled = false` and a valid random topic. Test in Task 2.
3. **User types a topic with spaces, slashes or emoji.** It's sanitized to allowed chars, and an empty result regenerates a random topic. Test in Task 2.
4. **ntfy server unreachable or slow.** `send` returns `Err` within the timeout, and the popup path never waits on it (fire-and-forget thread). Test against a closed port in Task 1.
5. **Permission request answered in Mika.** That path never calls `alert_on_change`, so it must still push "needs you" once. Covered by Task 4's manual check, because the code lives in `handle_permission`.

---

### Task 0: Branch and land the totals-wrap fix

**Files:** `src/App.css`, `src/Usage.tsx` (already edited: `.total-compact { white-space: nowrap }`, `.total-tokens.long` for ≥1e9)

- [ ] **Step 1:** `git switch -c feat/finish-popup-watch`
- [ ] **Step 2:** `npx tsc --noEmit` → no output, exit 0
- [ ] **Step 3: Commit**

```bash
git -c core.fileMode=false add src/App.css src/Usage.tsx
git commit -m "Keep the compact token total on one line in the billions"
```

---

### Task 1: `ntfy.rs`: build and send a push

**Files:**
- Create: `src-tauri/src/ntfy.rs` (tests in its own `#[cfg(test)] mod tests`)
- Modify: `src-tauri/src/lib.rs:1-9` (add `mod ntfy;`)

**Interfaces:**
- Consumes: `crate::status::AgentState`
- Produces:
  - `pub struct Push { pub title: String, pub body: String, pub priority: u8, pub tags: &'static str }` (`Debug, Clone, PartialEq`)
  - `pub fn push_for(agent: &str, state: AgentState, folder: &str) -> Option<Push>` returns `Some` only for `Waiting`, `Done` and `Turn`. Tags: Waiting `"rotating_light"`, Done `"white_check_mark"`, Turn `"speech_balloon"`.
  - `pub fn clean_topic(raw: &str) -> String` keeps `[A-Za-z0-9_-]`, truncated to 64 chars.
  - `pub fn random_topic() -> String` gives `"mika-"` + 22 chars from `/dev/urandom` mapped onto `[A-Za-z0-9]`.
  - `pub fn topic_url(server: &str, topic: &str) -> Option<String>` is `Some("{server without trailing /}/{topic}")` only when the server starts with `https://` or `http://` and `clean_topic(topic) == topic && !topic.is_empty()`.
  - `pub fn send(server: &str, topic: &str, push: &Push, timeout: Duration) -> Result<(), String>` POSTs the body with headers `Title`, `Priority` and `Tags`.
  - `pub fn send_in_background(server: String, topic: String, push: Push)` spawns a thread, calls `send` with `TIMEOUT` (5 s) and logs on `Err`.

- [ ] **Step 1: Write the failing tests**

```rust
#[test] fn maps_states_to_pushes() {
    let p = push_for("claude", AgentState::Waiting, "~/dev/mika").unwrap();
    assert_eq!((p.title.as_str(), p.body.as_str(), p.priority), ("Claude Code needs you", "~/dev/mika", 5));
    assert_eq!(push_for("codex", AgentState::Done, "x").unwrap().title, "Codex finished");
    assert_eq!(push_for("codex", AgentState::Done, "x").unwrap().priority, 3);
    assert_eq!(push_for("claude", AgentState::Turn, "x").unwrap().title, "Claude Code: your turn");
    assert!(push_for("claude", AgentState::Working, "x").is_none());
}
#[test] fn topics_are_safe() {
    assert_eq!(clean_topic("my topic/🚀-1"), "mytopic-1");
    let t = random_topic();
    assert!(t.starts_with("mika-") && t.len() == 27 && clean_topic(&t) == t);
    assert_ne!(random_topic(), random_topic());
}
#[test] fn builds_urls_only_for_valid_input() {
    assert_eq!(topic_url("https://ntfy.sh/", "abc").as_deref(), Some("https://ntfy.sh/abc"));
    assert!(topic_url("ftp://x", "abc").is_none());
    assert!(topic_url("https://ntfy.sh", "a b").is_none());
    assert!(topic_url("https://ntfy.sh", "").is_none());
}
#[test] fn posts_headers_and_body() {
    // tiny_http on 127.0.0.1:0; spawn a thread that receives one request and records
    // method, url, the Title/Priority/Tags headers and the body; respond 200.
    // send(&format!("http://{addr}"), "t1", &push_for("claude", AgentState::Waiting, "~/m").unwrap(), 2s) == Ok(())
    // assert: POST, "/t1", Title "Claude Code needs you", Priority "5", Tags "rotating_light", body "~/m".
}
#[test] fn unreachable_server_fails_fast() {
    // Bind a TcpListener on 127.0.0.1:0, read its port, drop it.
    let started = std::time::Instant::now();
    assert!(send(&format!("http://127.0.0.1:{port}"), "t", &push, Duration::from_secs(2)).is_err());
    assert!(started.elapsed() < Duration::from_secs(3));
}
```

- [ ] **Step 2:** `cd src-tauri && cargo test ntfy` → FAIL (module/functions not defined)
- [ ] **Step 3: Implement** the Interfaces above in `ntfy.rs`. Build the `ureq::Agent` the way `claude_limits.rs:45` does (`config_builder().timeout_global(Some(timeout))`, plus `http_status_as_error(true)` so a 4xx/5xx is an `Err`).
- [ ] **Step 4:** `cargo test ntfy` → 5 passed
- [ ] **Step 5: Commit** `git -c core.fileMode=false add src-tauri/src/ntfy.rs src-tauri/src/lib.rs && git commit -m "Add ntfy push builder and sender"`

---

### Task 2: Settings fields

**Files:**
- Modify: `src-tauri/src/settings.rs` (the `Settings` struct at about line 59, `Default` at about line 94, `sanitized` at about line 121, tests at about line 294)

**Interfaces:**
- Consumes: `ntfy::{clean_topic, random_topic}`
- Produces: `Settings.popup_on_finish: bool`, `Settings.ntfy_enabled: bool`, `Settings.ntfy_server: String`, `Settings.ntfy_topic: String`; `Settings::push_allowed_at(&self, now: NaiveTime) -> bool` (`ntfy_enabled && !is_quiet(now)`) and `push_allowed(&self) -> bool` (using local now).

- [ ] **Step 1: Write the failing tests**

```rust
#[test] fn new_alert_settings_default_sensibly() {
    let s: Settings = serde_json::from_str(r#"{"sound":"Glass"}"#).unwrap();
    let s = s.sanitized();
    assert!(s.popup_on_finish && !s.ntfy_enabled);
    assert_eq!(s.ntfy_server, "https://ntfy.sh");
    assert!(s.ntfy_topic.starts_with("mika-") && s.ntfy_topic.len() == 27);
}
#[test] fn sanitizes_ntfy_fields() {
    let s = Settings { ntfy_topic: "my topic!".into(), ntfy_server: " https://ntfy.example.com/ ".into(), ..Settings::default() }.sanitized();
    assert_eq!(s.ntfy_topic, "mytopic");
    assert_eq!(s.ntfy_server, "https://ntfy.example.com");
    let s = Settings { ntfy_topic: "🚀".into(), ..Settings::default() }.sanitized();
    assert!(s.ntfy_topic.starts_with("mika-"));
}
#[test] fn quiet_hours_hold_back_pushes() {
    let s = Settings { ntfy_enabled: true, quiet_hours: true, quiet_start: "22:00".into(), quiet_end: "08:00".into(), ..Settings::default() };
    assert!(!s.push_allowed_at(NaiveTime::from_hms_opt(23, 0, 0).unwrap()));
    assert!(s.push_allowed_at(NaiveTime::from_hms_opt(12, 0, 0).unwrap()));
    assert!(!Settings::default().push_allowed_at(NaiveTime::from_hms_opt(12, 0, 0).unwrap()));
}
```

- [ ] **Step 2:** `cargo test settings` → FAIL (unknown fields)
- [ ] **Step 3: Implement.** Add the fields under `// Alerts` with doc comments, the defaults from Global Constraints, and in `sanitized` trim the server plus strip a trailing `/`, set `ntfy_topic = clean_topic(..)` and regenerate with `random_topic()` when it's empty. Add `push_allowed_at` / `push_allowed`.
- [ ] **Step 4:** `cargo test` → all pass
- [ ] **Step 5: Commit** `git -c core.fileMode=false add src-tauri/src/settings.rs && git commit -m "Add popup-on-finish and ntfy settings"`

---

### Task 3: Sticky popup for finished and your turn

**Files:**
- Modify: `src-tauri/src/alert.rs` (`AlertKind` at line 29, `AlertState` at line 59, `show` at lines 81-140, `DONE_LINGER` at line 25)
- Modify: `src-tauri/src/lib.rs` (`alert_on_change` Done/Turn branches at about lines 510-523; `track` back-to-work block at about line 580; `open_alert_target` at line 164; `open_attention` at line 189)
- Modify: `src/types.ts` (`AlertInfo.kind` union), `src/AlertPopup.tsx:73-93` (eyebrow and Mika state)

**Interfaces:**
- Produces:
  - `AlertKind::Turn` (serializes `"turn"`)
  - `impl AlertKind { pub fn needs_answer(self) -> bool }`, true for `Waiting` and `Permission`
  - `AlertState::is_calm_for(&self, session_id: &str) -> bool`: the current popup is Done/Turn for that session
  - `waiting_on_other` now uses `a.kind.needs_answer()` instead of `!= Done`

- [ ] **Step 1: Write the failing tests** (in `alert.rs` tests)

```rust
fn state_with(kind: AlertKind, session: &str) -> AlertState {
    let s = AlertState::default();
    *s.current.lock().unwrap() = Some(AlertInfo { kind, session_id: session.into(), agent: "claude".into(), title: String::new(), body: String::new(), tool: None, host_app: None, pid: None, since_ms: 0, request_id: None, detail: None, can_always: false });
    s
}
#[test] fn calm_popups_never_block_others() {
    assert!(!state_with(AlertKind::Turn, "a").waiting_on_other("b"));
    assert!(!state_with(AlertKind::Done, "a").waiting_on_other("b"));
    assert!(state_with(AlertKind::Waiting, "a").waiting_on_other("b"));
}
#[test] fn knows_which_popup_closes_when_work_resumes() {
    assert!(state_with(AlertKind::Done, "a").is_calm_for("a"));
    assert!(state_with(AlertKind::Turn, "a").is_calm_for("a"));
    assert!(!state_with(AlertKind::Turn, "a").is_calm_for("b"));
    assert!(!state_with(AlertKind::Waiting, "a").is_calm_for("a"));
}
```

- [ ] **Step 2:** `cargo test alert` → FAIL
- [ ] **Step 3: Implement in `alert.rs`.** Add `Turn`, `needs_answer` and `is_calm_for`. Delete `DONE_LINGER` and its thread in `show`. The ring count becomes `if info.kind.needs_answer() { MAX_RINGS } else { 1 }`.
- [ ] **Step 4: Wire it up in `lib.rs::alert_on_change`.** In the Done and Turn branches, when `raise(..)` returns true and `settings.alert_popup && settings.popup_on_finish && !busy`, call `alert::show(app, info(AlertKind::Done | AlertKind::Turn, title, folder), None)`. Titles: `"{label} finished"` and `"{label}: your turn"`. Keep `chime()` exactly as it is.
- [ ] **Step 5: Close and clear in `lib.rs`.**
  - In `track`'s back-to-work block, also call `alert::dismiss(app)` when `app.state::<AlertState>().is_calm_for(&id)`. Do this even if the attention item was already gone.
  - In `open_alert_target`'s non-permission path, before `alert::open_target`, remove the current popup's session from `Attention` and call `attention::publish`.
  - In `open_attention`, call `alert::dismiss` when `is_calm_for(&session_id)`.
- [ ] **Step 6: Frontend.** Add `"turn"` to the kind union in `types.ts`. In `AlertPopup.tsx`, the eyebrow is `"Finished"` for done, `"Your turn"` for turn, then the existing permission and needs-you copy. Mika's state is `"done"` for done, `"turn"` for turn (`AgentState` in `types.ts:49` already includes it), otherwise `"waiting"`.
- [ ] **Step 7:** `cargo test` → all pass; `npx tsc --noEmit` → exit 0
- [ ] **Step 8: Commit** `git -c core.fileMode=false add src-tauri/src/alert.rs src-tauri/src/lib.rs src/types.ts src/AlertPopup.tsx && git commit -m "Keep a popup up when an agent finishes or hands back the turn"`

---

### Task 4: Push to the Watch, test button and settings UI

**Files:**
- Modify: `src-tauri/src/lib.rs` (`alert_on_change`; `handle_permission` at about line 615; new command; `invoke_handler` at line 707)
- Modify: `src/types.ts` (`Settings`), `src/SettingsPage.tsx` (Alerts section at about line 220)

**Interfaces:**
- Consumes: `ntfy::{push_for, send, send_in_background, TIMEOUT}`, `Settings::push_allowed`, `Settings.{popup_on_finish, ntfy_enabled, ntfy_server, ntfy_topic}`
- Produces:
  - `fn push_to_watch(settings: &Settings, agent: &str, state: AgentState, cwd: Option<&str>)` (private to lib.rs)
  - `#[tauri::command] async fn ntfy_test(app: AppHandle) -> Result<(), String>`, which sends `Push { title: "Mika test", body: "Alerts will arrive here.", priority: 3, tags: "ghost" }` synchronously via `send` and returns its error text

- [ ] **Step 1: Write `push_to_watch`.** It returns early unless `settings.push_allowed()`, builds `push_for(agent, state, &short_path(cwd))`, and calls `send_in_background(server, topic, push)`.
- [ ] **Step 2: Call sites.**
  - In `alert_on_change`, call it wherever `raise(..)` returned true. That's all three branches; capture Waiting's currently-ignored return value.
  - In `handle_permission`'s Mika-answers path, right after `track`, call it with `AgentState::Waiting` when `change`'s `before != Some(AgentState::Waiting)`. The tracking switch is already checked there.
- [ ] **Step 3: Command.** Add `ntfy_test` and register it in `generate_handler!`.
- [ ] **Step 4: Settings types.** Add `popup_on_finish: boolean; ntfy_enabled: boolean; ntfy_server: string; ntfy_topic: string;` to `Settings` in `types.ts`.
- [ ] **Step 5: Settings UI** in the Alerts section, using the existing `Row`/`Toggle` components:
  - Under the `alert_popup` block, add a `Row` "Popup when an agent finishes or hands you the turn" with hint "Stays on screen until you click it." and a `Toggle` for `popup_on_finish`.
  - Update the hints on "Your turn" and "Alert when an agent finishes" to stop saying the ghost is the only signal.
  - New `Section title="Phone & Watch"`:
    - `Row` "Send alerts to ntfy" with hint "Sends the agent, its state and the folder name to your ntfy server. Nothing else leaves your Mac."
    - Then, when enabled: `Row` "Server" with a text input bound to `ntfy_server`.
    - `Row` "Topic" with a text input bound to `ntfy_topic`, a "Copy" button and the hint "Subscribe to this topic in the ntfy iPhone app. Your Watch shows what your iPhone receives. Anyone who knows the topic can read it."
    - `Row` with a "Send test" button that calls `invoke("ntfy_test")` and shows "Sent" or the error text inline (no `alert()`).
- [ ] **Step 6:** `cargo test` → pass; `npx tsc --noEmit` → exit 0
- [ ] **Step 7: Manual check** in `npm run tauri dev`:
  - Turn ntfy on and press Send test. A topic on `https://ntfy.sh/<topic>`, opened in a browser, shows "Mika test".
  - Let a Claude Code session finish. The corner popup appears, stays past 15 s, and one chime plays. The browser topic shows "Claude Code finished".
  - Trigger a permission request answered in Mika. The topic shows "Claude Code needs you" once.
  - Start typing in a finished session. Its popup closes by itself.
- [ ] **Step 8: Commit** `git -c core.fileMode=false add src-tauri/src/lib.rs src/types.ts src/SettingsPage.tsx && git commit -m "Send attention alerts to the Apple Watch through ntfy"`

---

### Task 5: Docs

**Files:** `README.md` (Trust boundaries and privacy at line 262, capabilities), `PRODUCT.md`

- [ ] **Step 1: README.** Change "One outbound request" to say ntfy is the second, optional outbound request: off by default, sends agent, state and folder path to the configured server, and the topic name is the only secret. Add the popup-on-finish and Phone & Watch rows to the capabilities/settings reference.
- [ ] **Step 2: PRODUCT.md.** In "Fully local", add "…and, when the user turns it on, alerts sent to their ntfy topic". In Product Purpose, say finished/your-turn also open the popup, which stays until clicked. Note: PRODUCT.md already has uncommitted edits from the menu-bar work that describe shipped behaviour. They go in this commit.
- [ ] **Step 3: Commit** `git -c core.fileMode=false add README.md PRODUCT.md docs/superpowers && git commit -m "Document the finish popup and ntfy alerts"`
