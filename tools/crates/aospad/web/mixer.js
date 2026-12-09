// The mixer tab: aosmix as a touch surface. Wire format: src/mixer.rs.
const NAMES = ['Mic', 'In 2', 'In 3', 'Game', 'Chat', 'Music', 'A1', 'A2', 'A3', 'B1', 'B2', 'B3']
const IN = 6, N = 12, P = 8, GAIN = 0, FLAGS = 7, FLOOR = -60, TOP = 12
const MUTE = 1, SOLO = 2, MONO = 4, NR = 8
const KNOBS = [['GATE', 2, 0, 1], ['COMP', 3, 0, 1], ['LOW', 4, -12, 12], ['MID', 5, -12, 12], ['HIGH', 6, -12, 12], ['PAN', 1, -1, 1]]
const CSS = `
.mx-top{display:flex;align-items:center;gap:6px;height:48px;flex:none;padding:0 10px;border-bottom:var(--line)}
.mx-top .hint{margin-left:auto;font-weight:400;color:var(--dark_foreground)}
.mx{flex:1;min-height:0;display:flex;overflow-x:auto}
.mx *{touch-action:pan-x}.mx .kn,.mx .tr{touch-action:none}
.st{flex:1 0 86px;display:flex;flex-direction:column;gap:6px;padding:8px 6px;border-right:var(--line)}
.st.bus{background:var(--dark_background)}
.nm{height:16px;text-align:center;color:var(--bright_foreground)}
.b{height:30px;min-width:30px;padding:0 4px;border:var(--line);color:var(--dark_foreground)}
.b.on{color:var(--background);background:var(--c,var(--accent));border-color:var(--c,var(--accent))}
.pre.on{color:var(--bright_foreground);background:var(--selection);border-color:var(--accent)}
.pre.saved{background:var(--accent);color:var(--background)}
.grid{display:grid;grid-template-columns:repeat(3,1fr);gap:4px}
.grid .b{height:26px}
.kn{position:relative;height:24px;display:flex;align-items:center;justify-content:space-between;padding:0 5px;background:var(--dark_background);font-size:10px;color:var(--dark_foreground)}
.kn i{position:absolute;top:0;bottom:0;background:var(--accent);opacity:.35}
.kn span{position:relative}
.fd{flex:1;display:flex;gap:3px;min-height:120px}
.mt{width:5px;background:var(--darker_background);display:flex;align-items:flex-end}
.mt i{width:100%;height:100%;background:linear-gradient(to top,var(--green) 70%,var(--yellow) 88%,var(--red));transform-origin:bottom;transform:scaleY(0)}
.tr{position:relative;flex:1;background:var(--dark_background)}
.tr i{position:absolute;left:0;right:0;bottom:0;height:calc(var(--v)*100%);background:var(--accent);opacity:.25}
.tr b{position:absolute;left:0;right:0;bottom:calc(var(--v)*100% - 2px);height:4px;background:var(--accent)}
.tr u{position:absolute;left:0;right:0;bottom:${-FLOOR / (TOP - FLOOR) * 100}%;border-top:1px dashed var(--muted)}
.db{height:14px;text-align:center;color:var(--bright_foreground)}
.row{display:grid;grid-template-columns:1fr 1fr;gap:4px}.row .wide{grid-column:1/3}
`

