//! The host: this machine's own choices, `hosts/<name>/` in the repo. Its
//! `host.conf` lists the modules it opts into; `install.sh` applies them and
//! records the layers it applied in `~/.config/agent-os/layers`.

use std::fs;
use std::io;
use std::path::PathBuf;
use std::process::Command;

/// An optional feature, from `dotfiles/modules.txt`.
pub struct Module {
    pub name: String,
    pub about: String,
}

pub fn catalog() -> Vec<Module> {
    fs::read_to_string(crate::repo().join("dotfiles/modules.txt"))
        .unwrap_or_default()
        .lines()
        .filter(|l| !l.starts_with('#'))
        .filter_map(|l| {
            let (n, a) = l.trim().split_once(char::is_whitespace)?;
            Some(Module {
                name: n.into(),
                about: a.trim().into(),
            })
        })
        .collect()
}

/// The host picked at install (`AOS_HOST`), if any.
pub fn name() -> Option<String> {
    let h = fs::read_to_string(crate::aos().join("host")).ok()?;
    Some(h.trim().to_owned()).filter(|h| !h.is_empty())
}

pub fn dir(host: &str) -> PathBuf {
    crate::repo().join("hosts").join(host)
}

fn conf() -> Option<PathBuf> {
    Some(dir(&name()?).join("host.conf"))
}

/// The host to save to; one for this machine, named after it, if there is none yet.
pub fn ensure() -> io::Result<String> {
    if let Some(h) = name()
        && dir(&h).join("host.conf").is_file()
    {
        return Ok(h);
    }
    let raw = fs::read_to_string("/etc/hostname").unwrap_or_default();
    let mut h: String = raw
        .trim()
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    if h.trim_matches('-').is_empty() {
        h = "this-pc".into();
    }
    let d = dir(&h);
    fs::create_dir_all(&d)?;
    let c = d.join("host.conf");
    if !c.is_file() {
        // It starts with what the last install applied (the distro defaults, on a new machine).
        let on = modules();
        fs::write(
            &c,
            format!(
                "# This machine's modules. Settings writes this line; editing it by hand works too.\nMODULES=({})\n",
                on.join(" ")
            ),
        )?;
    }
    fs::write(crate::aos().join("host"), format!("{h}\n"))?;
    Ok(h)
}

/// The words of `MODULES=(...)` in a host.conf.
fn parse(conf: &str) -> Vec<String> {
    conf.lines()
        .find_map(|l| l.trim().strip_prefix("MODULES=("))
        .map(|l| l.split(')').next().unwrap_or_default())
        .map(|l| l.split_whitespace().map(Into::into).collect())
        .unwrap_or_default()
}

/// The modules the host opts into; without a host, what the last install applied
/// (the distro defaults).
pub fn modules() -> Vec<String> {
    conf()
        .and_then(|c| fs::read_to_string(c).ok())
        .map(|c| parse(&c))
        .unwrap_or_else(|| {
            let cat = catalog();
            let mut on = applied();
            on.retain(|m| cat.iter().any(|c| c.name == *m));
            on
        })
}

/// This machine's hardware layers and what was found, from
/// `scripts/hardware --about`, the detection `install.sh` uses.
pub fn hardware() -> Vec<(String, String)> {
    Command::new(crate::repo().join("scripts/hardware"))
        .arg("--about")
        .output()
        .map(|o| {
            String::from_utf8_lossy(&o.stdout)
                .lines()
                .filter_map(|l| l.split_once('\t'))
                .map(|(l, a)| (l.into(), a.into()))
                .collect()
        })
        .unwrap_or_default()
}

/// The modules the last full install applied.
pub fn applied() -> Vec<String> {
    let l = fs::read_to_string(crate::aos().join("layers")).unwrap_or_default();
    l.split_whitespace().map(Into::into).collect()
}

/// `conf` with module `m` turned on or off.
fn edit(conf: &str, m: &str, on: bool) -> String {
    let mut list = parse(conf);
    list.retain(|x| x != m);
    if on {
        list.push(m.into());
    }
    let line = format!("MODULES=({})", list.join(" "));
    let mut found = false;
    let mut out: Vec<String> = conf
        .lines()
        .map(|l| {
            if !found && l.trim().starts_with("MODULES=(") {
                found = true;
                line.clone()
            } else {
                l.into()
            }
        })
        .collect();
    if !found {
        out.push(line);
    }
    out.join("\n") + "\n"
}

/// Turn module `m` on or off for this host (applied by the next install).
pub fn set(m: &str, on: bool) -> io::Result<()> {
    let c = dir(&ensure()?).join("host.conf");
    let old = fs::read_to_string(&c).unwrap_or_default();
    fs::write(&c, edit(&old, m, on))
}

/// Run the installer in a terminal, where it can ask for sudo.
pub fn apply() -> io::Result<()> {
    let i = crate::sh(&crate::repo().join("install.sh").to_string_lossy());
    crate::exec(&format!("kitty --hold --title 'Agent OS install' -e {i}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modules_line() {
        let c = "# hi\nMODULES=(gaming music)  # note\nX=1\n";
        assert_eq!(parse(c), ["gaming", "music"]);
        assert_eq!(edit(c, "gaming", false), "# hi\nMODULES=(music)\nX=1\n");
        assert_eq!(edit("", "music", true), "MODULES=(music)\n");
        assert_eq!(edit("MODULES=()\n", "a", true), "MODULES=(a)\n");
    }
}
