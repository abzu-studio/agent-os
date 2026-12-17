// The Trellis tab (module "trellis"): the desktop's files and the network's shares as a
// graph you browse by touch, with the desktop's graph settings (filters, groups, display,
// forces; kept on this device). Tap a folder to open or close it, tap a file to pick it, then
// Open on desktop; drag a node, drag the space to pan, pinch to zoom. The layout runs here,
// only while it settles. Wire format: tools/crates/trellis/src/main.rs (feed): `ls <url>`,
// `open <url>`, `find` out; `{"roots"}`, `{"ls","items"|"err"}`, `{"found"}`, `{"open","err"}` in.
const CSS = `
.lt{position:relative;flex:1;min-height:0;overflow:hidden}
.lt canvas{position:absolute;inset:0;width:100%;height:100%;touch-action:none}
.lt header{position:absolute;left:20px;top:12px;right:20px;display:flex;align-items:center;gap:14px;pointer-events:none}
.lt header b{font-size:12px;font-weight:500;letter-spacing:.14em;text-transform:uppercase;color:var(--accent)}
.lt header span{flex:1;font-size:12px;letter-spacing:.14em;text-transform:uppercase;color:var(--dark_foreground)}
.lt header button{pointer-events:auto;height:44px;padding:0 16px;font-size:12px;letter-spacing:.14em;text-transform:uppercase;color:var(--foreground)}
.lt header button.on{background:var(--accent);color:var(--background)}
.lt .card{position:absolute;left:20px;bottom:20px;max-width:min(560px,calc(100% - 40px));padding:16px 18px;display:flex;flex-direction:column;gap:6px}
.lt .card[hidden]{display:none}
.lt .card h4{font-size:20px;font-weight:500;color:var(--bright_foreground);overflow-wrap:anywhere}
.lt .card p{font-size:13px;color:var(--dark_foreground);overflow-wrap:anywhere}
.lt .card p.err{color:var(--red)}
.lt .card div{display:flex;gap:3px;margin-top:8px}
.lt .card button{height:48px;padding:0 16px;font-size:12px;letter-spacing:.14em;text-transform:uppercase;color:var(--foreground)}
.lt .card button.go{background:var(--accent);color:var(--background)}
.lt .set{position:absolute;right:20px;top:68px;bottom:20px;width:300px;max-width:calc(100% - 40px);overflow:auto;padding:14px 16px;display:flex;flex-direction:column;gap:8px}
.lt .set[hidden]{display:none}
.lt .set h5{margin-top:8px;font-size:11px;font-weight:500;letter-spacing:.14em;text-transform:uppercase;color:var(--accent)}
.lt .set input{flex:none;min-height:44px;padding:0 12px;font-size:14px;color:var(--bright_foreground);background:var(--background);outline:0;-webkit-user-select:text;user-select:text}
.lt .set input:focus{box-shadow:inset 0 -2px var(--accent)}
.lt .set .f{text-transform:none;letter-spacing:0;display:flex;align-items:center;justify-content:space-between;min-height:44px;font-size:14px;color:var(--foreground);text-align:left}
.lt .set .f span{display:flex;font-size:11px;letter-spacing:.14em;text-transform:uppercase}
.lt .set .f span i{font-style:normal;padding:4px 9px;color:var(--dark_foreground);background:color-mix(in srgb,var(--foreground) 8%,transparent)}
.lt .set .f span i.on{color:var(--background);background:var(--accent)}
.lt .set .k{font-size:14px;color:var(--foreground)}
.lt .set .k div{position:relative;height:36px;touch-action:none}
.lt .set .k div::before{content:"";position:absolute;left:0;right:0;top:16px;height:4px;background:color-mix(in srgb,var(--foreground) 12%,transparent)}
.lt .set .k b{position:absolute;left:0;top:16px;height:4px;background:var(--accent)}
.lt .set .k u{position:absolute;top:10px;width:2px;height:16px;margin-left:-1px;background:var(--bright_foreground)}
.lt .set>button{height:44px;font-size:12px;letter-spacing:.14em;text-transform:uppercase;color:var(--foreground)}
.lt .msg{position:absolute;right:20px;bottom:20px;font-size:13px;color:var(--signal)}
`
const BATCH = 150
const MEDIA = /\.(png|jpe?g|gif|webp|avif|heic|svg|bmp|tiff?|raw|mp4|mkv|webm|mov|avi|m4v|mp3|flac|ogg|opus|wav|m4a|aac)$/i
const CODE = /\.(rs|c|h|cpp|hpp|py|js|ts|tsx|jsx|go|java|kt|swift|rb|lua|sh|zig|toml|json|ya?ml|html|css|sql|md|nix)$/i
const NET = 'trellis:net'
// The settings, as on the desktop (trellis/src/cfg.rs): switches, then sliders 0..1.
const FLAGS = [['files', 'files', true], ['groups', 'colour by kind', false], ['arrows', 'arrows', false]]
const KNOBS = [['fade', 'text fade threshold', 0.5], ['node', 'node size', 0.3], ['link', 'link thickness', 0.3],
  ['center', 'center force', 0.5], ['repel', 'repel force', 0.5], ['pull', 'link force', 0.5], ['dist', 'link distance', 0.4]]

