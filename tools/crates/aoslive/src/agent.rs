//! AI agent sessions as live activities. Each agent runs `aoslive hook <id>`
//! on its hook events (its module installs them system-wide: Claude Code,
//! Codex, Gemini CLI; see `dotfiles/etc/`); the hook reports
//! to this process over D-Bus (`org.agentos.Live`), so every session on the
//! machine shows what it is doing, and a permission request can be answered
//! from its card or the companion app.

use crate::notify::{LIVE, LPATH};
use aosblue::dbus::{Arg, Bus, Msg};
use std::time::{Duration, Instant};

/// A finished session's card stays this long: long enough to read, then it goes.
const DONE: Duration = Duration::from_secs(10);
/// A session waiting for you to type keeps its card this long; the bar and the
/// notification center still show it after.
const WAIT: Duration = Duration::from_secs(60);
/// A working session silent this long has likely died with its terminal.
const STALE: Duration = Duration::from_secs(1800);
const DBUS: &str = "org.freedesktop.DBus";

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum State {
    /// At its prompt, not yet asked anything: no card.
    Idle,
    Working,
    /// Waiting for you to type.
    Waiting,
    Done,
}

pub struct Ask {
    pub id: u32,
    pub tool: String,
    pub detail: String,
    /// The waiting hook's bus name: when it leaves, the request was answered
    /// elsewhere (the terminal or the agent's app) or timed out.
    pub hook: String,
}

pub struct Session {
    pub id: String,
    /// Which agent: an id of aosagent's registry.
    pub agent: String,
    pub project: String,
    pub what: String,
    pub state: State,
    pub ask: Option<Ask>,
    pub at: Instant,
}

impl Session {
    /// What the desktop calls its agent: "Claude", "Codex".
    pub fn label(&self) -> &str {
        aosagent::all()
            .iter()
            .find(|a| a.id == self.agent)
            .map_or(&self.agent, |a| &a.label)
    }

    pub fn shown(&self, now: Instant) -> bool {
        let age = now.saturating_duration_since(self.at);
        self.ask.is_some()
            || match self.state {
                State::Idle => false,
                State::Working => age < STALE,
                State::Waiting => age < WAIT,
                State::Done => age < DONE,
            }
    }
}

/// Hears the waiting hook leave the bus.
fn rule(hook: &str) -> String {
    format!("type='signal',sender='{DBUS}',member='NameOwnerChanged',arg0='{hook}'")
}

/// Settle a session's request, if any: stop watching its hook and tell it
/// to leave (answered in the terminal, it would otherwise wait for the rest
/// of the session).
fn settle(bus: &mut Bus, s: &mut Session) {
    if let Some(a) = s.ask.take() {
        let _ = bus.unwatch(&rule(&a.hook));
        let _ = bus.signal(LPATH, LIVE, "Settled", &[Arg::U32(a.id)]);
    }
}

#[derive(Default)]
pub struct Agents {
    pub list: Vec<Session>,
    next: u32,
}

impl Agents {
    pub fn shown(&self, now: Instant) -> impl Iterator<Item = &Session> {
        self.list.iter().filter(move |s| s.shown(now))
    }

    /// Sessions working, and requests waiting for an answer (for the bar).
    pub fn counts(&self, now: Instant) -> (usize, usize) {
        let s = self.shown(now);
        let (mut w, mut a) = (0, 0);
        for s in s {
            w += usize::from(s.state == State::Working && s.ask.is_none());
            a += usize::from(s.ask.is_some());
        }
        (w, a)
    }

    /// When a card next leaves on its own.
    pub fn deadline(&self, now: Instant) -> Option<Duration> {
        self.shown(now)
            .filter(|s| s.ask.is_none())
            .map(|s| {
                let keep = match s.state {
                    State::Working => STALE,
                    State::Waiting => WAIT,
                    _ => DONE,
                };
                (s.at + keep).saturating_duration_since(now)
            })
            .min()
    }

