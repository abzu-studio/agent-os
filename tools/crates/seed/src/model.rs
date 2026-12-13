//! What the installer knows and asks: the machine, the choices, and the
//! install itself (`scripts/install-os`, run as a child; its "@percent what"
//! lines are the progress).

use std::fs;
use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};

/// The repo on the installer image: what it installs, and the engine.
pub const REPO: &str = "/usr/share/agent-os";
pub const LOG: &str = "/tmp/agent-os-install.log";
/// Smallest disk the engine accepts (bytes).
pub const MIN_DISK: u64 = 30_000_000_000;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Screen {
    Welcome,
    Network,
    Region,
    Disk,
    Account,
    Modules,
    Review,
    Installing,
    Done,
}

/// The steps shown in the progress marks, in order.
pub const STEPS: [Screen; 7] = [
    Screen::Welcome,
    Screen::Network,
    Screen::Region,
    Screen::Disk,
    Screen::Account,
    Screen::Modules,
    Screen::Review,
];

pub struct Disk {
    pub dev: String,
    pub size: u64,
    pub model: String,
    /// NVMe, SATA, USB...
    pub kind: String,
    /// What is on it now, e.g. "Windows (ntfs) 412 GB, ext4 30 GB".
    pub holds: String,
}

/// One entry of a pick list: the value written to the config and what is shown.
#[derive(Clone)]
pub struct Item {
    pub id: String,
    pub label: String,
}

pub struct Module {
    pub name: String,
    pub about: String,
    pub on: bool,
}

/// Lines of the machine summary on the welcome screen: (what, value).
pub type Facts = Vec<(String, String)>;

#[derive(Clone, PartialEq)]
pub enum Run {
    Idle,
    /// Percent and the step it is on.
    Going(u8, String),
    Done,
    Failed(String),
}

pub struct Model {
    pub facts: Facts,
    pub efi: bool,
    pub disks: Vec<Disk>,
    pub disk: Option<usize>,
    pub locales: Vec<Item>,
    pub layouts: Vec<Item>,
    pub zones: Vec<Item>,
    /// Chosen index into locales, layouts, zones.
    pub pick: [usize; 3],
    pub user: String,
    pub host: String,
    /// The host name follows the user name until it is edited.
    pub host_auto: bool,
    pub pass: String,
    pub pass2: String,
    pub modules: Vec<Module>,
    pub snapshots: bool,
    pub run: Run,
    rx: Option<Receiver<String>>,
    child: Option<Child>,
}

fn read(p: &str) -> String {
    fs::read_to_string(p).unwrap_or_default()
}

/// "512 GB", "1.0 TB" (decimal, as disks are sold).
pub fn size(b: u64) -> String {
    let g = b as f64 / 1e9;
    if g >= 1000.0 {
        format!("{:.1} TB", g / 1000.0)
    } else {
        format!("{g:.0} GB")
    }
}

impl Model {
    pub fn load() -> Self {
        let locales = locales();
        let layouts = layouts();
        let zones = zones();
        let find = |l: &[Item], id: &str| l.iter().position(|i| i.id == id).unwrap_or(0);
        let mut m = Model {
            facts: facts(),
            efi: fs::metadata("/sys/firmware/efi").is_ok(),
            disks: disks(),
            disk: None,
            pick: [
                find(&locales, "en_US.UTF-8"),
                find(&layouts, "us"),
                find(&zones, "UTC"),
            ],
            locales,
            layouts,
            zones,
            user: String::new(),
            host: "agent-os".into(),
            host_auto: true,
            pass: String::new(),
            pass2: String::new(),
            modules: modules(),
            snapshots: true,
            run: Run::Idle,
            rx: None,
            child: None,
        };
        m.snapshots = m.efi;
        let ok: Vec<usize> = (0..m.disks.len()).filter(|&i| m.disk_ok(i)).collect();
        if ok.len() == 1 {
            m.disk = Some(ok[0]);
        }
        m
    }

