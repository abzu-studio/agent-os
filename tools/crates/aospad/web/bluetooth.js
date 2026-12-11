// The Bluetooth tab: aosblue in the companion app. Wire format: src/blue.rs (JSON in,
// text commands out). The power switch and Scan on top; your devices, then
// the ones nearby. Tap a device to connect or disconnect (new ones pair
// first); hold it to forget it.
const CSS = `
.bt{flex:1;min-height:0;display:flex;flex-direction:column;padding:4px 20px 20px}
.bt header{display:flex;align-items:center;gap:3px;height:60px;flex:none}
.bt header h2{margin-right:auto;font-size:24px;font-weight:600;color:var(--bright_foreground)}
.bt header button{height:48px;padding:0 22px;font-size:16px;color:var(--bright_foreground)}
.bt header button.on{background:var(--accent);color:var(--background)}
.bt .err{min-height:22px;color:var(--red)}
.bt .ls{flex:1;min-height:0;overflow-y:auto;display:grid;grid-template-columns:repeat(auto-fill,minmax(300px,1fr));align-content:start;gap:3px}
.bt .ls,.bt .ls *{touch-action:pan-y}
.bt h3{grid-column:1/-1;margin:16px 0 6px;font-size:14px;letter-spacing:.12em;text-transform:uppercase;color:var(--dark_foreground)}
.bt .d{display:flex;flex-direction:column;justify-content:center;gap:4px;height:76px;padding:0 18px;text-align:left}
.bt .d b{font-size:17px;font-weight:500;color:var(--bright_foreground);white-space:nowrap;overflow:hidden;text-overflow:ellipsis}
.bt .d small{font-size:14px;color:var(--dark_foreground)}
.bt .d.on{background:var(--accent)}.bt .d.on b,.bt .d.on small{color:var(--background)}
.bt .d.armed{background:var(--red)}
.bt .none{grid-column:1/-1;padding:30px 0;color:var(--dark_foreground)}
`
export default (root, post) => {
  const h = (tag, cls, parent, text) => {
    const e = document.createElement(tag)
    if (cls) e.className = cls
    if (text != null) e.textContent = text
    parent?.append(e)
    return e
  }
  const send = t => post(new TextEncoder().encode(t))
  root.replaceChildren(h('style', '', null, CSS))
  const bt = h('div', 'bt', root), head = h('header', '', bt)
  h('h2', '', head, 'Bluetooth')
  const scan = h('button', 'gl', head, 'Scan'), power = h('button', 'gl', head, 'On')
  scan.onclick = () => send('scan')
  power.onclick = () => send('power')
  const err = h('div', 'err', bt), ls = h('div', 'ls', bt)
  let holding = false, later
  const paint = s => {
    if (holding) return later = s
    power.textContent = s.on ? 'On' : 'Off'
    power.classList.toggle('on', !!s.on)
    scan.textContent = s.scan ? 'Scanning…' : 'Scan'
    scan.classList.toggle('on', s.scan)
    scan.disabled = !s.on
    err.textContent = s.on == null ? 'No Bluetooth adapter, or bluetoothd is not running' : s.err
    ls.replaceChildren()
    if (!s.on) return
    const mine = s.devs.filter(d => d[3]), near = s.devs.filter(d => !d[3] && d[1] && !/^([0-9A-F]{2}[:-]){5}/.test(d[1]))
    for (const [label, l] of [['My devices', mine], ['Nearby', near]]) {
      if (label == 'Nearby' && !s.scan && !l.length) continue
      h('h3', '', ls, label)
      if (!l.length) h('div', 'none', ls, label == 'Nearby' ? 'Looking…' : 'None yet. Tap Scan to find one.')
      for (const [path, name, icon, paired, conn, bat] of l.sort((a, b) => b[4] - a[4])) {
        const d = h('button', conn ? 'd gl on' : 'd gl', ls)
        h('b', '', d, name)
        h('small', '', d, [conn ? 'Connected' : paired ? 'Not connected' : 'Tap to pair', bat == null ? '' : bat + '%', icon.replace(/-/g, ' ')].filter(Boolean).join(' · '))
        let t
        d.onpointerdown = () => (holding = true, t = setTimeout(() => (t = 0, paired && (d.classList.add('armed'), send('forget ' + path))), 700))
        d.onpointerup = () => (t && send('dev ' + path), clearTimeout(t), done())
        d.onpointercancel = () => (clearTimeout(t), done())
      }
    }
  }
  const done = () => (holding = false, later && paint(later), later = null)
  return data => paint(JSON.parse(new TextDecoder().decode(data)))
}
