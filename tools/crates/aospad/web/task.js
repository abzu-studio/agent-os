// The task tab: aostop in the companion app. Wire format: src/task.rs (aostop --feed
// JSON, once a second). Graphs first, each its own kind as on the desktop:
// CPU as LED columns, memory as a waffle, GPU as an area, power as thin bars.
// Tap a graph for its processes; hold a row's End to stop it, again to kill.
// CPU, memory and GPU carry a second series in the signal colour, with its own number:
// what AI agents (any agent in the registry, and all they started) use.
const HIST = 60
const CSS = `
.tk{flex:1;min-height:0;display:grid;grid-template:1fr 1fr/1fr 1fr;gap:3px;padding:4px 20px 20px;font-family:ui-monospace,Menlo,monospace}
.g{position:relative;display:flex;flex-direction:column;padding:16px 18px;min-height:0;text-align:left;background:var(--dark_background)}
.g header{display:flex;align-items:baseline;gap:12px}
.g h3{font-size:14px;font-weight:600;letter-spacing:.12em;text-transform:uppercase;color:var(--dark_foreground)}
.g big{margin-left:auto;font-size:34px;font-weight:300;color:var(--bright_foreground)}
.g em{font-style:normal;font-size:15px;color:var(--signal)}
.r b.ag{color:var(--signal)}
.g p{margin:4px 0 10px;font-size:14px;color:var(--dark_foreground);white-space:nowrap;overflow:hidden;text-overflow:ellipsis}
.g canvas{flex:1;min-height:0;width:100%}
.g.off{opacity:.35}
.tk[hidden],.pl[hidden]{display:none}
.pl{flex:1;min-height:0;display:flex;flex-direction:column;padding:4px 20px 20px;font-family:ui-monospace,Menlo,monospace}
.pl header{display:flex;align-items:center;gap:16px;height:52px;flex:none}
.pl header button{height:40px;padding:0 18px;font-size:15px;color:var(--bright_foreground)}
.pl h3{font-size:15px;letter-spacing:.12em;text-transform:uppercase;color:var(--dark_foreground)}
.rows{flex:1;min-height:0;overflow-y:auto}
.rows,.rows *{touch-action:pan-y}
.r{display:grid;grid-template-columns:1fr 150px 120px 96px;align-items:center;gap:14px;height:52px;padding:0 0 0 14px;font-size:16px;color:var(--foreground)}
.r:nth-child(odd){background:color-mix(in srgb,var(--dark_background) 60%,transparent)}
.r b{font-weight:500;color:var(--bright_foreground);white-space:nowrap;overflow:hidden;text-overflow:ellipsis}
.r small{font-size:13px;color:var(--dark_foreground);margin-left:8px}
.r .mt{display:grid;grid-template-columns:repeat(10,1fr);gap:2px;height:14px}
.r .mt i{background:var(--muted)}.r .mt i.on{background:var(--accent)}
.r span{text-align:right}
.r button{height:100%;font-size:14px;color:var(--red)}
.r button.armed{background:var(--red);color:var(--background)}
`
const size = b => b >= 1 << 30 ? (b / (1 << 30)).toFixed(1) + ' GB' : (b / (1 << 20)).toFixed(0) + ' MB'
const deg = t => t == null ? '' : ` · ${Math.round(t)}°C`

