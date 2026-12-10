//! `aosvoice mcp`: the Agent OS MCP server (stdio, newline-delimited JSON-RPC).
//! Claude drives the desktop through these tools; each does one thing and
//! answers in one short line it can repeat aloud.

use crate::hypr::{self, dispatch, lua};
use serde_json::{Value, json};
use std::io::{BufRead, Write};
use std::process::Command;

pub fn serve() -> std::io::Result<()> {
    let mut out = std::io::stdout().lock();
    for line in std::io::stdin().lock().lines() {
        let Ok(m) = serde_json::from_str::<Value>(&line?) else {
            continue;
        };
        let Some(id) = m.get("id").cloned() else {
            continue;
        }; // notifications
        let p = &m["params"];
        let result = match m["method"].as_str().unwrap_or("") {
            "initialize" => json!({
                "protocolVersion": p["protocolVersion"].as_str().unwrap_or("2025-06-18"),
                "capabilities": { "tools": {} },
                "serverInfo": { "name": "aos", "version": env!("CARGO_PKG_VERSION") },
            }),
            "tools/list" => json!({ "tools": tools() }),
            "tools/call" => {
                let (text, err) = match call(p["name"].as_str().unwrap_or(""), &p["arguments"]) {
                    Ok(t) => (t, false),
                    Err(t) => (t, true),
                };
                json!({ "content": [{ "type": "text", "text": text }], "isError": err })
            }
            _ => json!({}),
        };
        writeln!(
            out,
            "{}",
            json!({ "jsonrpc": "2.0", "id": id, "result": result })
        )?;
        out.flush()?;
    }
    Ok(())
}

fn tool(name: &str, desc: &str, props: Value, req: &[&str]) -> Value {
    json!({ "name": name, "description": desc,
        "inputSchema": { "type": "object", "properties": props, "required": req } })
}

fn tools() -> Value {
    let s = |d: &str| json!({ "type": "string", "description": d });
    let one = |d: &str, v: &[&str]| json!({ "type": "string", "enum": v, "description": d });
    json!([
        tool(
            "workspace",
            "Go to a workspace: a number, \"modules\" (mixer, Bluetooth, task manager), or e+1 / e-1 for next / previous.",
            json!({ "target": s("workspace") }),
            &["target"]
        ),
        tool(
            "windows",
            "List open windows: class, title, workspace; the focused one is marked *.",
            json!({}),
            &[]
        ),
        tool(
            "window",
            "Act on a window found by class or title (case-insensitive substring); without match, the focused window. move needs workspace.",
            json!({ "action": one("what to do", &["focus", "close", "fullscreen", "float", "move"]),
                    "match": s("class or title text"), "workspace": s("for move") }),
            &["action"]
        ),
        tool(
            "launch",
            "Open an installed app by name (desktop entries: name, generic name, keywords).",
            json!({ "app": s("app name, e.g. Brave, files, terminal") }),
            &["app"]
        ),
        tool(
            "volume",
            "Read or set the default speaker (output) or microphone (mic): level in percent, change by a signed percent, or mute.",
            json!({ "device": one("which", &["output", "mic"]), "level": { "type": "number" },
                    "change": { "type": "number" }, "mute": { "type": "boolean" } }),
            &["device"]
        ),
        tool(
            "media",
            "Control what is playing (music, videos, a phone over Bluetooth); status lists players.",
            json!({ "action": one("what to do", &["play-pause", "next", "previous", "status"]) }),
            &["action"]
        ),
        tool(
            "bluetooth",
            "List Bluetooth devices, connect or disconnect one by name, or turn Bluetooth on or off.",
            json!({ "action": one("what to do", &["list", "connect", "disconnect", "on", "off"]), "device": s("device name") }),
            &["action"]
        ),
        tool(
            "theme",
            "List the themes, switch to one by name, or switch to light or dark mode.",
            json!({ "action": one("what to do", &["list", "set", "light", "dark"]), "name": s("theme for set") }),
            &["action"]
        ),
        tool(
            "system",
            "CPU load, memory and the busiest processes.",
            json!({}),
            &[]
        ),
    ])
}