export default (root, url, status) => {
  const st = new Float32Array(N * P), fl = new Uint32Array(st.buffer), held = new Set, out = new Map
  let ws, live = true, rec = 0, pre = 0, flush = 0
  const h = (tag, cls, parent, text) => {
    const e = document.createElement(tag)
    if (cls) e.className = cls
    if (text) e.textContent = text
    parent?.append(e)
    return e
  }
  const send = (op, c, k = 0, v = 0, float = false) => {
    if (ws?.readyState != 1) return
    const d = new DataView(new ArrayBuffer(8))
    d.setUint8(0, op), d.setUint8(1, c), d.setUint8(2, k)
    float ? d.setFloat32(4, v, true) : d.setUint32(4, v, true)
    ws.send(d.buffer)
  }
  // Param changes go out once a frame, however fast fingers move.
  const set = (c, k, v) => {
    st[c * P + k] = v
    out.set(c * P + k, v)
    flush ||= requestAnimationFrame(() => {
      for (const [i, v] of out) send(0, i / P | 0, i % P, v, true)
      out.clear(), flush = 0
    })
    paint(c)
  }
  const toggle = (c, bit) => (fl[c * P + FLAGS] ^= bit, send(1, c, 0, bit), paint(c))
  // Drag relative to where the finger lands; double-tap resets to 0.
  const drag = (e, c, k, lo, hi, vertical) => {
    let last = 0
    e.onpointerdown = ev => {
      e.setPointerCapture(ev.pointerId)
      if (ev.timeStamp - last < 300) set(c, k, 0)
      last = ev.timeStamp
      const i = c * P + k, v0 = st[i], p0 = vertical ? ev.clientY : ev.clientX
      const size = vertical ? -e.clientHeight : e.clientWidth
      held.add(i)
      e.onpointermove = m => set(c, k, Math.min(hi, Math.max(lo, v0 + ((vertical ? m.clientY : m.clientX) - p0) / size * (hi - lo))))
      e.onpointerup = e.onpointercancel = () => (held.delete(i), e.onpointermove = null)
    }
  }
  const tap = (e, f, hold) => {
    let t
    e.onpointerdown = () => hold && (t = setTimeout(() => (t = 0, hold()), 600))
    e.onpointerup = () => (t !== 0 && f(), clearTimeout(t))
  }

  root.replaceChildren(h('style', '', null, CSS))
  const top = h('div', 'mx-top', root), desk = h('div', 'mx', root)
  const presets = [0, 1, 2, 3].map(i => {
    const b = h('button', 'b pre', top, i + 1)
    tap(b, () => send(3, i), () => (send(4, i), b.classList.add('saved'), setTimeout(() => b.classList.remove('saved'), 400)))
    return b
  })
  h('span', 'hint', top, 'preset: tap loads, hold saves  ·  double-tap resets a control')
  const strips = NAMES.map((name, c) => {
    const s = h('div', c < IN ? 'st' : 'st bus', desk), u = { flags: [] }
    h('div', 'nm', s, name)
    const grid = h('div', 'grid', s)
    if (c < IN) for (let b = 0; b < 6; b++) {
      const e = h('button', 'b', grid, NAMES[IN + b])
      tap(e, () => toggle(c, 256 << b))
      u.flags.push([e, 256 << b])
    } else {
      u.rec = h('button', 'b', grid, 'REC')
      u.rec.style.cssText = 'grid-column:1/4;height:56px;--c:var(--red)'
      tap(u.rec, () => send(2, c - IN))
    }
    u.knobs = KNOBS.map(([label, k, lo, hi]) => {
      const e = h('div', 'kn', s), bar = h('i', '', e)
      h('span', '', e, label)
      drag(e, c, k, lo, hi)
      return [bar, h('span', '', e), k, lo, hi]
    })
    const fd = h('div', 'fd', s)
    u.meters = [h('i', '', h('div', 'mt', fd)), h('i', '', h('div', 'mt', fd))]
    u.fader = h('div', 'tr', fd)
    h('i', '', u.fader), h('b', '', u.fader), h('u', '', u.fader)
    drag(u.fader, c, GAIN, FLOOR, TOP, true)
    u.db = h('div', 'db', s)
    const row = h('div', 'row', s)
    const btn = [[MONO, 'MONO', 'var(--accent)'], ...(c < IN ? [[SOLO, 'S', 'var(--yellow)']] : []), [MUTE, 'M', 'var(--red)']]
    if (c == 0) btn.unshift([NR, 'NR', 'var(--green)'])
    for (const [bit, label, col] of btn) {
      const e = h('button', btn.length == 3 && bit == MONO ? 'b wide' : 'b', row, label)
      e.style.setProperty('--c', col)
      tap(e, () => toggle(c, bit))
      u.flags.push([e, bit])
    }
    return u
  })
  const paint = c => {
    const u = strips[c], g = st[c * P + GAIN], f = fl[c * P + FLAGS]
    u.fader.style.setProperty('--v', (g - FLOOR) / (TOP - FLOOR))
    u.db.textContent = f & MUTE ? 'MUTED' : g <= FLOOR ? '-inf' : (g > 0 ? '+' : '') + g.toFixed(1)
    for (const [bar, val, k, lo, hi] of u.knobs) {
      const v = st[c * P + k], x = (v - lo) / (hi - lo), a = lo < 0 ? Math.min(x, .5) : 0
      bar.style.cssText = `left:${a * 100}%;width:${Math.abs(x - (lo < 0 ? .5 : 0)) * 100}%`
      val.textContent = lo < 0 ? (k == 1 ? (v == 0 ? 'C' : (v < 0 ? 'L' : 'R') + Math.round(Math.abs(v) * 100)) : v.toFixed(1)) : Math.round(v * 100)
    }
    for (const [e, bit] of u.flags) e.classList.toggle('on', !!(f & bit))
    u.rec?.classList.toggle('on', !!(rec >> (c - IN) & 1))
  }
  const message = ({ data }) => {
    const b = new Uint8Array(data)
    if (b[0] == 0) {
      for (let i = 0; i < 2 * N; i++) strips[i >> 1].meters[i & 1].style.transform = `scaleY(${b[i + 1] / 255})`
      return
    }
    rec = b[1], pre = b[2]
    const p = new Uint32Array(data, 4, N * P)
    for (let i = 0; i < N * P; i++) if (!held.has(i)) fl[i] = p[i]
    presets.forEach((e, i) => e.classList.toggle('on', !!(pre >> i & 1)))
    for (let c = 0; c < N; c++) paint(c)
  }
  // One socket while the tab is open and the iPad awake; reconnect after drops.
  const connect = () => {
    if (!live || document.hidden || ws?.readyState < 2) return
    ws = new WebSocket(url)
    ws.binaryType = 'arraybuffer'
    ws.onopen = () => status(true)
    ws.onmessage = message
    ws.onclose = () => (status(false), setTimeout(connect, 1000))
  }
  const vis = () => document.hidden ? ws?.close() : connect()
  document.addEventListener('visibilitychange', vis)
  connect()
  return () => (live = false, document.removeEventListener('visibilitychange', vis), ws?.close(), root.replaceChildren())
}
