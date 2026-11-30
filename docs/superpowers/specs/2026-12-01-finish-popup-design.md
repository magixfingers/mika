# Popup when an agent finishes or hands back the turn

## Intent

When Claude Code or Codex finishes a task, or hands the next step back to the user, Mika should
get the user's attention with a sound and a visual popup. Right now only a blocked agent ("needs
you") opens the popup. Finished and your-turn only make the menu-bar ghost bob and play one chime,
which is easy to miss.

## Goals

- Finished (`AgentState::Done`) and your turn (`AgentState::Turn`) open the corner alert popup,
  alongside the menu-bar ghost they already raise.
- The popup **stays until the user clicks it**, with no auto-dismiss. Clicking it goes to that
  agent's terminal tab or app, the same as the needs-you popup.
- The sound these events already play stays the same: one chime per session, following sound
  settings and quiet hours.
- A new setting in Settings → Alerts, "Popup when an agent finishes or hands you the turn", on by
  default. When it's off, behaviour is what it is today (ghost only).

## Non-goals / anti-goals

- No change to needs-you or permission popups, or to the ringtone.
- A finished/your-turn popup must never replace or cover a needs-you or permission popup that is
  still waiting for an answer (`AlertState::waiting_on_other`). In that case the event only raises
  the ghost, as it does today.
- No scanning of what the agent wrote. Triggers are the hook states only.

## Approaches

1. **Reuse the existing `AlertKind::Done` popup (picked).** It already exists in `alert.rs` with a
   single-chime style. The changes: drop its `DONE_LINGER` auto-dismiss, use it for both Done and
   Turn with a title that fits each ("finished" / "your turn"), and call it from the Done/Turn
   branches in `lib.rs`.
2. Native macOS notifications (`UNUserNotificationCenter`). Rejected: banners auto-hide unless the
   user switches the style to "Alerts" system-wide, they can't jump to the exact terminal tab as
   reliably, and they look different from Mika's popup.
3. Make the menu-bar ghost list open by itself. Rejected: it sits under the menu bar and is
   smaller and easier to miss than the corner popup.

## Decisions

- The popup is sticky (user's choice).
- A newer finished/your-turn popup replaces an older one. Only one popup is on screen at a time,
  matching today's single-window design. Anything older is still in the ghost's attention list.
  *(My call.)*
- Clicking the popup or the attention-list row for that session clears both. *(My call.)*
- When an agent goes back to work, the popup for that session closes on its own, the same way the
  item leaves the attention list. *(My call.)*
- Sound: the popup does not add a second sound. The existing single chime plays (Turn only when
  `turn_alert == "chime"`, Done when `alert_on_done`). *(My call.)*

## Part 2: Apple Watch push through ntfy

### Intent

The same moments (needs you, permission request, finished, your turn) should also reach the
user's Apple Watch when they're away from the Mac. macOS notifications never forward to the
Watch; only iPhone notifications do. So Mika posts each alert to an ntfy topic, the ntfy iPhone
app receives it, and the Watch mirrors it. (User's choice: ntfy.)

### Goals

- New Settings → Alerts section "Phone & Watch (ntfy)", **off by default**. It's opt-in because
  PRODUCT.md promises "fully local".
- Fields: server (default `https://ntfy.sh`), topic (pre-filled with a random, unguessable name
  like `mika-<22 random chars>`, which the user can change), and a "Send test" button.
- Short setup copy: install ntfy on the iPhone, subscribe to this topic, allow notifications.
  Watch mirroring then works with no extra setup.
- Priority: needs you / permission → `urgent` (5, strongest Watch haptic); finished / your turn
  → `default` (3).
- Message: title like "Claude needs you" / "Codex finished", body = short folder path (e.g.
  `~/DEVELOPMENT/mika`). Tags give a one-glance icon.
- Fires on the same events, with the same once-per-session rule, as the popup/ghost. Quiet hours
  apply. *(My call.)*
- Sending is fire-and-forget on a background thread with a short timeout (about 5 s). A failure is
  logged and never blocks or delays the popup.

### Anti-goals

- Never send prompts, code, tool commands or permission details, only agent, state and folder.
  (The permission popup shows the command locally; the push just says "needs you".)
- No answering permission requests from the Watch (ntfy actions could, but that would open a
  network path into the agent. Out of scope).

### Privacy & docs

- README/PRODUCT.md: add a line saying that when ntfy is on, the agent name, state and folder
  path are sent to the configured ntfy server, and that the topic name is the only secret: anyone
  who knows it can read the topic.
- Self-hosted ntfy works by changing the server field.

### Approaches (for the push)

1. **ntfy (picked by the user).** Free, plain HTTP POST, no account needed.
2. Pushover. Has emergency priority that repeats until acknowledged; costs about $5. Not picked.
3. iMessage to self. Free and Apple-only, but self-messages often don't notify. Rejected.

## Left to the builder

- The setting's field name (e.g. `popup_on_finish: bool`, serde default `true` so existing
  settings files load) and where the toggle sits in `SettingsPage.tsx`.
- Popup copy for each kind.
- Tests in the style of `status.rs` and `settings.rs` for the setting default and the
  "don't cover a waiting popup" rule.