type R = Result<String, String>;

fn call(name: &str, a: &Value) -> R {
    let arg = |k: &str| a[k].as_str().unwrap_or("").trim();
    match name {
        "workspace" => {
            let t = arg("target");
            let t = if t.parse::<i32>().is_ok() || t.starts_with("e") {
                t.to_string()
            } else {
                format!("name:{t}")
            };
            ok(dispatch(&format!(
                "hl.dsp.focus({{ workspace = {} }})",
                lua(&t)
            )))
        }
        "windows" => Ok(windows()),
        "window" => window(arg("action"), arg("match"), arg("workspace")),
        "launch" => launch(arg("app")),
        "volume" => volume(a),
        "media" => {
            let act = arg("action");
            let o = run(
                home_bin("aoslive"),
                &[if act == "status" { "--status" } else { act }],
            )?;
            Ok(if o.is_empty() {
                format!("media {act}")
            } else {
                o
            })
        }
        "bluetooth" => bluetooth(arg("action"), arg("device")).map_err(|e| e.to_string())?,
        "theme" => theme(arg("action"), arg("name")),
        "system" => Ok(system()),
        _ => Err(format!("no tool {name}")),
    }
}

fn ok(r: String) -> R {
    if r.trim() == "ok" || r.is_empty() {
        Ok("done".into())
    } else {
        Err(r)
    }
}

fn run(cmd: impl AsRef<std::ffi::OsStr>, args: &[&str]) -> R {
    let o = Command::new(cmd)
        .args(args)
        .output()
        .map_err(|e| e.to_string())?;
    let text = String::from_utf8_lossy(&o.stdout).trim().to_string();
    if o.status.success() {
        Ok(text)
    } else {
        Err(format!(
            "{text} {}",
            String::from_utf8_lossy(&o.stderr).trim()
        ))
    }
}

fn home_bin(n: &str) -> std::path::PathBuf {
    std::path::Path::new(&std::env::var_os("HOME").unwrap_or_default())
        .join(".local/bin")
        .join(n)
}

fn windows() -> String {
    let focus = hypr::json("activewindow")["address"]
        .as_str()
        .unwrap_or("")
        .to_string();
    let c = hypr::json("clients");
    let lines: Vec<String> = c
        .as_array()
        .into_iter()
        .flatten()
        .filter(|w| w["mapped"].as_bool().unwrap_or(true))
        .map(|w| {
            format!(
                "{}{} | {} | {}",
                if w["address"].as_str() == Some(&focus) {
                    "* "
                } else {
                    ""
                },
                w["class"].as_str().unwrap_or(""),
                w["title"].as_str().unwrap_or("").trim(),
                w["workspace"]["name"].as_str().unwrap_or("")
            )
        })
        .collect();
    if lines.is_empty() {
        "no windows".into()
    } else {
        lines.join("\n")
    }
}

fn window(act: &str, m: &str, ws: &str) -> R {
    if !m.is_empty() {
        let q = m.to_lowercase();
        let c = hypr::json("clients");
        let w = c
            .as_array()
            .into_iter()
            .flatten()
            .find(|w| {
                ["class", "title", "initialClass"]
                    .iter()
                    .any(|k| w[*k].as_str().unwrap_or("").to_lowercase().contains(&q))
            })
            .ok_or_else(|| format!("no window matches {m}; open: {}", windows()))?;
        let addr = w["address"].as_str().unwrap_or("");
        ok(dispatch(&format!(
            "hl.dsp.focus({{ window = {} }})",
            lua(&format!("address:{addr}"))
        )))?;
    }
    ok(dispatch(&match act {
        "focus" => return Ok("focused".into()),
        "close" => "hl.dsp.window.close()".into(),
        "fullscreen" => {
            "hl.dsp.window.fullscreen({ mode = \"fullscreen\", action = \"toggle\" })".into()
        }
        "float" => "hl.dsp.window.float({ action = \"toggle\" })".into(),
        "move" if !ws.is_empty() => {
            let t = if ws.parse::<i32>().is_ok() {
                ws.to_string()
            } else {
                format!("name:{ws}")
            };
            format!("hl.dsp.window.move({{ workspace = {} }})", lua(&t))
        }
        _ => return Err(format!("can't {act}")),
    }))
}

