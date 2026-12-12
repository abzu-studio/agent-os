// The settings tab: Agent OS Settings (aosset) in the companion app. Wire format:
// src/settings.rs (JSON in, text commands out). Sections on the left as on the
// desktop; the open one on the right. Joining a new secured network asks for its
// password on the desktop, never here. Served as the setup tab too (module welcome):
// the first-run setup, a few sections as numbered steps with Back, Next and Skip.
const CSS = `
.st{flex:1;min-height:0;display:flex;gap:28px;padding:4px 20px 20px}
.st .rl{display:flex;flex-direction:column;gap:3px;width:190px;flex:none}
.st .rl button{height:56px;padding:0 18px;text-align:left;font-size:17px;color:var(--dark_foreground)}
.st .rl button.on{background:color-mix(in srgb,var(--accent) 14%,transparent);box-shadow:inset 2px 0 var(--accent);color:var(--bright_foreground)}
.st .pg{flex:1;min-height:0;overflow-y:auto;padding-bottom:20px}
.st .pg,.st .pg *{touch-action:pan-y}
.st h2{font-size:24px;font-weight:600;color:var(--bright_foreground);margin:12px 0 8px}
.st h3{margin:22px 0 8px;font-size:14px;letter-spacing:.12em;text-transform:uppercase;color:var(--dark_foreground)}
.st .err{min-height:20px;margin:6px 0;color:var(--signal)}
.st .ch{display:flex;flex-wrap:wrap;gap:3px}
.st .ch button{height:48px;padding:0 20px;font-size:16px;color:var(--foreground)}
.st .on,.st .ch button.on{background:var(--accent);color:var(--background)}
.st .ls{display:grid;grid-template-columns:repeat(auto-fill,minmax(300px,1fr));gap:3px}
.st .r{display:flex;flex-direction:column;justify-content:center;gap:4px;min-height:68px;padding:10px 18px;text-align:left}
.st .r b{font-size:17px;font-weight:500;color:var(--bright_foreground);white-space:nowrap;overflow:hidden;text-overflow:ellipsis}
.st .r small{font-size:14px;color:var(--dark_foreground)}
.st .r.on b,.st .r.on small{color:var(--background)}
.st .sw{position:relative;min-height:76px;padding:14px 18px;text-align:left;font-size:17px;background:var(--bg)}
.st .sw b{font-weight:500;color:var(--fg)}
.st .sw i{position:absolute;left:0;right:0;bottom:0;height:5px;background:var(--ac)}
.st .sw.cur::after{content:'';position:absolute;top:16px;right:16px;width:10px;height:10px;background:var(--ac)}
.st .go{margin-top:12px;height:52px;padding:0 22px;font-size:16px}
.st .none{color:var(--dark_foreground);padding:16px 0}
.st .hw{font-size:16px;color:var(--foreground);padding:6px 0}
.st .rl em{font-style:normal;color:var(--dark_foreground);margin-right:12px}
.st .rl .past em{color:var(--accent)}
.st .rl h3{margin:6px 18px 14px;color:var(--accent)}
.st .ft{position:sticky;bottom:-20px;display:flex;gap:3px;margin-top:24px;padding:12px 0 20px;background:var(--background);box-shadow:0 -1px color-mix(in srgb,var(--dark_foreground) 30%,transparent)}
.st .ft button{height:52px;padding:0 24px;font-size:16px}
.st .ft .gl:first-child{margin-right:auto}
.st .sl h3{display:flex;justify-content:space-between}
.st .sl h3 span{color:var(--bright_foreground);letter-spacing:0;text-transform:none;font-size:16px}
.st .sk{position:relative;height:44px;touch-action:none}
.st .sk::before{content:"";position:absolute;inset:19px 0;background:var(--muted)}
.st .sk i{position:absolute;left:0;top:19px;height:6px;background:var(--grad)}
.st .sk u{top:16px;width:2px;height:12px;margin-left:-1px}
`
const SECS = ['Display', 'Sound', 'Network', 'Power', 'Theme', 'Accessibility', 'Session', 'Backups', 'Updates', 'Companion', 'Agent', 'Modules']
const STEPS = ['Network', 'Agent', 'Modules', 'Theme', 'Companion', 'Backups']
const ago = t => {
  const s = Date.now() / 1000 - t
  return !t ? 'never' : s < 90 ? 'just now' : s < 5400 ? `${s / 60 | 0} min ago` : s < 129600 ? `${s / 3600 | 0} h ago` : `${s / 86400 | 0} days ago`
}