    /// Made-up answers for `--preview`.
    pub fn sample() -> Self {
        let it = |id: &str, label: &str| Item {
            id: id.into(),
            label: label.into(),
        };
        let zones = [
            "America/Chicago",
            "America/Los_Angeles",
            "America/Mexico_City",
            "America/New_York",
            "America/Puerto_Rico",
            "America/Sao_Paulo",
            "America/Toronto",
            "America/Vancouver",
            "Europe/Berlin",
            "UTC",
        ];
        Model {
            facts: vec![
                ("Processor".into(), "AMD Ryzen 7 7840U w/ Radeon 780M Graphics".into()),
                ("Graphics".into(), "AMD: Mesa and Vulkan (RADV)".into()),
                ("Form".into(), "Laptop: battery, touchpad and lid".into()),
                ("Memory".into(), "32 GB".into()),
                ("Firmware".into(), "UEFI: snapshots and boot rollback available".into()),
            ],
            efi: true,
            disks: vec![
                Disk { dev: "/dev/nvme0n1".into(), size: 1_024_209_543_168, model: "Samsung SSD 990 PRO 1TB".into(), kind: "NVMe SSD".into(), holds: "Windows 1.0 TB".into() },
                Disk { dev: "/dev/sda".into(), size: 2_000_398_934_016, model: "WD Blue SA510".into(), kind: "SATA".into(), holds: "ext4 2.0 TB".into() },
                Disk { dev: "/dev/sdb".into(), size: 16_008_609_792, model: "SanDisk Ultra".into(), kind: "USB".into(), holds: "Empty".into() },
            ],
            disk: Some(0),
            locales: vec![it("en_US.UTF-8", "English (US)")],
            layouts: vec![it("us", "English (US)")],
            zones: zones.iter().map(|z| it(z, &z.replace('_', " ").replace('/', " / "))).collect(),
            pick: [0, 0, 3],
            user: "ada".into(),
            host: "ada-agent-os".into(),
            host_auto: true,
            pass: "correct-horse".into(),
            pass2: "correct-hors".into(),
            modules: [
                ("gaming", "Steam, low-latency game rules, NTSYNC, performance CPU preference, Epic Games Launcher", true),
                ("1password", "1Password app, CLI and SSH agent for ssh and git", false),
                ("tune", "YouTube Music without a browser (Super+Y, companion tab)", true),
                ("nopasswd", "sudo without a password, for unattended agents; understand the risk first", false),
                ("backup", "Encrypted daily backups (restic) of your files and keys, to a drive or the cloud", false),
            ]
            .iter()
            .map(|m| Module { name: m.0.into(), about: m.1.into(), on: m.2 })
            .collect(),
            snapshots: true,
            run: Run::Idle,
            rx: None,
            child: None,
        }
    }

    pub fn disk_ok(&self, i: usize) -> bool {
        self.disks.get(i).is_some_and(|d| d.size >= MIN_DISK)
    }

    /// Set the user name; the host name follows it until edited.
    pub fn set_user(&mut self, u: String) {
        self.user = u;
        if self.host_auto {
            self.host = if self.user.is_empty() {
                "agent-os".into()
            } else {
                format!("{}-agent-os", self.user)
            };
        }
    }