/// Desktop entries in XDG data dirs, best match on name, generic name, keywords, file name.
fn launch(app: &str) -> R {
    let q = app.to_lowercase();
    let home = std::env::var("HOME").unwrap_or_default();
    let dirs =
        std::env::var("XDG_DATA_DIRS").unwrap_or_else(|_| "/usr/local/share:/usr/share".into());
    let mut best: Option<(u8, String, String)> = None;
    for d in
        std::iter::once(format!("{home}/.local/share")).chain(dirs.split(':').map(String::from))
    {
        let Ok(rd) = std::fs::read_dir(format!("{d}/applications")) else {
            continue;
        };
        for e in rd.flatten() {
            let Ok(t) = std::fs::read_to_string(e.path()) else {
                continue;
            };
            let entry = t.split("\n[").next().unwrap_or("");
            let get = |k: &str| {
                entry
                    .lines()
                    .find_map(|l| l.strip_prefix(k)?.strip_prefix('='))
                    .unwrap_or("")
            };
            if get("NoDisplay") == "true" || get("Exec").is_empty() {
                continue;
            }
            let file = e.file_name().to_string_lossy().to_lowercase();
            let name = get("Name").to_lowercase();
            let score = if name == q {
                4
            } else if name.contains(&q) || file.contains(&q) {
                3
            } else if get("GenericName").to_lowercase().contains(&q) {
                2
            } else if get("Keywords")
                .to_lowercase()
                .split(';')
                .any(|k| !k.is_empty() && q.contains(k))
            {
                1
            } else {
                0
            };
            if score > best.as_ref().map_or(0, |b| b.0) {
                let exec: Vec<&str> = get("Exec")
                    .split(' ')
                    .filter(|w| !w.starts_with('%'))
                    .collect();
                best = Some((score, get("Name").to_string(), exec.join(" ")));
            }
        }
    }
    let (_, name, exec) = best.ok_or_else(|| format!("no app called {app}"))?;
    ok(dispatch(&format!("hl.dsp.exec_cmd({})", lua(&exec))))?;
    Ok(format!("opened {name}"))
}

fn volume(a: &Value) -> R {
    let dev = if a["device"] == "mic" {
        "@DEFAULT_AUDIO_SOURCE@"
    } else {
        "@DEFAULT_AUDIO_SINK@"
    };
    if let Some(m) = a["mute"].as_bool() {
        run("wpctl", &["set-mute", dev, if m { "1" } else { "0" }])?;
    }
    if let Some(l) = a["level"].as_f64() {
        run(
            "wpctl",
            &[
                "set-volume",
                "-l",
                "1.5",
                dev,
                &format!("{}%", l.clamp(0.0, 150.0).round()),
            ],
        )?;
    }
    if let Some(c) = a["change"].as_f64() {
        let s = format!("{}%{}", c.abs().round(), if c < 0.0 { "-" } else { "+" });
        run("wpctl", &["set-volume", "-l", "1.5", dev, &s])?;
    }
    // "Volume: 0.40 [MUTED]" -> "40% muted"
    let v = run("wpctl", &["get-volume", dev])?;
    let pct = v
        .split_whitespace()
        .nth(1)
        .and_then(|x| x.parse::<f64>().ok())
        .unwrap_or(0.0)
        * 100.0;
    Ok(format!(
        "{} at {pct:.0}%{}",
        a["device"].as_str().unwrap_or("output"),
        if v.contains("MUTED") { ", muted" } else { "" }
    ))
}