export default (root, post) => {
  const h = (tag, cls, parent, text) => {
    const e = document.createElement(tag)
    if (cls) e.className = cls
    if (text != null) e.textContent = text
    parent?.append(e)
    return e
  }
  const hist = { cpu: [], gpu: [], w: [], acpu: [], agpu: [] }
  let d, open = null, wmax = 100, ending = new Set, holding = false
  const css = n => getComputedStyle(root).getPropertyValue(n).trim()
  root.replaceChildren(h('style', '', null, CSS))
  const tk = h('div', 'tk', root), pl = h('div', 'pl', root)
  const card = (k, name) => {
    const g = h('button', 'g gl', tk), head = h('header', '', g)
    h('h3', '', head, name)
    const big = h('big', '', head), ag = k != 'w' && h('em', '', head), sub = h('p', '', g), cv = h('canvas', '', g)
    if (k != 'w') g.onclick = () => show(k)
    return { g, big, ag, sub, cv }
  }
  const C = { cpu: card('cpu', 'CPU'), mem: card('mem', 'Memory'), gpu: card('gpu', 'GPU'), w: card('w', 'Power') }
  const head = h('header', '', pl), back = h('button', 'gl', head, '‹ Graphs'), title = h('h3', '', head)
  const rows = h('div', 'rows', pl)
  back.onclick = () => show(null)
  const show = k => {
    open = k
    tk.hidden = !!k, pl.hidden = !k
    title.textContent = { cpu: 'By CPU', mem: 'By memory', gpu: 'By VRAM' }[k] ?? ''
    if (d) paint()
  }
  show(null)

  // Each graph its own kind, drawn at the screen's pixel density.
  const draw = (cv, f) => {
    const r = cv.getBoundingClientRect(), s = devicePixelRatio
    if (!r.width || !r.height) return
    cv.width = r.width * s, cv.height = r.height * s
    const x = cv.getContext('2d')
    x.scale(s, s)
    f(x, r.width, r.height, css('--accent'), css('--deep') || css('--accent'), css('--muted'), css('--signal'))
  }
  const grad = (x, H, a, deep) => {
    const g = x.createLinearGradient(0, H, 0, 0)
    g.addColorStop(0, deep), g.addColorStop(1, a)
    return g
  }
  // The agents' cells (`av`) light from the floor over the total's.
  const leds = (v, av) => (x, W, H, a, deep, dim, ya) => {
    const n = 12, cw = W / HIST, ch = H / n, fill = grad(x, H, a, deep)
    v.forEach((u, i) => {
      const lit = Math.round(u * n), al = Math.round((av[i - v.length + av.length] ?? 0) * n)
      for (let k = 0; k < n; k++) {
        x.fillStyle = k < al ? ya : k < lit ? fill : dim
        x.globalAlpha = k < Math.max(lit, al) ? 1 : .35
        x.fillRect((HIST - v.length + i) * cw + 1, H - (k + 1) * ch + 1, cw - 2, ch - 2)
      }
    })
    x.globalAlpha = 1
  }
  // The agents' squares first, in their colour.
  const waffle = (u, au) => (x, W, H, a, deep, dim, ya) => {
    const c = Math.min(W, H) / 10, ox = (W - c * 10) / 2, lit = Math.round(u * 100), al = Math.round(au * 100)
    for (let i = 0; i < 100; i++) {
      x.fillStyle = i < al ? ya : i < lit ? a : dim
      x.globalAlpha = i < Math.max(lit, al) ? 1 : .35
      x.fillRect(ox + (i % 10) * c + 1, H - (Math.floor(i / 10) + 1) * c + 1, c - 2, c - 2)
    }
    x.globalAlpha = 1
  }
  const area = (v, av) => (x, W, H, a, deep, dim, ya) => {
    line(v)(x, W, H, a)
    line(av)(x, W, H, ya)
  }
  const line = v => (x, W, H, a) => {
    if (v.length < 2) return
    const px = i => (HIST - v.length + i) * W / (HIST - 1), py = u => H - u * H
    x.beginPath(), x.moveTo(px(0), H)
    v.forEach((u, i) => x.lineTo(px(i), py(u)))
    x.lineTo(px(v.length - 1), H), x.closePath()
    x.fillStyle = grad(x, H, a, 'transparent'), x.fill()
    x.beginPath(), v.forEach((u, i) => x.lineTo(px(i), py(u)))
    x.strokeStyle = a, x.lineWidth = 2, x.stroke()
  }
  const bars = v => (x, W, H, a, deep) => {
    const cw = W / HIST
    x.fillStyle = grad(x, H, a, deep)
    v.forEach((u, i) => x.fillRect((HIST - v.length + i) * cw + cw * .3, H - u * H, cw * .4, u * H))
  }

  const push = (k, v) => (hist[k].push(v), hist[k].length > HIST && hist[k].shift())
  const paint = () => {
    if (open) return holding || list()
    const g = d.gpu
    const pc = u => Math.round(u * 100) + '%', ag = d.agent ?? [0, 0]
    C.cpu.big.textContent = pc(d.cpu)
    C.cpu.ag.textContent = 'agents ' + pc(ag[0])
    C.mem.ag.textContent = 'agents ' + size(ag[1])
    C.gpu.ag.textContent = g ? 'agents ' + pc(g.agent ?? 0) : ''
    C.cpu.sub.textContent = `${d.cores.length} threads · load ${d.load.toFixed(2)}${deg(d.temp)}${d.boot == null ? '' : ` · booted in ${d.boot.toFixed(1)}s`}`
    C.mem.big.textContent = Math.round(d.mem[0] / d.mem[1] * 100) + '%'
    C.mem.sub.textContent = `${size(d.mem[0])} of ${size(d.mem[1])}` + (d.swap[1] ? ` · swap ${size(d.swap[0])}` : '')
    C.gpu.g.classList.toggle('off', !g)
    C.gpu.big.textContent = g ? Math.round(g.util * 100) + '%' : '—'
    C.gpu.sub.textContent = g ? `${g.name} · ${size(g.vram[0])}${deg(g.temp)}${g.w == null ? '' : ` · ${Math.round(g.w)} W`}` : 'No GPU readings'
    C.w.g.classList.toggle('off', d.w == null)
    C.w.big.textContent = d.w == null ? '—' : Math.round(d.w) + ' W'
    C.w.sub.textContent = d.w == null ? 'No power sensors' : 'CPU and graphics card, total'
    draw(C.cpu.cv, leds(hist.cpu, hist.acpu))
    draw(C.mem.cv, waffle(d.mem[0] / d.mem[1], ag[1] / d.mem[1]))
    draw(C.gpu.cv, area(hist.gpu, hist.agpu))
    draw(C.w.cv, bars(hist.w.map(w => w / wmax)))
  }
  // The processes, most of the open resource first, each with a ten-cell meter.
  const list = () => {
    const k = { cpu: 2, mem: 3, gpu: 4 }[open], p = d.p.filter(r => open != 'gpu' || r[4]).sort((a, b) => b[k] - a[k]).slice(0, 40)
    const top = p[0]?.[k] || 1, total = open == 'cpu' ? 1 : open == 'mem' ? d.mem[1] : d.gpu?.vram[1] || top
    rows.replaceChildren()
    for (const [pid, name, cpu, mem, vram, agent] of p) {
      const r = h('div', 'r', rows), n = h('b', agent ? 'ag' : '', r, name)
      h('small', '', n, pid)
      const mt = h('div', 'mt', r), v = [0, 0, cpu, mem, vram][k]
      for (let i = 0; i < 10; i++) h('i', i < Math.ceil(v / total * 10) ? 'on' : '', mt)
      h('span', '', r, open == 'cpu' ? (cpu * 100).toFixed(1) + '%' : size(v))
      const end = h('button', ending.has(pid) ? 'gl armed' : 'gl', r, ending.has(pid) ? 'kill -9' : 'End')
      let t
      end.onpointerdown = () => (holding = true, t = setTimeout(() => {
        const b = new DataView(new ArrayBuffer(5))
        b.setUint8(0, ending.has(pid) ? 1 : 0), b.setInt32(1, pid, true)
        post(b.buffer), ending.add(pid), end.classList.add('armed'), end.textContent = 'kill -9'
      }, 500))
      end.onpointerup = end.onpointercancel = () => (holding = false, clearTimeout(t))
    }
  }
  return data => {
    d = JSON.parse(new TextDecoder().decode(data))
    push('cpu', d.cpu), push('gpu', d.gpu?.util ?? 0)
    push('acpu', d.agent?.[0] ?? 0), push('agpu', d.gpu?.agent ?? 0)
    if (d.w != null) wmax = Math.max(wmax, d.w), push('w', d.w)
    ending = new Set([...ending].filter(pid => d.p.some(r => r[0] == pid)))
    paint()
  }
}