    fn session(&mut self, id: &str, cwd: &str, agent: &str) -> &mut Session {
        let i = match self.list.iter().position(|s| s.id == id) {
            Some(i) => i,
            None => {
                self.list.push(Session {
                    id: id.into(),
                    agent: String::new(),
                    project: String::new(),
                    what: String::new(),
                    state: State::Idle,
                    ask: None,
                    at: Instant::now(),
                });
                self.list.len() - 1
            }
        };
        let s = &mut self.list[i];
        // An older hook sends no agent: it was Claude Code's.
        s.agent = if agent.is_empty() { "claude" } else { agent }.into();
        let name = cwd.trim_end_matches('/').rsplit('/').next().unwrap_or(cwd);
        if !name.is_empty() {
            s.project = name.into();
        }
        s
    }

    /// Answer a request from its card or the companion app; the waiting hook
    /// hears it as the `Answered` signal.
    pub fn answer(&mut self, bus: &mut Bus, id: u32, allow: bool) -> bool {
        let Some(s) = self
            .list
            .iter_mut()
            .find(|s| s.ask.as_ref().is_some_and(|a| a.id == id))
        else {
            return false;
        };
        // The answer first: the hook acts on it before it hears Settled.
        let _ = bus.signal(LPATH, LIVE, "Answered", &[Arg::U32(id), Arg::Bool(allow)]);
        settle(bus, s);
        s.state = State::Working;
        s.what = if allow { "Allowed" } else { "Denied" }.into();
        s.at = Instant::now();
        true
    }

    /// A hook's report or request, or a waiting hook leaving the bus.
    /// Some(changed) when the message was for us.
    pub fn handle(&mut self, bus: &mut Bus, m: &Msg) -> Option<bool> {
        if m.member == "NameOwnerChanged" && m.iface == DBUS {
            let gone = m.arg(0).str()?;
            let s = self
                .list
                .iter_mut()
                .find(|s| s.ask.as_ref().is_some_and(|a| a.hook == gone))?;
            settle(bus, s);
            return Some(true);
        }
        if m.path != LPATH {
            return None;
        }
        let a = |i| m.arg(i).str().unwrap_or_default();
        match m.member.as_str() {
            // Agent(session, cwd, event, detail, agent): no reply wanted.
            "Agent" => {
                let (event, detail) = (a(2), a(3));
                let s = self.session(a(0), a(1), a(4));
                s.at = Instant::now();
                // Any news means a pending request was settled.
                settle(bus, s);
                if event == "end" {
                    self.list.retain(|s| s.id != a(0));
                    return Some(true);
                }
                (s.state, s.what) = match event {
                    "prompt" => (State::Working, "Thinking".into()),
                    "tool" => (State::Working, detail.into()),
                    "wait" => (State::Waiting, detail.into()),
                    "done" => (State::Done, detail.into()),
                    _ => (State::Idle, String::new()),
                };
                Some(true)
            }
            // Ask(session, cwd, tool, detail, agent) -> id
            "Ask" => {
                self.next = self.next.wrapping_add(1).max(1);
                let id = self.next;
                let hook = m.sender.clone();
                let _ = bus.watch(&rule(&hook));
                let s = self.session(a(0), a(1), a(4));
                s.at = Instant::now();
                settle(bus, s);
                s.ask = Some(Ask {
                    id,
                    tool: a(2).into(),
                    detail: a(3).into(),
                    hook,
                });
                let _ = bus.reply(m, &[Arg::U32(id)]);
                Some(true)
            }
            "Answer" => {
                let id = m.arg(0).int().unwrap_or(0) as u32;
                let c = self.answer(bus, id, m.arg(1).bool().unwrap_or(false));
                let _ = bus.reply(m, &[]);
                Some(c)
            }
            _ => None,
        }
    }

    pub fn json(&self, now: Instant) -> serde_json::Value {
        let v: Vec<_> = self
            .shown(now)
            .map(|s| {
                serde_json::json!({
                    "agent": s.label(),
                    "project": s.project,
                    "what": s.what,
                    "state": format!("{:?}", s.state).to_lowercase(),
                    "ask": s.ask.as_ref().map(|a| serde_json::json!({
                        "id": a.id, "tool": a.tool, "detail": a.detail,
                    })),
                })
            })
            .collect();
        v.into()
    }
}