    /// What keeps the account screen from going on, if anything.
    pub fn account_problem(&self) -> Option<&'static str> {
        let u = &self.user;
        if u.is_empty() {
            Some("Pick a user name")
        } else if !u.starts_with(|c: char| c.is_ascii_lowercase() || c == '_')
            || !u
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
            || u.len() > 32
            || u == "root"
        {
            Some("User name: lowercase letters, digits, - and _, starting with a letter")
        } else if self.host.is_empty()
            || self.host.len() > 63
            || self.host.starts_with('-')
            || self.host.ends_with('-')
            || !self
                .host
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        {
            Some("Computer name: lowercase letters, digits and -")
        } else if self.pass.chars().count() < 6 {
            Some("Password: at least 6 characters")
        } else if self.pass != self.pass2 {
            Some("The passwords don't match")
        } else {
            None
        }
    }

    /// 0 to 4: how hard the password is to guess, roughly (length and variety).
    pub fn strength(&self) -> u8 {
        let p = &self.pass;
        let kinds = [
            p.chars().any(|c| c.is_ascii_lowercase()),
            p.chars().any(|c| c.is_ascii_uppercase()),
            p.chars().any(|c| c.is_ascii_digit()),
            p.chars().any(|c| !c.is_ascii_alphanumeric()),
        ]
        .iter()
        .filter(|&&k| k)
        .count();
        let n = p.chars().count();
        match (n, kinds) {
            (0, _) => 0,
            (..8, _) => 1,
            (8..12, ..3) => 2,
            (8..12, _) | (12.., ..3) => 3,
            _ => 4,
        }
    }

    /// The config for scripts/install-os. The password goes as a SHA-512
    /// crypt hash (openssl), never in plain text on disk.
    fn config(&self) -> Result<String, String> {
        let d = self.disk.and_then(|i| self.disks.get(i)).ok_or("no disk")?;
        let mut o = Command::new("openssl")
            .args(["passwd", "-6", "-stdin"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|e| format!("openssl: {e}"))?;
        if let Some(mut i) = o.stdin.take() {
            use std::io::Write;
            i.write_all(self.pass.as_bytes())
                .map_err(|e| e.to_string())?;
        }
        let out = o.wait_with_output().map_err(|e| e.to_string())?;
        let hash = String::from_utf8_lossy(&out.stdout).trim().to_owned();
        if !hash.starts_with("$6$") {
            return Err("could not hash the password".into());
        }
        let on: Vec<&str> = self
            .modules
            .iter()
            .filter(|m| m.on)
            .map(|m| m.name.as_str())
            .collect();
        Ok(format!(
            "disk={}\nuser={}\npassword={hash}\nhostname={}\ntimezone={}\nlocale={}\nkeyboard={}\nmodules={}\nsnapshots={}\n",
            d.dev,
            self.user,
            self.host,
            self.zones[self.pick[2]].id,
            self.locales[self.pick[0]].id,
            self.layouts[self.pick[1]].id,
            on.join(" "),
            if self.snapshots { "yes" } else { "no" },
        ))
    }

    /// Start the install.
    pub fn start(&mut self) {
        let r = (|| {
            let conf = "/run/agent-os-install.conf";
            {
                use std::os::unix::fs::OpenOptionsExt;
                let mut f = fs::OpenOptions::new()
                    .write(true)
                    .create(true)
                    .truncate(true)
                    .mode(0o600)
                    .open(conf)
                    .map_err(|e| e.to_string())?;
                std::io::Write::write_all(&mut f, self.config()?.as_bytes())
                    .map_err(|e| e.to_string())?;
            }
            let mut c = Command::new(format!("{REPO}/scripts/install-os"))
                .arg(conf)
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .map_err(|e| e.to_string())?;
            // Both streams to one channel: "@n what" lines are progress, the
            // last other line is the error if it fails.
            let (tx, rx) = channel();
            for s in [
                c.stdout
                    .take()
                    .map(|s| Box::new(s) as Box<dyn std::io::Read + Send>),
                c.stderr
                    .take()
                    .map(|s| Box::new(s) as Box<dyn std::io::Read + Send>),
            ]
            .into_iter()
            .flatten()
            {
                let tx = tx.clone();
                std::thread::spawn(move || {
                    for l in BufReader::new(s).lines().map_while(Result::ok) {
                        if tx.send(l).is_err() {
                            break;
                        }
                    }
                });
            }
            self.rx = Some(rx);
            self.child = Some(c);
            Ok::<(), String>(())
        })();
        self.run = match r {
            Ok(()) => Run::Going(0, "Starting".into()),
            Err(e) => Run::Failed(e),
        };
    }

    /// Read what the install said since last time. True if anything changed.
    pub fn pump(&mut self) -> bool {
        let Some(rx) = &self.rx else {
            return false;
        };
        let mut changed = false;
        let mut err = None;
        while let Ok(l) = rx.try_recv() {
            changed = true;
            if let Some((p, what)) = l.strip_prefix('@').and_then(|l| l.split_once(' ')) {
                self.run = Run::Going(p.parse().unwrap_or(0), what.into());
            } else if !l.trim().is_empty() {
                // lib.sh's die: " err  <message>"
                err = Some(l.trim().trim_start_matches("err").trim().to_owned());
            }
        }
        if let Some(c) = &mut self.child
            && let Ok(Some(st)) = c.try_wait()
        {
            // Let the reader threads hand over the last lines first.
            std::thread::sleep(std::time::Duration::from_millis(50));
            while let Ok(l) = rx.try_recv() {
                if !l.starts_with('@') && !l.trim().is_empty() {
                    err = Some(l.trim().trim_start_matches("err").trim().to_owned());
                }
            }
            self.run = if st.success() {
                Run::Done
            } else {
                Run::Failed(err.take().unwrap_or_else(|| "The install stopped".into()))
            };
            self.child = None;
            self.rx = None;
            changed = true;
        }
        changed
    }

    /// The last lines of the install log, for "details".
    pub fn log_tail(n: usize) -> Vec<String> {
        let s = read(LOG);
        let l: Vec<&str> = s.lines().filter(|l| !l.trim().is_empty()).collect();
        l[l.len().saturating_sub(n)..]
            .iter()
            .map(|l| l.chars().filter(|c| !c.is_control()).collect())
            .collect()
    }
}

