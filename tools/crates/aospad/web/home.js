// The home tab: the whole machine at a glance. Its own frames are CPU and memory (src/home.rs); agents and
// notifications follow the activity module, the workspace and window the desktop module, through the
// shell's taps, so each number has one source. Permission asks are answered here; every other panel
// opens its tab. Below: every tab as a numbered tile.
const CSS = `
.hm{flex:1;min-height:0;overflow-y:auto;display:grid;grid-template-columns:repeat(auto-fit,minmax(360px,1fr));grid-auto-flow:dense;align-content:start;gap:3px;padding:8px 20px 20px}
.hm,.hm *{touch-action:pan-y}
.hm .p{--t:color-mix(in srgb,var(--accent) 40%,transparent);position:relative;display:flex;flex-direction:column;gap:12px;padding:18px 20px 20px;text-align:left;background-color:var(--dark_background)}
.hm .p.tall{grid-row:span 2}
.hm .p.wide{grid-column:span 2}
.hm .p>header{display:flex;align-items:baseline;gap:10px;font-size:12px;letter-spacing:.16em;text-transform:uppercase;color:var(--dark_foreground)}
.hm .p>header b{margin-left:auto;font-weight:500;color:var(--accent)}
.hm .big{font-size:56px;font-weight:200;line-height:1;letter-spacing:-.03em;color:var(--bright_foreground)}
.hm .big small{font-size:20px;font-weight:400;letter-spacing:0;margin-left:6px;color:var(--dark_foreground)}
.hm svg{display:block;width:100%;fill:none;stroke-width:1.5;overflow:hidden}
.hm .ag{display:flex;flex-direction:column;gap:8px;padding:14px 0 4px;border-top:1px solid var(--muted)}
.hm .ag:first-of-type{border:0;padding-top:0}
.hm .ag svg{height:34px;background:color-mix(in srgb,var(--foreground) 4%,transparent)}
.hm .ag div{display:flex;align-items:baseline;gap:12px}
.hm .ag b{flex:1;min-width:0;font-size:18px;font-weight:500;color:var(--bright_foreground);white-space:nowrap;overflow:hidden;text-overflow:ellipsis}
.hm .ag em{font-style:normal;font-size:11px;letter-spacing:.16em;text-transform:uppercase;padding:4px 8px;color:var(--background);background:var(--c)}
.hm .ag small{font-size:14px;color:var(--foreground);white-space:nowrap;overflow:hidden;text-overflow:ellipsis}
.hm .ag code{font:13px Mono,monospace;color:var(--foreground);white-space:pre-wrap;word-break:break-all;max-height:4.2em;overflow:hidden;padding:10px 12px;background:var(--background)}
.hm .ag nav{all:unset;display:flex;gap:3px}
.hm .ag nav button{flex:1;height:52px;font-size:14px;letter-spacing:.14em;text-transform:uppercase;color:var(--bright_foreground)}
.hm .ag nav .yes{background:var(--accent);color:var(--background)}
.hm .none{font-size:14px;color:var(--dark_foreground)}
.hm .row{display:flex;align-items:flex-end;justify-content:space-between;gap:16px}
.hm .cpu svg{height:64px;background:linear-gradient(var(--muted) 1px,transparent 1px) 0 0/100% 16px}
.hm .meter{height:10px;background:var(--muted);-webkit-mask:repeating-linear-gradient(90deg,#000 0 3px,transparent 0 5px);mask:repeating-linear-gradient(90deg,#000 0 3px,transparent 0 5px)}
.hm .meter i{display:block;height:100%;width:var(--v);background:var(--grad);transition:width .6s var(--spring)}
.hm .kv{display:flex;gap:22px;font-size:12px;letter-spacing:.14em;text-transform:uppercase;color:var(--dark_foreground)}
.hm .kv span{color:var(--foreground)}
.hm .dk .big{font-size:72px}
.hm .dk h2{font-size:19px;font-weight:500;letter-spacing:0;text-transform:none;color:var(--bright_foreground);line-height:1.2;max-height:2.4em;overflow:hidden}
.hm .dk .app{color:var(--accent);font-size:14px}
.hm .dk nav{all:unset;display:flex;gap:3px;margin-top:auto}
.hm .dk nav button{flex:1;height:52px;font-size:13px;letter-spacing:.14em;text-transform:uppercase;color:var(--bright_foreground);background:var(--background)}
.hm .chip{align-self:flex-start;font-size:12px;letter-spacing:.14em;text-transform:uppercase;padding:6px 10px;background:var(--accent);color:var(--background)}
.hm .nt{display:flex;flex-direction:column;gap:3px;padding:12px 14px;background:var(--background)}
.hm .nt b{font-size:15px;font-weight:500;color:var(--bright_foreground);white-space:nowrap;overflow:hidden;text-overflow:ellipsis}
.hm .nt span{font-size:13px;color:var(--foreground);white-space:nowrap;overflow:hidden;text-overflow:ellipsis}
.hm .nt.critical{box-shadow:inset 2px 0 var(--red)}
.hm .more{align-self:flex-start;margin-top:auto;font-size:12px;letter-spacing:.14em;text-transform:uppercase;color:var(--accent)}
.hm .tiles{grid-column:1/-1;display:grid;grid-template-columns:repeat(auto-fill,minmax(150px,1fr));gap:3px;margin-top:12px}
.hm .tiles button{display:flex;flex-direction:column;justify-content:space-between;height:88px;padding:12px 14px;text-align:left;font-size:15px;letter-spacing:.14em;text-transform:uppercase;color:var(--bright_foreground)}
.hm .tiles small{font-size:11px;color:var(--dark_foreground)}
`
const GB = b => (b / 1e9).toFixed(1)
const STATE = { working: 'Working', waiting: 'Your turn', done: 'Done', ask: 'Asks' }
const TINT = { working: 'var(--accent)', waiting: 'var(--yellow)', ask: 'var(--yellow)', done: 'var(--dark_foreground)' }
export default (root, post, os) => {
  const h = (tag, cls, parent, text) => {
    const e = document.createElement(tag)
    if (cls) e.className = cls
    if (text != null) e.textContent = text
    parent?.append(e)
    return e
  }
  const svg = (parent, w, h, d, c) => {
    const e = document.createElementNS('http://www.w3.org/2000/svg', 'svg')
    e.setAttribute('viewBox', `0 0 ${w} ${h}`)
    e.setAttribute('preserveAspectRatio', 'none')
    e.innerHTML = `<path vector-effect=non-scaling-stroke stroke="${c}" d="${d}"/>`
    parent.append(e)
    return e
  }
  const panel = (cls, title, go) => {
    const p = h(go ? 'button' : 'section', `p gl ${cls}`, hm)
    if (go) p.onclick = () => os.go(go)
    const head = h('header', '', p, title)
    return [p, h('b', '', head)]
  }
  root.replaceChildren(h('style', '', null, CSS))
  const hm = h('div', 'hm', root)
  const [ag, agN] = panel('tall', 'Agents')
  const [sys, sysN] = panel('cpu', 'System', 'task')
  const cpuRow = h('div', 'row', sys), cpu = h('div', 'big', cpuRow)
  const hist = []
  const scope = svg(sys, 120, 64, 'M0 64', 'var(--accent)')
  const memL = h('div', 'kv', sys), mem = h('div', 'meter', sys), memI = h('i', '', mem)
  const kv = h('div', 'kv', sys)
  const [dk] = panel('dk', 'Desktop')
  const ws = h('div', 'big', dk), title = h('h2', '', dk), app = h('div', 'app', dk), chip = h('div', 'chip', dk)
  const dn = h('nav', '', dk)
  const theme = h('button', 'gl', dn, 'Dark'), lock = h('button', 'gl', dn, 'Lock'), open = h('button', 'gl', dn, 'Workspaces')
  const [nt, ntN] = panel('wide', 'Notifications', 'activity')
  const tiles = h('div', 'tiles', hm)
  for (const [i, b] of [...document.querySelectorAll('#tabs button')].entries()) {
    if (b.textContent == 'home') continue
    const t = h('button', 'gl', tiles)
    h('small', '', t, String(i).padStart(2, '0'))
    h('span', '', t, b.textContent)
    t.onclick = () => os.go(b.textContent)
  }
  const dec = d => JSON.parse(new TextDecoder().decode(d))
  // Agents and notifications: the activity module, which the nav's scope also follows.
  const act = os.tap('activity', d => {
    const s = dec(d), as = s.agents || [], ns = s.notes || []
    agN.textContent = as.length || ''
    ag.replaceChildren(ag.firstChild)
    if (s.off) h('div', 'none', ag, 'Live activities are not running on the desktop.')
    else if (!as.length) h('div', 'none', ag, 'No agent sessions. Start one on the desktop and it shows here, live.')
    for (const a of as) {
      const k = a.ask ? 'ask' : a.state, r = h('div', 'ag', ag)
      r.style.setProperty('--c', TINT[k] || TINT.done)
      svg(r, 260, 34, os.trace(a.ask ? 'waiting' : a.state, 260, 34), TINT[k] || TINT.done)
      const top = h('div', '', r)
      h('b', '', top, a.project || a.agent)
      h('em', '', top, STATE[k] || k)
      h('small', '', r, a.ask ? `${a.agent} wants to use ${a.ask.tool}` : [a.agent, a.what].filter(Boolean).join(' · '))
      if (!a.ask) continue
      h('code', '', r, a.ask.detail)
      const n = h('nav', '', r)
      h('button', 'gl', n, 'Deny').onclick = () => act.send(new TextEncoder().encode('deny ' + a.ask.id))
      h('button', 'yes', n, 'Allow').onclick = () => act.send(new TextEncoder().encode('allow ' + a.ask.id))
    }
    ntN.textContent = ns.length || ''
    nt.replaceChildren(nt.firstChild)
    if (!ns.length) h('div', 'none', nt, 'Nothing new.')
    for (const n of ns.slice(0, 3)) {
      const r = h('div', `nt${n.critical ? ' critical' : ''}`, nt)
      h('b', '', r, n.summary || n.app)
      h('span', '', r, n.body || n.app)
    }
    if (ns.length) h('div', 'more', nt, ns.length > 3 ? `All ${ns.length} ›` : 'Open ›')
  })
  // The workspace and focused window: the desktop module.
  const desk = os.tap('desktop', d => {
    const { on, win, light, game, bat } = dec(d), has = !!win?.address
    ws.innerHTML = on?.name == 'modules' ? 'M<small>modules</small>' : `${on?.id ?? '–'}<small>workspace</small>`
    title.textContent = has ? win.title.trim() || 'Untitled' : 'Nothing focused'
    app.textContent = has ? win.class : ''
    chip.hidden = game == null && !bat
    chip.textContent = game != null ? `Game mode · ${game || 'on'}` : bat ? `${bat[0]}% · ${bat[1] ? 'charging' : bat[2] ? 'plugged in' : 'battery'}` : ''
    theme.textContent = light ? 'Dark' : 'Light'
  })
  if (!desk) dk.remove()
  else {
    theme.onclick = () => desk.send(new Uint8Array([5]))
    lock.onclick = () => desk.send(new Uint8Array([6]))
    open.onclick = () => os.go('desktop')
  }
  if (!act) ag.remove(), nt.remove()
  const f = d => {
    const s = dec(d), [u, t] = s.mem
    cpu.innerHTML = `${Math.round(s.cpu * 100)}<small>% cpu</small>`
    hist.push(s.cpu)
    if (hist.length > 61) hist.shift()
    // The last minute as a still scope trace, newest at the right.
    scope.firstChild.setAttribute('d', hist.map((v, i) => `${i ? 'L' : 'M'}${(i + 61 - hist.length) * 2} ${64 - v * 60}`).join(''))
    memL.innerHTML = `Memory <span>${GB(u)} / ${GB(t)} GB</span>`
    memI.style.setProperty('--v', `${u / t * 100}%`)
    const up = s.up / 60 | 0
    kv.innerHTML = `Load <span>${s.load.toFixed(2)}</span> Up <span>${up >= 1440 ? `${up / 1440 | 0}d ` : ''}${(up / 60 | 0) % 24}h ${up % 60}m</span>`
    sysN.textContent = '›'
  }
  f.stop = () => (act?.close(), desk?.close())
  return f
}
