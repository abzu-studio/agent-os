//! `aosdisplay`: the display's jobs that outlive the Settings window.
//!
//!   night          hold the night light's colour transform while it is on
//!   bright [+-]N   set every monitor's brightness to N percent, or step it
//!
//! `night` sleeps in poll(2) on the Wayland socket and the Agent OS state
//! folder, wakes only when the choice or the theme changes, and exits when
//! the night light is turned off (Hyprland then drops the transform).

use std::error::Error;
use std::process::ExitCode;

use aosset::{bright, display, night, themes};
use rustix::event::{PollFd, PollFlags, poll};
use smithay_client_toolkit::reexports::client::{
    Connection, Dispatch, QueueHandle,
    globals::{GlobalListContents, registry_queue_init},
    protocol::{
        wl_output::{self, WlOutput},
        wl_registry::{self, WlRegistry},
    },
};
use wayland_protocols_hyprland::ctm_control::v1::client::hyprland_ctm_control_manager_v1::{
    Event as CtmEvent, HyprlandCtmControlManagerV1 as Ctm,
};

type Res = Result<(), Box<dyn Error>>;

fn main() -> ExitCode {
    let mut a = std::env::args().skip(1);
    let r = match (a.next().as_deref(), a.next()) {
        (Some("night"), None) => night_light(),
        (Some("bright"), Some(n)) => brightness(&n),
        _ => {
            eprintln!("usage: aosdisplay night | bright [+-]N");
            return ExitCode::from(2);
        }
    };
    match r {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("aosdisplay: {e}");
            ExitCode::FAILURE
        }
    }
}

/// Brightness keys: every monitor that can be reached, by step or to a value.
fn brightness(arg: &str) -> Res {
    let n: i16 = arg.parse()?;
    let step = arg.starts_with(['+', '-']);
    let mut any = false;
    for m in display::monitors() {
        if let Some(b) = m.bright {
            let v = if step { i16::from(b) + n } else { n };
            bright::set(&m.name, v.clamp(0, 100) as u8)?;
            any = true;
        }
    }
    // Keys pressed on a screen that may answer now (DDC/CI turned on since).
    bright::retry();
    any.then_some(()).ok_or_else(|| {
        "no screen's brightness can be set (DDC/CI off, or i2c-dev not loaded)".into()
    })
}

struct Holder {
    /// Outputs by their registry name.
    outs: Vec<(u32, WlOutput)>,
    /// Another client holds the transform.
    blocked: bool,
    /// An output came or went: set the transform again.
    fresh: bool,
}

fn night_light() -> Res {
    let conn = Connection::connect_to_env()?;
    let (globals, mut q) = registry_queue_init::<Holder>(&conn)?;
    let qh = q.handle();
    let ctm: Ctm = globals.bind(&qh, 1..=2, ())?;
    let outs = globals.contents().with_list(|l| {
        l.iter()
            .filter(|g| g.interface == "wl_output")
            .map(|g| {
                (
                    g.name,
                    globals.registry().bind(g.name, g.version.min(4), &qh, ()),
                )
            })
            .collect()
    });
    let mut st = Holder {
        outs,
        blocked: false,
        fresh: true,
    };
    q.roundtrip(&mut st)?;
    let watch = aosglass::ThemeWatch::new()?;
    let mut shown = None;
    while !st.blocked {
        let n = night::load();
        if n.mode == 0 {
            break;
        }
        let cur = themes::current();
        let light = themes::list().iter().any(|t| t.light && t.name == cur);
        let want = night::wanted(n, light);
        if want != shown || st.fresh {
            let [r, g, b] = want.map_or([1.0; 3], night::gains);
            for (_, o) in &st.outs {
                ctm.set_ctm_for_output(o, r, 0.0, 0.0, 0.0, g, 0.0, 0.0, 0.0, b);
            }
            ctm.commit();
            (shown, st.fresh) = (want, false);
        }
        q.flush()?;
        let Some(guard) = q.prepare_read() else {
            q.dispatch_pending(&mut st)?;
            continue;
        };
        let ready = {
            let fd = guard.connection_fd();
            let mut fds = [
                PollFd::new(&fd, PollFlags::IN),
                PollFd::new(&watch, PollFlags::IN),
            ];
            match poll(&mut fds, None) {
                Ok(_) | Err(rustix::io::Errno::INTR) => {}
                Err(e) => return Err(e.into()),
            }
            !fds[0].revents().is_empty()
        };
        if ready {
            guard.read()?;
        } else {
            drop(guard);
        }
        q.dispatch_pending(&mut st)?;
        watch.fired();
    }
    Ok(())
}

impl Dispatch<WlRegistry, GlobalListContents> for Holder {
    fn event(
        st: &mut Self,
        reg: &WlRegistry,
        ev: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        match ev {
            wl_registry::Event::Global {
                name,
                interface,
                version,
            } if interface == "wl_output" => {
                st.outs.push((name, reg.bind(name, version.min(4), qh, ())));
                st.fresh = true;
            }
            wl_registry::Event::GlobalRemove { name } => {
                st.outs.retain(|(n, _)| *n != name);
                st.fresh = true;
            }
            _ => {}
        }
    }
}

impl Dispatch<WlOutput, ()> for Holder {
    fn event(
        _: &mut Self,
        _: &WlOutput,
        _: wl_output::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<Ctm, ()> for Holder {
    fn event(st: &mut Self, _: &Ctm, ev: CtmEvent, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let CtmEvent::Blocked = ev {
            st.blocked = true;
        }
    }
}