/// CPU, graphics (the hardware layers install.sh will use), memory, firmware.
fn facts() -> Facts {
    let mut f = Facts::new();
    let cpu = read("/proc/cpuinfo")
        .lines()
        .find_map(|l| l.strip_prefix("model name"))
        .map(|l| {
            l.trim_start_matches([' ', '\t', ':'])
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
        })
        .unwrap_or_default();
    if !cpu.is_empty() {
        f.push(("Processor".into(), cpu));
    }
    // What scripts/hardware found: the same answer install.sh acts on, in its
    // own words, so the installer never keeps a second list of drivers.
    let about = Command::new(format!("{REPO}/scripts/hardware"))
        .arg("--about")
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default();
    let mut gpu = false;
    for (layer, what) in about.lines().filter_map(|l| l.split_once('\t')) {
        let label = match layer.split('-').next() {
            Some("gpu") => {
                gpu = true;
                "Graphics"
            }
            Some("cpu") => "Processor",
            _ => "Hardware",
        };
        f.push((label.into(), what.into()));
    }
    if !gpu {
        f.push(("Graphics".into(), "Generic display driver".into()));
    }
    let kb = read("/proc/meminfo")
        .lines()
        .find_map(|l| l.strip_prefix("MemTotal:"))
        .and_then(|l| l.split_whitespace().next()?.parse::<u64>().ok())
        .unwrap_or(0);
    f.push((
        "Memory".into(),
        format!("{:.0} GB", kb as f64 / 1024.0 / 1024.0),
    ));
    let efi = fs::metadata("/sys/firmware/efi").is_ok();
    f.push((
        "Firmware".into(),
        if efi {
            "UEFI: snapshots and boot rollback available".into()
        } else {
            "BIOS (legacy): no boot rollback".into()
        },
    ));
    f
}

/// Disks the system could go on: whole, writable, not the installer's own.
fn disks() -> Vec<Disk> {
    let live = Command::new("sh")
        .args([
            "-c",
            "lsblk -no PKNAME \"$(findmnt -no SOURCE /run/archiso/bootmnt)\"",
        ])
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
        .unwrap_or_default();
    let out = Command::new("lsblk")
        .args([
            "-bPpo",
            "NAME,TYPE,SIZE,RO,RM,TRAN,MODEL,PKNAME,FSTYPE,LABEL",
        ])
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default();
    // KEY="value" pairs per line.
    let rows: Vec<Vec<(String, String)>> = out
        .lines()
        .map(|l| {
            l.split("\" ")
                .filter_map(|kv| {
                    let (k, v) = kv.split_once("=\"")?;
                    Some((k.trim().to_owned(), v.trim_end_matches('"').to_owned()))
                })
                .collect()
        })
        .collect();
    let get = |r: &[(String, String)], k: &str| {
        r.iter()
            .find(|x| x.0 == k)
            .map(|x| x.1.clone())
            .unwrap_or_default()
    };
    let mut v = Vec::new();
    for r in &rows {
        let dev = get(r, "NAME");
        if get(r, "TYPE") != "disk"
            || get(r, "RO") == "1"
            || (!live.is_empty() && dev.ends_with(&format!("/{live}")))
            || dev.starts_with("/dev/zram")
        {
            continue;
        }
        let parts: Vec<String> = rows
            .iter()
            .filter(|p| get(p, "PKNAME") == dev && get(p, "TYPE") == "part")
            .filter_map(|p| {
                let fs = get(p, "FSTYPE");
                let sz: u64 = get(p, "SIZE").parse().unwrap_or(0);
                (sz > 2_000_000_000).then(|| {
                    let label = get(p, "LABEL");
                    let what = match fs.as_str() {
                        "ntfs" => "Windows".to_owned(),
                        "" => "unformatted".to_owned(),
                        _ if !label.is_empty() => label,
                        f => f.to_owned(),
                    };
                    format!("{what} {}", size(sz))
                })
            })
            .collect();
        let tran = get(r, "TRAN");
        v.push(Disk {
            kind: match tran.as_str() {
                "nvme" => "NVMe SSD".into(),
                "sata" | "ata" => "SATA".into(),
                "usb" => "USB".into(),
                "" if dev.contains("/vd") => "Virtual disk".into(),
                t => t.to_uppercase(),
            },
            model: get(r, "MODEL").trim().to_owned(),
            size: get(r, "SIZE").parse().unwrap_or(0),
            holds: if parts.is_empty() {
                "Empty".into()
            } else {
                parts.join(" · ")
            },
            dev,
        });
    }
    v
}

/// UTF-8 locales from glibc's list, with the language's name where known.
fn locales() -> Vec<Item> {
    let mut v: Vec<Item> = read("/usr/share/i18n/SUPPORTED")
        .lines()
        .filter_map(|l| {
            let (id, cs) = l.split_once(' ')?;
            (cs == "UTF-8" && id.ends_with(".UTF-8")).then(|| Item {
                label: locale_name(id),
                id: id.into(),
            })
        })
        .collect();
    if v.is_empty() {
        v.push(Item {
            id: "en_US.UTF-8".into(),
            label: locale_name("en_US.UTF-8"),
        });
    }
    v.sort_by(|a, b| a.label.cmp(&b.label));
    v
}