fn bluetooth(act: &str, name: &str) -> std::io::Result<R> {
    use aosblue::{bluez, dbus::Bus};
    let mut bus = Bus::system()?;
    let bt = bluez::Bt::load(&mut bus)?;
    let Some(ad) = bt.adapter.as_ref() else {
        return Ok(Err("no Bluetooth adapter".into()));
    };
    let wait = |bus: &mut Bus, s| -> std::io::Result<R> {
        let m = bus.wait(s)?;
        Ok(if m.error.is_empty() {
            Ok("done".into())
        } else {
            Err(m.error)
        })
    };
    Ok(match act {
        "on" | "off" => {
            let s = bluez::set(
                &mut bus,
                &ad.path,
                "org.bluez.Adapter1",
                "Powered",
                act == "on",
            )?;
            wait(&mut bus, s)?.map(|_| format!("Bluetooth {act}"))
        }
        "connect" | "disconnect" => {
            let q = name.to_lowercase();
            let Some(d) = bt
                .devs
                .iter()
                .find(|d| d.paired && d.label().to_lowercase().contains(&q))
            else {
                return Ok(Err(format!("no paired device called {name}")));
            };
            let m = if act == "connect" {
                "Connect"
            } else {
                "Disconnect"
            };
            let s = bus.call(bluez::BLUEZ, &d.path, "org.bluez.Device1", m, &[])?;
            wait(&mut bus, s)?.map(|_| format!("{}ed {}", act, d.label()))
        }
        _ => Ok(format!(
            "Bluetooth {}; {}",
            if ad.powered { "on" } else { "off" },
            bt.devs
                .iter()
                .filter(|d| d.paired)
                .map(|d| format!(
                    "{}{}",
                    d.label(),
                    if d.connected { " (connected)" } else { "" }
                ))
                .collect::<Vec<_>>()
                .join(", ")
        )),
    })
}

fn theme(act: &str, name: &str) -> R {
    let repo = std::path::Path::new(&std::env::var_os("HOME").unwrap_or_default())
        .join(".config/agent-os/repo");
    if hypr::gaming() && act != "list" {
        return Err("a game is running; theme changes wait until it ends".into());
    }
    match act {
        "light" | "dark" => {
            run(repo.join("scripts/daynight"), &[act]).map(|_| format!("{act} mode"))
        }
        "set" => run(repo.join("scripts/theme"), &[name]).map(|_| format!("theme {name}")),
        _ => {
            let rd = std::fs::read_dir(repo.join("themes")).map_err(|e| e.to_string())?;
            let mut v: Vec<String> = rd
                .flatten()
                .filter(|e| e.path().join("colors.toml").exists())
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect();
            v.sort();
            Ok(v.join(", "))
        }
    }
}

fn system() -> String {
    let rd = |p: &str| std::fs::read_to_string(p).unwrap_or_default();
    let load = rd("/proc/loadavg")
        .split_whitespace()
        .take(3)
        .collect::<Vec<_>>()
        .join(" ");
    let mem = rd("/proc/meminfo");
    let kb = |k: &str| {
        mem.lines()
            .find_map(|l| {
                l.strip_prefix(k)?
                    .split_whitespace()
                    .next()?
                    .parse::<f64>()
                    .ok()
            })
            .unwrap_or(0.0)
    };
    let (total, avail) = (kb("MemTotal:"), kb("MemAvailable:"));
    let top = run(
        "ps",
        &["-eo", "comm,%cpu,rss", "--sort=-%cpu", "--no-headers"],
    )
    .unwrap_or_default();
    let top: Vec<_> = top
        .lines()
        .take(5)
        .map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "))
        .collect();
    format!(
        "load {load}; memory {:.1} of {:.1} GB used; top: {}",
        (total - avail) / 1048576.0,
        total / 1048576.0,
        top.join(", ")
    )
}