export default (root, post) => {
  const h = (tag, cls, parent, text) => {
    const e = document.createElement(tag)
    if (cls) e.className = cls
    if (text) e.textContent = text
    parent?.append(e)
    return e
  }
  const send = s => post(new TextEncoder().encode(s))
  root.replaceChildren(h('style', '', null, CSS))
  const lt = h('div', 'lt', root), cv = h('canvas', '', lt), ctx = cv.getContext('2d')
  const head = h('header', '', lt)
  h('b', '', head, 'Trellis')
  const count = h('span', '', head)
  const setB = h('button', 'gl', head, 'Settings'), fitB = h('button', 'gl', head, 'Fit'), scanB = h('button', 'gl', head, 'Scan network')
  const card = h('div', 'card gl', lt), title = h('h4', '', card), path = h('p', '', card), err = h('p', 'err', card)
  const acts = h('div', '', card), openB = h('button', 'gl go', acts, 'Open on desktop'), closeB = h('button', 'gl', acts, 'Close')
  const msg = h('div', 'msg', lt)
  card.hidden = true

  // Settings: kept in this browser; a slider is 1x at its default, lo..hi across.
  const cfg = Object.assign(Object.fromEntries([...FLAGS, ...KNOBS].map(([k, , d]) => [k, d])),
    JSON.parse(localStorage.getItem('trellis.graph') || '{}'), { search: '' })
  const save = () => localStorage.setItem('trellis.graph', JSON.stringify({ ...cfg, search: undefined }))
  const scale = (k, lo, hi) => { const v = cfg[k], d = KNOBS.find(x => x[0] == k)[2]; return v < d ? lo + (1 - lo) * v / d : 1 + (hi - 1) * (v - d) / (1 - d) }
  const shows = x => x.kind != 'file' || (cfg.files && (!cfg.search || x.name.toLowerCase().includes(cfg.search.toLowerCase())))
  const set = h('div', 'set gl', lt)
  set.hidden = true
  // A switch: OFF and ON chips, the one that holds lit.
  const flag = k => {
    const b = h('button', 'f', set, FLAGS.find(x => x[0] == k)[1]), sw = h('span', '', b), off = h('i', '', sw, 'off'), on = h('i', '', sw, 'on')
    const paint = () => (on.classList.toggle('on', cfg[k]), off.classList.toggle('on', !cfg[k]))
    b.onclick = () => (cfg[k] = !cfg[k], paint(), save(), heat(0.3))
    paint()
  }
  // A slider: a track, its fill and a hairline knob; drag anywhere on it.
  const knob = k => {
    const w = h('div', 'k', set, KNOBS.find(x => x[0] == k)[1]), t = h('div', '', w), fill = h('b', '', t), th = h('u', '', t)
    const paint = () => fill.style.width = th.style.left = cfg[k] * 100 + '%'
    const go = e => {
      cfg[k] = Math.min(1, Math.max(0, (e.clientX - t.getBoundingClientRect().left) / t.clientWidth))
      paint(); ['center', 'repel', 'pull', 'dist'].includes(k) ? heat(0.3) : kick()
    }
    t.onpointerdown = e => (t.setPointerCapture(e.pointerId), go(e))
    t.onpointermove = e => t.hasPointerCapture(e.pointerId) && go(e)
    t.onpointerup = () => save()
    paint()
  }
  h('h5', '', set, 'Filters')
  const q = h('input', '', set)
  Object.assign(q, { type: 'text', placeholder: 'search files…' })
  q.oninput = () => (cfg.search = q.value, heat(0.1))
  flag('files')
  h('h5', '', set, 'Groups'); flag('groups')
  h('h5', '', set, 'Display'); flag('arrows'); ['fade', 'node', 'link'].forEach(knob)
  h('button', 'gl', set, 'Animate').onclick = () => {
    // Grow the graph again from the centre, each node from its folder.
    for (const x of n) { const p = n[x.parent], a = Math.random() * 6.283; x.x = (p?.x || 0) + Math.cos(a) * 4, x.y = (p?.y || 0) + Math.sin(a) * 4, x.vx = x.vy = 0 }
    alpha = 1, fit()
  }
  h('h5', '', set, 'Forces'); ['center', 'repel', 'pull', 'dist'].forEach(knob)
  setB.onclick = () => (set.hidden = !set.hidden, setB.classList.toggle('on', !set.hidden))

  let n = [], alpha = 1, cam = [0, 0], zoom = 1.1, sel = -1, raf = 0, busy = new Set(), finding = false
  const css = k => getComputedStyle(document.documentElement).getPropertyValue(k).trim() || '#888'
  let col = {}
  const theme = () => col = { bg: css('--background'), fg: css('--foreground'), dim: css('--dark_foreground'), text: css('--bright_foreground'), accent: css('--accent'), signal: css('--signal'), green: css('--green'), red: css('--red') }

  const add = (parent, name, url, kind, size = 0) => {
    const p = n[parent], gp = p && n[p.parent]
    let ox = 0, oy = 0
    if (p) { const dx = p.x - (gp?.x || 0), dy = p.y - (gp?.y || 0), l = Math.hypot(dx, dy) || 1; ox = dx / l * 14; oy = dy / l * 14; p.kids++ }
    const a = Math.random() * 6.283, r = 8 + Math.random() * 10
    n.push({ name, url, kind, parent, x: (p?.x || 0) + ox + Math.cos(a) * r, y: (p?.y || 0) + oy + Math.sin(a) * r, vx: 0, vy: 0, open: false, err: null, kids: 0, size,
      group: kind != 'file' ? '' : MEDIA.test(name) ? 'media' : CODE.test(name) ? 'code' : '', pin: false, rest: null })
    heat(0.6)
    return n.length - 1
  }
  const join = (u, name) => u.replace(/\/$/, '') + '/' + name
  const fill = (i, items) => {
    const rest = items.slice(BATCH)
    for (const [name, dir, size] of items.slice(0, BATCH)) add(i, name, join(n[i].url, name), dir ? 'dir' : 'file', size)
    if (rest.length) n[add(i, `+${rest.length} more`, '', 'more')].rest = rest
    n[i].open = true, n[i].err = null
  }
  // Drop the nodes `gone` picks and all under them; parents come before children.
  const prune = gone => {
    const map = new Array(n.length).fill(-1); let k = 0
    n.forEach((x, i) => { if (!(gone(i, x) || (x.parent >= 0 && map[x.parent] < 0))) map[i] = k++ })
    const old = n
    n = old.filter((_, i) => map[i] >= 0)
    n.forEach(x => { if (x.parent >= 0) x.parent = map[x.parent]; x.kids = 0 })
    n.forEach(x => { if (x.parent >= 0) n[x.parent].kids++ })
    sel = sel >= 0 ? map[sel] : -1
  }
  const close = i => { prune((_, x) => x.parent == i); n[i].open = false; heat(0.3) }
  const find = url => n.findIndex(x => x.url && x.url == url)
  const radius = x => x.kind == 'root' ? 9 : x.kind == 'net' || x.kind == 'place' ? 6.5 : x.kind == 'dir' ? Math.min(10, 3.5 + Math.sqrt(x.kids) * 0.7)
    : x.kind == 'more' ? 3.5 : 2.2 + Math.min(1.5, Math.log10(x.size + 1) / 4)
  const heat = a => { alpha = Math.max(alpha, a); kick() }

  // The same simulation as the desktop's (graph.rs): pairs push apart, links pull to length.
  const step = () => {
    const held = n.some(x => x.pin)
    if (alpha < 0.002 && !held) return false
    const repel = scale('repel', 0.1, 4), pull = Math.min(1.8, scale('pull', 0.1, 3)), dist = scale('dist', 0.3, 4), center = 0.015 * scale('center', 0, 4)
    const a = alpha, ch = n.map(x => repel * (60 + 3 * Math.min(x.kids, 40)))
    for (let i = 0; i < n.length; i++) {
      const p = n[i]; let fx = 0, fy = 0
      for (let j = i + 1; j < n.length; j++) {
        const q = n[j], dx = p.x - q.x, dy = p.y - q.y, l2 = Math.max(dx * dx + dy * dy, 1)
        if (l2 > 640000) continue
        const k = a * (ch[i] + ch[j]) * 0.5 / l2
        fx += dx * k, fy += dy * k, q.vx -= dx * k, q.vy -= dy * k
      }
      p.vx += fx, p.vy += fy
    }
    for (const t of n) {
      if (t.parent < 0) continue
      const s = n[t.parent]
      const len = dist * (t.kind == 'place' || t.kind == 'net' ? 70 : t.kind == 'dir' ? 40 + Math.sqrt(t.kids) * 5 : 34)
      const dx = t.x + t.vx - s.x - s.vx, dy = t.y + t.vy - s.y - s.vy, l = Math.hypot(dx, dy) || 1e-3
      const ds = s.kids + 1, dt = t.kids + 1, k = (l - len) / l * a * pull / Math.sqrt(Math.min(ds, dt)), b = ds / (ds + dt)
      t.vx -= dx * k * b, t.vy -= dy * k * b, s.vx += dx * k * (1 - b), s.vy += dy * k * (1 - b)
    }
    for (const x of n) {
      if (x.pin) { x.vx = x.vy = 0; continue }
      x.vx = (x.vx - x.x * center * a) * 0.6, x.vy = (x.vy - x.y * center * a) * 0.6
      x.x += x.vx, x.y += x.vy
    }
    alpha += ((held ? 0.25 : 0) - alpha) * 0.0228
    return true
  }

  let W = 0, H = 0, dpr = 1
  const size = () => {
    dpr = devicePixelRatio || 1
    W = cv.clientWidth, H = cv.clientHeight
    cv.width = W * dpr, cv.height = H * dpr
  }
  const scr = x => [(x.x - cam[0]) * zoom + W / 2, (x.y - cam[1]) * zoom + H / 2]
  const world = (sx, sy) => [cam[0] + (sx - W / 2) / zoom, cam[1] + (sy - H / 2) / zoom]
  const near = (i, j) => i == j || n[j].parent == i || n[i].parent == j

  const draw = () => {
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0)
    ctx.clearRect(0, 0, W, H)
    const lit = sel, dim = lit >= 0 ? 0.25 : 1, line = Math.max(0.6, 0.9 * scale('link', 0.3, 4))
    const r = x => Math.max(1.6, radius(x) * scale('node', 0.3, 3) * Math.pow(zoom, 0.7))
    for (const [i, x] of n.entries()) {
      if (x.parent < 0 || !shows(x)) continue
      const a = scr(n[x.parent]), b = scr(x), on = lit >= 0 && (i == lit || x.parent == lit)
      ctx.strokeStyle = ctx.fillStyle = on ? col.accent : col.fg
      ctx.globalAlpha = on ? 0.9 : 0.22 * dim
      ctx.lineWidth = on ? line * 1.6 : line
      ctx.beginPath(); ctx.moveTo(a[0], a[1]); ctx.lineTo(b[0], b[1]); ctx.stroke()
      const dx = b[0] - a[0], dy = b[1] - a[1], l = Math.hypot(dx, dy)
      if (cfg.arrows && l > 1) {
        // A head at the entry's end, pointing from the folder into it.
        const ux = dx / l, uy = dy / l, k = 3 + line * 2, tx = b[0] - ux * (r(x) + 1), ty = b[1] - uy * (r(x) + 1), bx = tx - ux * k * 1.6, by = ty - uy * k * 1.6
        ctx.beginPath(); ctx.moveTo(tx, ty); ctx.lineTo(bx - uy * k, by + ux * k); ctx.lineTo(bx + uy * k, by - ux * k); ctx.fill()
      }
    }
    for (const [i, x] of n.entries()) {
      if (!shows(x)) continue
      const [sx, sy] = scr(x)
      if (sx < -20 || sy < -20 || sx > W + 20 || sy > H + 20) continue
      const c = x.err ? col.red : busy.has(x.url) ? col.signal : x.kind == 'root' ? col.text : x.kind == 'net' ? col.signal
        : x.kind == 'more' ? col.dim : !cfg.groups ? col.fg : x.kind == 'place' || x.kind == 'dir' ? col.accent
        : x.group == 'media' ? col.signal : x.group == 'code' ? col.green : col.dim
      let a = (x.kind == 'dir' || x.kind == 'place') && !x.open ? 0.6 : 1
      if (lit >= 0 && !near(lit, i)) a *= dim
      ctx.globalAlpha = a
      ctx.fillStyle = i == lit ? col.accent : c
      ctx.beginPath(); ctx.arc(sx, sy, r(x), 0, 6.283); ctx.fill()
      if (x.kind == 'more') { ctx.fillStyle = col.bg; ctx.beginPath(); ctx.arc(sx, sy, Math.max(0.5, r(x) - 1.5), 0, 6.283); ctx.fill() }
      if (i == sel) {
        // Corner ticks, the kit's selection.
        const s = r(x) + 5, k = 4
        ctx.globalAlpha = 1; ctx.fillStyle = col.accent
        for (const [cx, cy, dx, dy] of [[-1, -1, 1, 1], [1, -1, -1, 1], [-1, 1, 1, -1], [1, 1, -1, -1]]) {
          const px = sx + cx * s, py = sy + cy * s
          ctx.fillRect(dx > 0 ? px : px - k, py - (dy > 0 ? 0 : 1), k, 1)
          ctx.fillRect(px - (dx > 0 ? 0 : 1), dy > 0 ? py : py - k, 1, k)
        }
      }
    }
    const fade = (at, span) => Math.min(1, Math.max(0, (zoom - at) / span))
    ctx.font = `${Math.round(11 * Math.min(1.4, Math.max(0.9, Math.sqrt(zoom))))}px Mono, monospace`
    ctx.textAlign = 'center'
    const at = 0.25 + 1.6 * cfg.fade
    for (const [i, x] of n.entries()) {
      if (!shows(x)) continue
      let a = x.kind == 'root' || x.kind == 'net' || x.kind == 'place' ? 1 : x.kind == 'file' ? fade(at, 0.45) : fade(at - 0.5, 0.35)
      if (lit >= 0) a = near(lit, i) ? 1 : a * dim
      if (a < 0.05) continue
      const [sx, sy] = scr(x)
      if (sx < -200 || sy < -40 || sx > W + 200 || sy > H + 40) continue
      ctx.globalAlpha = a
      ctx.fillStyle = i == lit ? col.text : col.fg
      ctx.fillText(x.name.slice(0, 40), sx, sy + r(x) + 13)
    }
    ctx.globalAlpha = 1
    const dirs = n.filter(x => x.kind == 'dir' || x.kind == 'place').length, files = n.filter(x => x.kind == 'file').length
    count.textContent = `${dirs} folders · ${files} files`
    scanB.classList.toggle('on', finding)
  }

  // Frames only while something moves: the layout settling, a drag, a glide.
  let goal = null
  const frame = () => {
    raf = 0
    let moving = step()
    if (goal) {
      const k = 0.18
      cam = [cam[0] + (goal[0] - cam[0]) * k, cam[1] + (goal[1] - cam[1]) * k]; zoom += (goal[2] - zoom) * k
      if (Math.abs(goal[2] - zoom) < 0.002 && Math.hypot(goal[0] - cam[0], goal[1] - cam[1]) < 0.5) goal = null
      moving = true
    }
    draw()
    if (moving) kick()
  }
  const kick = () => { raf ||= requestAnimationFrame(frame) }
  const fit = () => {
    if (!n.length) return
    const xs = n.map(x => x.x), ys = n.map(x => x.y)
    const [x0, x1, y0, y1] = [Math.min(...xs), Math.max(...xs), Math.min(...ys), Math.max(...ys)]
    goal = [(x0 + x1) / 2, (y0 + y1) / 2, Math.min(2.5, Math.max(0.2, Math.min(W * 0.8 / Math.max(1, x1 - x0), H * 0.7 / Math.max(1, y1 - y0))))]
    kick()
  }
  const bytes = b => b < 1000 ? `${b} B` : b < 1e6 ? `${(b / 1e3).toFixed(1)} KB` : b < 1e9 ? `${(b / 1e6).toFixed(1)} MB` : `${(b / 1e9).toFixed(1)} GB`
  const show = () => {
    const x = n[sel]
    card.hidden = !x
    if (!x) return
    title.textContent = x.name
    path.textContent = x.kind == 'file' ? `${x.url} · ${bytes(x.size)}` : x.kind == 'net' ? 'Shares found nearby and saved on the desktop' : x.url
    err.textContent = x.err || ''
    err.hidden = !x.err
    openB.hidden = !(x.kind == 'file' || ((x.kind == 'dir' || x.kind == 'place') && !x.url.includes('://')))
    closeB.hidden = !x.open
  }
  const activate = i => {
    sel = i
    const x = n[i]
    msg.textContent = ''
    if (x.kind == 'more') { const p = x.parent, rest = x.rest; prune(j => j == i); fill(p, rest); sel = p }
    else if (x.kind == 'root') fit()
    else if (x.kind == 'net') send('find')
    else if ((x.kind == 'dir' || x.kind == 'place') && x.open) close(i)
    else if (x.kind == 'dir' || x.kind == 'place') { x.err = null; busy.add(x.url); send('ls ' + x.url) }
    show(); kick()
  }
  openB.onclick = () => n[sel] && (send('open ' + n[sel].url), msg.textContent = `Opening ${n[sel].name} on the desktop…`)
  closeB.onclick = () => sel >= 0 && (close(sel), show())
  fitB.onclick = fit
  scanB.onclick = () => (finding = true, send('find'), kick())

  // Touch: one finger drags a node or pans; two pinch. A tap (no move) activates.
  const pts = new Map(); let drag = -1, moved = false, pinch = null, start = null
  const at = (sx, sy) => {
    const [wx, wy] = world(sx, sy); let best = -1, bd = 14 / zoom
    n.forEach((x, i) => { if (!shows(x)) return; const d = Math.hypot(x.x - wx, x.y - wy) - radius(x); if (d < bd) bd = d, best = i })
    return best
  }
  const local = e => { const r = cv.getBoundingClientRect(); return [e.clientX - r.left, e.clientY - r.top] }
  cv.onpointerdown = e => {
    e.stopPropagation()
    cv.setPointerCapture(e.pointerId)
    pts.set(e.pointerId, local(e))
    if (pts.size == 2) {
      const [a, b] = [...pts.values()]
      pinch = { d: Math.hypot(a[0] - b[0], a[1] - b[1]), z: zoom, mid: world((a[0] + b[0]) / 2, (a[1] + b[1]) / 2) }
      if (drag >= 0) n[drag].pin = false
      drag = -1, moved = true
      return
    }
    const p = local(e)
    start = { p, cam: [...cam] }, moved = false, goal = null
    drag = at(...p)
  }
  cv.onpointermove = e => {
    if (!pts.has(e.pointerId)) return
    const p = local(e)
    pts.set(e.pointerId, p)
    if (pinch && pts.size == 2) {
      const [a, b] = [...pts.values()], m = [(a[0] + b[0]) / 2, (a[1] + b[1]) / 2]
      zoom = Math.min(5, Math.max(0.12, pinch.z * Math.hypot(a[0] - b[0], a[1] - b[1]) / pinch.d))
      cam = [pinch.mid[0] - (m[0] - W / 2) / zoom, pinch.mid[1] - (m[1] - H / 2) / zoom]
      return kick()
    }
    if (!start) return
    moved ||= Math.hypot(p[0] - start.p[0], p[1] - start.p[1]) > 8
    if (!moved) return
    if (drag >= 0) { const [wx, wy] = world(...p); Object.assign(n[drag], { x: wx, y: wy, pin: true }); heat(0.3) }
    else { cam = [start.cam[0] - (p[0] - start.p[0]) / zoom, start.cam[1] - (p[1] - start.p[1]) / zoom]; kick() }
  }
  cv.onpointerup = cv.onpointercancel = e => {
    pts.delete(e.pointerId)
    if (pts.size) return
    if (drag >= 0 && n[drag]) n[drag].pin = false
    if (!moved && start) {
      if (drag >= 0) activate(drag)
      else (sel = -1, show(), kick())
    }
    drag = -1, pinch = null, start = null
  }
  cv.onwheel = e => {
    e.preventDefault()
    const p = local(e), w = world(...p)
    zoom = Math.min(5, Math.max(0.12, zoom * Math.pow(1.0015, -e.deltaY)))
    cam = [w[0] - (p[0] - W / 2) / zoom, w[1] - (p[1] - H / 2) / zoom]
    goal = null, kick()
  }
  const ro = new ResizeObserver(() => (size(), kick()))
  ro.observe(cv)
  theme()

  const recv = data => {
    const m = JSON.parse(new TextDecoder().decode(data))
    theme()
    if (m.roots && !n.length) {
      add(-1, m.roots.host || 'This machine', '', 'root')
      for (const [name, url] of m.roots.places) add(0, name, url, 'place')
      const net = add(0, 'Network', NET, 'net')
      for (const [name, url] of m.roots.shares) add(net, name, url, 'place')
      const home = n[1]?.url
      if (home) busy.add(home), send('ls ' + home)
      finding = true, send('find')
    } else if (m.ls) {
      busy.delete(m.ls)
      const i = find(m.ls)
      if (i < 0) return
      if (m.err) n[i].err = m.err, msg.textContent = `${n[i].name}: ${m.err}`
      else if (!n[i].open) fill(i, m.items)
      if (i == sel) show()
    } else if (m.found) {
      finding = false
      const net = find(NET), host = u => u.split('://')[1]?.split('/')[0].split('@').pop()
      let added = 0
      for (const [name, url] of m.found) {
        if (net < 0 || find(url) >= 0 || n.some(x => x.url.includes('://') && host(x.url) == host(url))) continue
        add(net, `${name} · ${url.split(':')[0]}`, url, 'place'), added++
      }
      msg.textContent = added ? `${added} share${added == 1 ? '' : 's'} found on the network` : ''
    } else if ('open' in m && m.err) msg.textContent = m.err
    kick()
  }
  recv.stop = () => (cancelAnimationFrame(raf), ro.disconnect())
  return recv
}