fn locale_name(id: &str) -> String {
    const LANG: [(&str, &str); 24] = [
        ("en", "English"),
        ("es", "Español"),
        ("fr", "Français"),
        ("de", "Deutsch"),
        ("it", "Italiano"),
        ("pt", "Português"),
        ("nl", "Nederlands"),
        ("sv", "Svenska"),
        ("da", "Dansk"),
        ("nb", "Norsk bokmål"),
        ("fi", "Suomi"),
        ("pl", "Polski"),
        ("cs", "Čeština"),
        ("tr", "Türkçe"),
        ("ru", "Русский"),
        ("uk", "Українська"),
        ("el", "Ελληνικά"),
        ("ja", "日本語"),
        ("ko", "한국어"),
        ("zh", "中文"),
        ("ar", "العربية"),
        ("he", "עברית"),
        ("hi", "हिन्दी"),
        ("ca", "Català"),
    ];
    let base = id.trim_end_matches(".UTF-8");
    let (lang, region) = base.split_once('_').unwrap_or((base, ""));
    let name = LANG.iter().find(|l| l.0 == lang).map_or(lang, |l| l.1);
    if region.is_empty() {
        name.to_owned()
    } else {
        format!("{name} ({region})")
    }
}

/// XKB layouts with their names (xkeyboard-config's list).
fn layouts() -> Vec<Item> {
    let s = read("/usr/share/X11/xkb/rules/base.lst");
    let mut v: Vec<Item> = s
        .split("! layout")
        .nth(1)
        .unwrap_or_default()
        .lines()
        .skip(1)
        .take_while(|l| !l.starts_with('!'))
        .filter_map(|l| {
            let l = l.trim();
            let (id, name) = l.split_once(char::is_whitespace)?;
            Some(Item {
                id: id.into(),
                label: name.trim().into(),
            })
        })
        .collect();
    if v.is_empty() {
        v.push(Item {
            id: "us".into(),
            label: "English (US)".into(),
        });
    }
    v.sort_by(|a, b| a.label.cmp(&b.label));
    v
}

/// Time zones as Region/City (tzdata's zone1970.tab), plus UTC.
fn zones() -> Vec<Item> {
    let mut v: Vec<Item> = read("/usr/share/zoneinfo/zone1970.tab")
        .lines()
        .filter(|l| !l.starts_with('#'))
        .filter_map(|l| l.split('\t').nth(2))
        .map(|z| Item {
            id: z.into(),
            label: z.replace('_', " ").replace('/', " / "),
        })
        .collect();
    v.push(Item {
        id: "UTC".into(),
        label: "UTC".into(),
    });
    v.sort_by(|a, b| a.label.cmp(&b.label));
    v.dedup_by(|a, b| a.id == b.id);
    v
}

/// The optional modules (dotfiles/modules.txt), all off to start.
fn modules() -> Vec<Module> {
    read(&format!("{REPO}/dotfiles/modules.txt"))
        .lines()
        .filter(|l| !l.starts_with('#'))
        .filter_map(|l| {
            let (n, a) = l.trim().split_once(char::is_whitespace)?;
            Some(Module {
                name: n.into(),
                about: a.trim().into(),
                on: false,
            })
        })
        .collect()
}

/// Entries of `l` matching every word of `q` (case-insensitive), as indices.
pub fn filter(l: &[Item], q: &str) -> Vec<usize> {
    let q = q.to_lowercase();
    let words: Vec<&str> = q.split_whitespace().collect();
    (0..l.len())
        .filter(|&i| {
            let s = format!("{} {}", l[i].label, l[i].id).to_lowercase();
            words.iter().all(|w| s.contains(w))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        assert_eq!(locale_name("de_DE.UTF-8"), "Deutsch (DE)");
        assert_eq!(size(512_110_190_592), "512 GB");
        assert_eq!(size(2_000_398_934_016), "2.0 TB");
    }

    #[test]
    fn search() {
        let l = vec![
            Item {
                id: "Europe/Berlin".into(),
                label: "Europe / Berlin".into(),
            },
            Item {
                id: "America/New_York".into(),
                label: "America / New York".into(),
            },
        ];
        assert_eq!(filter(&l, "new york"), [1]);
        assert_eq!(filter(&l, ""), [0, 1]);
    }
}
