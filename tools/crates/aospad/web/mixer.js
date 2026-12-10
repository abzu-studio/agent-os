// The mixer tab: aosmix as a touch surface. Wire format: src/mixer.rs.
// Faders are the whole strip: the column's fill is the level you set, the
// thin bars inside it are what is playing. Tap a strip's name for its sound;
// drag an app from Now playing onto Game, Chat or Music.
const NAMES = ['Mic', 'In 2', 'In 3', 'Game', 'Chat', 'Music', 'A1', 'A2', 'A3', 'B1', 'B2', 'B3']
const IN = 6, N = 12, P = 8, GAIN = 0, FLAGS = 7, FLOOR = -60, TOP = 12
const MUTE = 1, SOLO = 2, MONO = 4, NR = 8
const KNOBS = [['Gate', 2, 0, 1], ['Compressor', 3, 0, 1], ['Pan', 1, -1, 1], ['Low', 4, -12, 12], ['Mid', 5, -12, 12], ['High', 6, -12, 12]]
const CSS = `
.bar{display:flex;align-items:center;gap:2px;height:44px;flex:none;padding:0 20px}
.bar span{margin-right:10px;color:var(--dark_foreground)}
.tray{display:flex;align-items:center;gap:3px;margin-left:auto;min-width:0;height:100%;padding-left:12px;overflow:hidden}
.tray.drop{background:color-mix(in srgb,var(--accent) 14%,transparent)}
.bar .chip,.ghost{width:auto;height:32px;padding:0 12px;display:flex;align-items:center;gap:8px;white-space:nowrap;background:var(--dark_background);color:var(--bright_foreground)}
.chip small,.ghost small{font-size:11px;color:var(--accent)}
.bar .chip.paused{opacity:.45}.chip.paused small{color:var(--dark_foreground)}
.ghost{position:fixed;z-index:9;pointer-events:none;transform:translate(-50%,-130%);box-shadow:0 14px 36px color-mix(in srgb,var(--darker_background) 80%,transparent)}
.st.drop .col{background:color-mix(in srgb,var(--accent) 18%,var(--dark_background))}
.sub{height:14px;margin-top:-2px;text-align:left;font-size:11px;font-weight:400;color:var(--dark_foreground);white-space:nowrap;overflow:hidden;text-overflow:ellipsis}
.sub.pick{color:var(--foreground)}
.bar button{width:44px;height:32px;background:var(--dark_background);color:var(--dark_foreground);font-size:15px}
.bar .low{width:auto;padding:0 12px;margin-left:12px}.bar .low.on{background:var(--grad);color:#fff}
.bar button.on{color:var(--bright_foreground);background-color:color-mix(in srgb,var(--accent) 30%,transparent)}
.bar button.flash{background:var(--grad);color:#fff}
.mx{flex:1;min-height:0;display:flex;gap:3px;padding:4px 20px 20px;overflow-x:auto}
.mx *{touch-action:pan-x}.mx .col,.sh .sl{touch-action:none}
.st{flex:1 0 80px;display:flex;flex-direction:column;gap:6px;min-width:0}
.st.out0{margin-left:17px}
.nm{height:30px;text-align:left;font-size:16px;font-weight:600;color:var(--bright_foreground)}
.st.sel .nm{color:var(--accent)}
.rt{display:grid;grid-template-columns:repeat(3,1fr);gap:2px}
.rt button,.rec{height:24px;font-size:11px;background:var(--dark_background);color:var(--dark_foreground)}
.rt button.on{background:var(--grad);color:#fff}
.rt .rec{grid-column:1/4;height:50px;display:flex;align-items:center;justify-content:center;gap:7px;font-size:13px}
.rec::before{content:"";width:8px;height:8px;background:var(--red)}
.rec.on{background:var(--red);color:var(--background)}.rec.on::before{background:var(--background)}
.col{position:relative;flex:1;background:var(--dark_background);overflow:hidden;--v:0}
.col .fill{position:absolute;inset:auto 0 0;height:calc(var(--v)*100%);background:linear-gradient(to top,color-mix(in srgb,var(--deep) 14%,transparent),color-mix(in srgb,var(--accent) 38%,transparent))}
.col .cap{left:0;right:0;bottom:calc(var(--v)*100% - 20px);height:40px;transform:scaleY(0)}.held .cap{transform:none}
.col .zero{position:absolute;inset:auto 0;bottom:${-FLOOR / (TOP - FLOOR) * 100}%;height:1px;background:var(--muted)}
.col .m{position:absolute;bottom:0;right:7px;width:3px;height:100%;transform-origin:bottom;transform:scaleY(0);background:linear-gradient(to top,var(--green) 66%,var(--yellow) 86%,var(--red))}
.col .m+.m{right:12px}
.col .db{position:absolute;top:12px;left:10px;font-size:20px;font-weight:300;letter-spacing:-.02em;color:var(--bright_foreground)}
.col .db small{font-size:11px;font-weight:500;color:var(--dark_foreground);margin-left:2px}
.st.mute .fill{opacity:.25}.st.mute .db{color:var(--red)}
.st.solo .col{background:color-mix(in srgb,var(--yellow) 10%,var(--dark_background))}
.tg{display:grid;grid-template-columns:1fr 1fr;gap:2px}
.tg button,.sh .tgs button{height:36px;background:var(--dark_background);color:var(--foreground)}
.tg .on,.sh .tgs .on{background:var(--c);color:var(--background)}
.veil{position:fixed;inset:0;background:color-mix(in srgb,var(--darker_background) 55%,transparent);opacity:0;pointer-events:none;transition:opacity .18s}
.sh{position:fixed;left:0;right:0;bottom:0;padding:22px 24px calc(24px + env(safe-area-inset-bottom));background:color-mix(in srgb,var(--dark_background) 82%,transparent);-webkit-backdrop-filter:blur(24px) saturate(1.4);backdrop-filter:blur(24px) saturate(1.4);box-shadow:0 -12px 40px rgb(0 0 0/.35);transform:translateY(100%);transition:transform .2s cubic-bezier(.2,.8,.2,1)}
.open .veil{opacity:1;pointer-events:auto}.open .sh{transform:none}
.sh header{display:flex;align-items:center;gap:2px;margin-bottom:20px}
.sh h2{font-size:26px;font-weight:600;color:var(--bright_foreground);margin-right:auto}
.sh .tgs{display:flex;gap:2px}.sh .tgs button{width:72px}
.sh .done{height:36px;padding:0 18px;margin-left:16px;background:var(--grad);color:#fff;font-weight:600}
.sh .grid{display:grid;grid-template-columns:repeat(3,1fr);gap:18px 24px}
.sl label{display:flex;justify-content:space-between;margin-bottom:8px;color:var(--dark_foreground)}
.sl label b{font-weight:500;color:var(--bright_foreground)}
.sl .tr{position:relative;height:44px;background:var(--background)}
.sl .tr i{position:absolute;top:0;bottom:0;background:var(--grad)}
.sl .tr u{top:0;bottom:0;width:88px;margin-left:-44px}
.pk{position:fixed;z-index:8;min-width:220px;max-width:340px;max-height:60vh;overflow-y:auto;display:flex;flex-direction:column;background:color-mix(in srgb,var(--dark_background) 82%,transparent);-webkit-backdrop-filter:blur(24px) saturate(1.4);backdrop-filter:blur(24px) saturate(1.4);box-shadow:0 14px 40px rgb(0 0 0/.4)}
.pk[hidden]{display:none}
.pk button{height:48px;padding:0 16px;text-align:left;font-size:16px;white-space:nowrap;overflow:hidden;text-overflow:ellipsis;color:var(--foreground)}
.pk button.on{background:var(--grad);color:#fff}
@media (prefers-reduced-motion:reduce){.veil,.sh{transition:none}}
`