export default (root, post, os) => {
  const setup = os?.tab == 'setup', list = setup ? STEPS : SECS, key = setup ? 'setup' : 'settings'
  const h = (tag, cls, parent, text) => {
    const e = document.createElement(tag)
    if (cls) e.className = cls
    if (text != null) e.textContent = text
    parent?.append(e)
    return e
  }
  const send = t => post(new TextEncoder().encode(t))
  root.replaceChildren(h('style', '', null, CSS))
  const st = h('div', 'st', root), nav = h('div', 'rl', st), pg = h('div', 'pg', st)
  let sec = list.includes(localStorage[key]) ? localStorage[key] : list[0], s
  const open = n => (sec = localStorage[key] = n, n == 'Network' && send('rescan'), paint())
  if (setup) h('h3', '', nav, 'Welcome')
  const tabs = list.map((n, i) => {
    const b = h('button', '', nav)
    if (setup) h('em', '', b, i + 1)
    b.append(n)
    b.onclick = () => open(n)
    return b
  })
  // One stop for the keyboard as on the desktop: Tab goes from the open section into its
  // page, the arrows move between sections.
  nav.onkeydown = e => {
    const d = { ArrowUp: -1, ArrowDown: 1 }[e.key], i = list.indexOf(sec) + d
    if (d && list[i]) (e.preventDefault(), open(list[i]), tabs[i].focus())
  }
  // A row of choices; the one in use filled.
  const chips = (parent, label, items, on, cmd) => {
    h('h3', '', parent, label)
    const row = h('div', 'ch', parent)
    items.forEach((t, i) => (h('button', 'gl' + (i == on ? ' on' : ''), row, t).onclick = () => send(cmd(i))))
  }
  // A Slider: segmented track, a hairline knob, thicker while held. Sends at most every 80 ms
  // while dragged (a monitor takes one message per 50 ms) and on release.
  let held = false
  const slider = (parent, label, f, text, cmd) => {
    const w = h('div', 'sl', parent), hd = h('h3', '', w, label), val = h('span', '', hd)
    const b = h('div', 'sk', w), fill = h('i', '', b), th = h('u', 'th', b)
    let last = 0, sent = -1
    const at = e => Math.min(1, Math.max(0, (e.clientX - b.getBoundingClientRect().left) / b.clientWidth))
    const set = x => (f = x, fill.style.width = th.style.left = x * 100 + '%', val.textContent = text(x))
    const go = (x, end) => {
      set(x)
      const c = cmd(x), now = performance.now()
      if (c != sent && (end || now - last > 80)) (send(c), sent = c, last = now)
    }
    b.onpointerdown = e => (b.setPointerCapture(e.pointerId), held = true, b.classList.add('held'), go(at(e)))
    b.onpointermove = e => held && go(at(e))
    b.onpointerup = e => held && (go(at(e), true), held = false, b.classList.remove('held'))
    b.onlostpointercapture = () => (held = false, b.classList.remove('held'))
    set(f)
  }
  const item = (ls, title, sub, on, cmd) => {
    const b = h('button', 'r gl' + (on ? ' on' : ''), ls)
    h('b', '', b, title)
    if (sub) h('small', '', b, sub)
    b.onclick = () => send(cmd)
  }
  const page = {
    Display(p) {
      const [mode, kelvin] = s.night, [lo, hi] = s.warm
      chips(p, 'Night light', s.nights, mode, i => `night ${i}`)
      // Warmer to the right, in steps of 100 K.
      const kv = x => Math.round((hi - x * (hi - lo)) / 100) * 100
      if (mode) slider(p, 'Warmth', (hi - kelvin) / (hi - lo), x => kv(x) + ' K', x => `warm ${kv(x)}`)
      if (!s.mons.length) h('p', 'none', p, 'Hyprland reports no monitors.')
      s.mons.forEach((m, k) => {
        h('h2', '', p, `${m.name}  ${m.about}`)
        const pc = x => Math.round(x * 100)
        if (m.bright == null) (h('h3', '', p, 'Brightness'), h('p', 'none', p, "Not reachable: turn on DDC/CI in the monitor's own menu."))
        else slider(p, 'Brightness', m.bright / 100, x => pc(x) + '%', x => `bright ${k} ${pc(x)}`)
        const ri = m.modes.findIndex(x => x[0] == m.res)
        chips(p, 'Resolution', m.modes.slice(0, 8).map(x => x[0].replace('x', ' × ')), ri, i => `res ${k} ${i}`)
        const rates = m.modes[ri]?.[1] || []
        chips(p, 'Refresh rate', rates.map(r => r + ' Hz'), rates.findIndex(r => Math.abs(r - m.hz) < .5), i => `rate ${k} ${i}`)
        chips(p, 'Scale', s.scales.map(x => x + 'x'), s.scales.findIndex(x => Math.abs(x - m.scale) < .01), i => `scale ${k} ${i}`)
        if (m.vrr[1]) chips(p, 'Adaptive sync', s.vrrs, m.vrr[0], i => `vrr ${k} ${i}`)
        if (m.hdr[1]) chips(p, 'HDR', ['On', 'Off'], m.hdr[0] ? 0 : 1, i => `hdr ${k} ${i ? 0 : 1}`)
      })
    },
    Sound(p) {
      if (!s.sound) return h('p', 'none', p, 'The sound server is not running.')
      ;[['Output', 3], ['Microphone', 0]].forEach(([label, slot], k) => {
        h('h3', '', p, label)
        const ls = h('div', 'ls', p), [names, on] = s.sound[k]
        names.forEach((n, i) => item(ls, n, '', i == on, `dev ${slot} ${i}`))
      })
      h('button', 'go gl', p, 'Open the mixer on the desktop').onclick = () => send('mixer')
    },
    Network(p) {
      const n = s.net
      if (n.wifi == null) return h('p', 'none', p, 'NetworkManager is not running.')
      if (n.wired) (h('h3', '', p, 'Wired'), item(h('div', 'ls', p), n.wired, 'Connected', true, 'rescan'))
      chips(p, 'Wi-Fi', ['On', 'Off'], n.wifi ? 0 : 1, i => `wifi ${i ? 0 : 1}`)
      if (!n.wifi) return
      h('h3', '', p, 'Networks')
      const ls = h('div', 'ls', p)
      if (!n.nets.length) h('p', 'none', ls, s.busy ? 'Searching…' : 'No networks nearby.')
      n.nets.slice(0, 16).forEach(([ssid, signal, secure, active, known], i) => {
        const how = active ? 'Connected · tap to disconnect' : known ? 'Saved · tap to connect' : secure ? 'Secured · join on the desktop' : 'Open · tap to connect'
        item(ls, ssid, `${how} · ${signal}%`, active, `net ${i}`)
      })
    },
    Theme(p) {
      const light = s.themes.some(t => t[0] == s.current && t[2])
      chips(p, 'Mode', ['Light', 'Dark'], light ? 0 : 1, i => `mode ${i ? 0 : 1}`)
      chips(p, 'Light by day, dark by night', ['On', 'Off'], s.auto ? 0 : 1, i => `auto ${i ? 0 : 1}`)
      chips(p, 'Wallpaper', ['Depth', 'Keybinds'], s.wall ? 1 : 0, i => `wall ${i}`)
      h('h3', '', p, 'Themes')
      const ls = h('div', 'ls', p)
      s.themes.forEach(([name, title, , bg, fg, ac], i) => {
        const b = h('button', 'sw' + (name == s.current ? ' cur' : ''), ls)
        b.style.cssText = `--bg:${bg};--fg:${fg};--ac:${ac}`
        h('b', '', b, title)
        h('i', '', b)
        b.onclick = () => send(`theme ${i}`)
      })
    },
    Power(p) {
      const [ready, prof, sleep, game, gaming] = s.power
      if (!ready) return h('p', 'none', p, 'Turn on the power module in Modules, then install it.')
      chips(p, 'Power profile', s.profiles, prof, i => `profile ${i}`)
      h('p', 'none', p, ['Quieter and cooler: the fans and the CPU hold back.', "Fast when you work, efficient when you don't.", 'Highest clocks and power limits, louder fans.'][prof] +
        (game ? ' A game is running: Performance until it exits.' : gaming ? ' Games always run at Performance.' : ''))
      chips(p, 'Sleep when idle', s.sleeps, sleep, i => `sleep ${i}`)
      h('p', 'none', p, 'Never while a video plays, a game runs or a window is fullscreen.')
      h('button', 'go gl', p, 'Sleep now').onclick = () => send('suspend')
    },
    Accessibility(p) {
      const [ready, text, ...on] = s.a11y
      if (!ready) return h('p', 'none', p, 'Turn on the a11y module in Modules, then install it.')
      chips(p, 'Text size', s.texts, text, i => `text ${i}`)
      h('p', 'none', p, 'On the desktop and here. Super+= and Super+- step it there.')
      ;[['contrast', 'High contrast', 'Black and white surfaces; every colour at 7:1 or more.'],
        ['still', 'Reduce motion', 'No sliding, springing or moving traces, here and on the desktop.'],
        ['safe', 'Colour-blind safe colours', 'Blue-green for good, vermillion for bad, apart for every eye.'],
        ['reader', 'Screen reader', 'Orca reads the desktop\'s apps aloud. Super+Alt+S there turns it on or off.']].forEach(([k, label, about], i) => {
        chips(p, label, ['On', 'Off'], on[i] ? 0 : 1, j => `a11y ${k} ${j ? 0 : 1}`)
        h('p', 'none', p, about)
      })
    },
    Session(p) {
      const [on, n] = s.session
      chips(p, 'Reopen apps at login', ['On', 'Off'], on ? 0 : 1, i => `session ${i ? 0 : 1}`)
      h('p', 'none', p, !on ? 'Each login starts with an empty desktop.' : n ? `${n} app${n > 1 ? 's come' : ' comes'} back on ${n > 1 ? 'their workspaces' : 'its workspace'} at the next login.` : 'Apps open when you log out come back on their workspaces.')
      chips(p, 'Live cards', ['On', 'Off'], s.cards ? 0 : 1, i => `cards ${i ? 0 : 1}`)
      h('p', 'none', p, s.cards ? 'Players and agents show as cards on the desktop. Super+Shift+N hides them.' : 'Hidden on the desktop: they stay in the bar and the notification center. Permission requests still show.')
    },
    Backups(p) {
      const [ready, set, last, state, why] = s.backup, b = s.mods.findIndex(m => m[0] == 'backup')
      if (setup && !s.mods[b]?.[2]) {
        h('p', 'none', p, 'Encrypted daily backups to a drive, a server or the cloud.')
        return b >= 0 && (h('button', 'go gl on', p, 'Turn on').onclick = () => send(`module ${b}`))
      }
      if (setup && !ready) return h('p', 'none', p, 'On: it installs when you finish. Choose where backups go in Settings then.')
      if (!ready) return h('p', 'none', p, 'Turn on the backup module in Modules, then install it.')
      if (!set) {
        h('p', 'none', p, 'Choose where backups go: a drive, a server or the cloud. You set it on the desktop, so the password is never typed here.')
        return (h('button', 'go gl on', p, 'Set up on the desktop').onclick = () => send('backup setup'))
      }
      h('h3', '', p, state == 'run' ? 'Backing up now…' : `Last backup: ${ago(last)}`)
      if (state == 'fail') h('p', 'err', p, `The last try failed: ${why}`)
      h('p', 'none', p, 'Daily and encrypted: your files, keys and saved networks. Games, caches and downloads that come back are skipped. After a reinstall: scripts/backup restore')
      h('button', 'go gl on', p, 'Back up now').onclick = () => send('backup')
      h('button', 'go gl', p, 'Change destination on the desktop').onclick = () => send('backup setup')
    },
    Companion(p) {
      h('h3', '', p, 'Pair another phone, tablet or laptop')
      h('p', 'none', p, `Open ${s.pair} on it, then type the code the desktop shows.`)
      h('h3', '', p, 'Paired devices')
      const ls = h('div', 'ls', p)
      if (!s.devices.length) h('p', 'none', p, 'None yet.')
      // A tap arms Forget, a second one within 3 s does it. This device is among them:
      // forgetting it closes this app until it pairs again.
      s.devices.forEach(([name, when, id]) => {
        const b = h('button', 'r gl', ls), sub = `Paired ${ago(when)}`
        h('b', '', b, name)
        const l = h('small', '', b, sub)
        b.onclick = () => b.armed ? send(`forget ${id}`) : (b.armed = 1, l.textContent = 'Tap again to forget', setTimeout(() => (b.armed = 0, l.textContent = sub), 3000))
      })
    },
    Updates(p) {
      const [ready, line, state, release, os, pkgs, undo, signed] = s.update
      if (!ready) return h('p', 'none', p, 'Turn on the updates module in Modules, then install it.')
      h('h3', '', p, line).style.cssText = 'letter-spacing:0;text-transform:none;font-size:17px;color:var(--bright_foreground)'
      const busy = state == 'check' || state == 'run'
      if (state == 'reboot') h('button', 'go gl on', p, 'Restart now').onclick = () => confirm('Restart the computer now?') && send('restart')
      if (state == 'avail') h('button', 'go gl on', p, 'Update on the desktop').onclick = () => send('update run')
      if (!busy) h('button', 'go gl', p, 'Check now').onclick = () => send('update check')
      if (undo && !busy) h('button', 'go gl', p, 'Roll back on the desktop').onclick = () => send('update rollback')
      if (state == 'avail') {
        if (release) {
          h('h3', '', p, `Agent OS ${release}, ${signed ? 'signed' : 'not signed'}`)
          os.forEach(c => h('p', 'none', p, c).style.padding = '2px 0')
        }
        if (pkgs.length) {
          h('h3', '', p, `Packages (${pkgs.length})`)
          const ls = h('div', 'ls', p)
          pkgs.forEach(([n, a, b]) => {
            const r = h('div', 'r', ls)
            h('b', '', r, n)
            h('small', '', r, `${a} → ${b}`)
          })
        }
      }
      h('p', 'none', p, "A snapshot comes first. The update runs on the desktop, where it can ask for your password. If the desktop doesn't start after it, the third restart puts the earlier versions back by itself.")
    },
    Agent(p) {
      if (setup) {
        // An agent module, or none; it installs when the setup finishes.
        const ls = h('div', 'ls', p)
        s.picks.forEach(([label, about], i) => item(ls, label, about, i == s.picked, `pick ${i}`))
        item(ls, 'None', 'No AI agent for now', s.picked < 0, 'pick -1')
        return h('p', 'none', p, 'It installs when you finish. Super+A opens it on the desktop.')
      }
      if (!s.agents.length) return h('p', 'none', p, 'No AI agent is installed. Turn one on in Modules (claude, codex, gemini), then install it.')
      const ls = h('div', 'ls', p)
      s.agents.forEach(([label, cmd, on], i) => item(ls, label, cmd, on, `agent ${i}`))
      h('p', 'none', p, 'Super+A, the bar, the palette and Super+Print open the one in use. Add any other agent in ~/.config/agent-os/agents.txt.')
    },
    Modules(p) {
      // What this machine was detected with: installed for it, nothing to pick.
      h('h3', '', p, 'This machine')
      s.hw.forEach(a => h('p', 'hw', p, a))
      h('h3', '', p, 'Optional')
      const ls = h('div', 'ls', p)
      // The setup asks for the agent a step earlier, and is itself running.
      s.mods.forEach(([name, about, on], i) => (!setup || name != 'welcome' && !s.picks.some(p => p[2] == name)) && item(ls, name, about, on, `module ${i}`))
      if (s.pending) {
        h('p', 'err', p, 'Changes take effect when the installer runs.')
        h('button', 'go gl on', p, 'Install now on the desktop').onclick = () => send('install')
      }
    },
  }
  const paint = () => {
    const at = list.indexOf(sec)
    tabs.forEach((b, i) => (b.classList.toggle('on', i == at), b.classList.toggle('past', i < at), b.tabIndex = i == at ? 0 : -1))
    // Not under a held slider: the next change repaints.
    if (!s || held) return
    const top = pg.scrollTop
    pg.replaceChildren()
    if (setup && !s.setup) return h('h2', '', pg, 'Setup is finished. Change anything later in Settings.')
    if (setup) h('h3', '', pg, `Step ${at + 1} of ${list.length}`)
    h('h2', '', pg, sec)
    h('p', 'err', pg, s.err)
    page[sec](pg)
    if (setup) {
      const ft = h('div', 'ft', pg), last = at == list.length - 1
      h('button', 'gl', ft, 'Skip setup').onclick = () => send('finish 0')
      if (at) h('button', 'gl', ft, 'Back').onclick = () => open(list[at - 1])
      h('button', 'gl on', ft, last ? 'Finish' : 'Next').onclick = () => last ? send('finish 1') : open(list[at + 1])
    }
    pg.scrollTop = top
  }
  paint()
  // An accessibility change restyles the whole app, not just this page.
  let look
  return data => {
    s = JSON.parse(new TextDecoder().decode(data))
    const l = String(s.a11y)
    if (look != null && l != look) os?.sync()
    look = l
    paint()
  }
}