export default (root, post) => {
  const st = new Float32Array(N * P), fl = new Uint32Array(st.buffer), held = new Set, out = new Map
  let rec = 0, flush = 0, sel = -1
  const h = (tag, cls, parent, text) => {
    const e = document.createElement(tag)
    if (cls) e.className = cls
    if (tag == 'button' && !/^(nm|sub|o|t$)/.test(cls)) e.classList.add('gl')
    if (text) e.textContent = text
    parent?.append(e)
    return e
  }
  const send = (op, c, k = 0, v = 0, float = false) => {
    const d = new DataView(new ArrayBuffer(8))
    d.setUint8(0, op), d.setUint8(1, c), d.setUint8(2, k)
    float ? d.setFloat32(4, v, true) : d.setUint32(4, v, true)
    post(d.buffer)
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
  const drag = (e, k, lo, hi, vertical, strip) => {
    let last = 0
    e.onpointerdown = ev => {
      e.setPointerCapture(ev.pointerId)
      const c = strip ?? sel
      if (ev.timeStamp - last < 300) set(c, k, 0)
      last = ev.timeStamp
      const i = c * P + k, v0 = st[i], p0 = vertical ? ev.clientY : ev.clientX
      const size = vertical ? -e.clientHeight : e.clientWidth
      held.add(i), e.classList.add('held')
      e.onpointermove = m => set(c, k, Math.min(hi, Math.max(lo, v0 + ((vertical ? m.clientY : m.clientX) - p0) / size * (hi - lo))))
      e.onpointerup = e.onpointercancel = () => (held.delete(i), e.classList.remove('held'), e.onpointermove = null)
    }
  }
  const tap = (e, f, hold) => {
    let t
    e.onpointerdown = () => hold && (t = setTimeout(() => (t = 0, hold()), 600))
    e.onpointerup = () => (t !== 0 && f(), clearTimeout(t))
  }
  const fmt = (k, v) => k == 1 ? (Math.abs(v) < .005 ? 'Centre' : (v < 0 ? 'L ' : 'R ') + Math.round(Math.abs(v) * 100))
    : k < 4 ? Math.round(v * 100) + '%' : (v > 0 ? '+' : '') + v.toFixed(1) + ' dB'

  root.replaceChildren(h('style', '', null, CSS))
  const top = h('div', 'bar', root), desk = h('div', 'mx', root)
  h('span', '', top, 'Presets, hold to save')
  const presets = [0, 1, 2, 3].map(i => {
    const b = h('button', '', top, i + 1)
    tap(b, () => send(3, i), () => (send(4, i), b.classList.add('flash'), setTimeout(() => b.classList.remove('flash'), 500)))
    return b
  })
  // Low latency: 5 ms audio for every app (aosmix's "5 ms" button).
  const low = h('button', 'low', top, '5 ms')
  low.title = 'Low latency'
  tap(low, () => send(7, 0))
  const tray = h('div', 'tray', top)

  const strips = NAMES.map((name, c) => {
    const s = h('div', c == IN ? 'st out0' : 'st', desk), u = { s, flags: [] }
    s.dataset.c = c
    tap(h('button', 'nm', s, name), () => pick(sel == c ? -1 : c))
    // Hardware strips and buses: tap the device line to pick a device.
    u.sub = h('button', c % 6 < 3 ? 'sub pick' : 'sub', s)
    if (c % 6 < 3) tap(u.sub, () => list(c))
    const rt = h('div', 'rt', s)
    if (c < IN) for (let b = 0; b < 6; b++) {
      const e = h('button', '', rt, NAMES[IN + b])
      tap(e, () => toggle(c, 256 << b))
      u.flags.push([e, 256 << b])
    } else tap(u.rec = h('button', 'rec', rt, 'Record'), () => send(2, c - IN))
    u.col = h('div', 'col', s)
    h('i', 'fill', u.col), h('i', 'zero', u.col), h('i', 'cap th', u.col)
    u.meters = [h('i', 'm', u.col), h('i', 'm', u.col)]
    u.db = h('div', 'db', u.col)
    drag(u.col, GAIN, FLOOR, TOP, true, c)
    const tg = h('div', 'tg', s)
    for (const [bit, label, col] of c < IN ? [[MUTE, 'Mute', 'var(--red)'], [SOLO, 'Solo', 'var(--yellow)']] : [[MUTE, 'Mute', 'var(--red)'], [MONO, 'Mono', 'var(--grad)']]) {
      const e = h('button', '', tg, label)
      e.style.setProperty('--c', col)
      tap(e, () => toggle(c, bit))
      u.flags.push([e, bit])
    }
    return u
  })

  // The sound sheet: gate, compressor, pan and EQ for one strip.
  const veil = h('div', 'veil', root), sh = h('div', 'sh', root), head = h('header', '', sh)
  const title = h('h2', '', head), tgs = h('div', 'tgs', head)
  const shFlags = [[MONO, 'Mono', 'var(--grad)'], [NR, 'Denoise', 'var(--green)']].map(([bit, label, col]) => {
    const e = h('button', '', tgs, label)
    e.style.setProperty('--c', col)
    tap(e, () => toggle(sel, bit))
    return [e, bit]
  })
  tap(h('button', 'done', head, 'Done'), () => pick(-1))
  tap(veil, () => pick(-1))
  const grid = h('div', 'grid', sh)
  const sliders = KNOBS.map(([label, k, lo, hi]) => {
    const l = h('div', 'sl', grid), lab = h('label', '', l, label), tr = h('div', 'tr', l)
    drag(tr, k, lo, hi)
    return [h('b', '', lab), h('i', '', tr), h('u', 'th', tr), k, lo, hi]
  })
  const pick = c => {
    strips[sel]?.s.classList.remove('sel')
    sel = c
    root.classList.toggle('open', c >= 0)
    if (c < 0) return
    strips[c].s.classList.add('sel')
    title.textContent = NAMES[c]
    shFlags[1][0].hidden = c != 0
    paint(c)
  }

  const paint = c => {
    const u = strips[c], g = st[c * P + GAIN], f = fl[c * P + FLAGS]
    u.col.style.setProperty('--v', (g - FLOOR) / (TOP - FLOOR))
    u.db.innerHTML = f & MUTE ? 'Muted' : g <= FLOOR ? '−∞' : `${g > 0 ? '+' : g < 0 ? '−' : ''}${Math.abs(g).toFixed(1)}<small>dB</small>`
    u.s.classList.toggle('mute', !!(f & MUTE))
    u.s.classList.toggle('solo', !!(f & SOLO))
    for (const [e, bit] of u.flags) e.classList.toggle('on', !!(f & bit))
    u.rec?.classList.toggle('on', !!(rec >> (c - IN) & 1))
    if (c != sel) return
    for (const [e, bit] of shFlags) e.classList.toggle('on', !!(f & bit))
    for (const [val, fill, cap, k, lo, hi] of sliders) {
      const v = st[c * P + k], x = (v - lo) / (hi - lo), o = lo < 0 ? .5 : 0
      fill.style.cssText = `left:${Math.min(x, o) * 100}%;width:${Math.abs(x - o) * 100}%`
      cap.style.left = x * 100 + '%'
      val.textContent = fmt(k, v)
    }
  }
  // The device list for a hardware strip or bus: Default, None, every device.
  const pk = h('div', 'pk', root)
  pk.hidden = true
  let devs = []
  const list = c => {
    const d = devs[c < IN ? c : c - 3]
    if (!d) return
    const r = strips[c].sub.getBoundingClientRect()
    pk.replaceChildren()
    d.slice(1).forEach((name, i) => tap(h('button', i == d[0] ? 'o on' : 'o', pk, name), () => (send(5, c, i), pk.hidden = true)))
    pk.hidden = false
    pk.style.left = Math.min(r.left, innerWidth - pk.offsetWidth - 8) + 'px'
    pk.style.top = Math.min(r.bottom + 4, innerHeight - pk.offsetHeight - 8) + 'px'
  }
  root.addEventListener('pointerdown', e => pk.contains(e.target) || e.target.closest?.('.sub') || (pk.hidden = true))
  // Now playing: drag a chip onto Game, Chat or Music, or back to the tray.
  // Updates wait while a chip is held, so the chip under the finger stays.
  let holding = false, later
  const apps = a => {
    if (holding) return later = a
    a.sub.forEach((t, c) => strips[c].sub.textContent = t)
    devs = a.dev ?? []
    tray.replaceChildren(h('span', '', null, a.apps.length ? 'Now playing' : 'Nothing is playing'))
    for (const [id, name, strip] of a.apps) {
      const chip = h('button', strip == -2 ? 'chip paused' : 'chip', tray, name)
      h('small', '', chip, strip == -2 ? 'Paused' : strip < 0 ? 'Device' : NAMES[strip])
      if (strip == -2) continue
      chip.onpointerdown = ev => {
        chip.setPointerCapture(ev.pointerId)
        holding = true
        let ghost, over = null
        chip.onpointermove = m => {
          if (!ghost && Math.hypot(m.clientX - ev.clientX, m.clientY - ev.clientY) < 8) return
          ghost ||= root.appendChild(Object.assign(chip.cloneNode(true), { className: 'ghost' }))
          ghost.style.left = m.clientX + 'px', ghost.style.top = m.clientY + 'px'
          const e = document.elementFromPoint(m.clientX, m.clientY), t = e?.closest('.tray') ? -1 : +e?.closest('.st')?.dataset.c
          over = t == -1 || (t >= 3 && t < IN) ? t : null
          tray.classList.toggle('drop', over == -1)
          strips.forEach((u, c) => u.s.classList.toggle('drop', over == c))
        }
        chip.onpointerup = () => ghost && over != null && over != strip && send(6, over < 0 ? 255 : over, 0, id)
        // Ends every drag: lifted, cancelled by the system, or capture lost.
        chip.onlostpointercapture = () => {
          chip.onpointermove = null, holding = false
          ghost?.remove(), tray.classList.remove('drop'), strips.forEach(u => u.s.classList.remove('drop'))
          if (later) apps(later), later = null
        }
      }
    }
  }
  const message = data => {
    const b = new Uint8Array(data)
    if (b[0] == 2) return apps(JSON.parse(new TextDecoder().decode(b.subarray(1))))
    if (b[0] == 0) {
      for (let i = 0; i < 2 * N; i++) strips[i >> 1].meters[i & 1].style.transform = `scaleY(${b[i + 1] / 255})`
      return
    }
    rec = b[1]
    const p = new Uint32Array(data, 4, N * P)
    for (let i = 0; i < N * P; i++) if (!held.has(i)) fl[i] = p[i]
    presets.forEach((e, i) => e.classList.toggle('on', !!(b[2] >> i & 1)))
    low.classList.toggle('on', !!b[3])
    for (let c = 0; c < N; c++) paint(c)
  }
  return message
}
