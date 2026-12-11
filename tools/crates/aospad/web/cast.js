// The cast tab: record and go live from the tablet, mark moments, watch the
// stream's health. Wire format: aoscast's state line (tools/crates/aoscast),
// commands out as text (`toggle record`, `mark`, `scene Talk`, `clips`, `set bitrate 6000`).
const CSS = `
.ca{flex:1;min-height:0;display:flex;gap:28px;padding:8px 20px 20px}
.side{width:360px;flex:none;display:flex;flex-direction:column;gap:3px}
.side h2{font-size:72px;font-weight:200;letter-spacing:-.04em;font-variant-numeric:tabular-nums;color:var(--bright_foreground)}
.side h3{font-size:13px;letter-spacing:.14em;text-transform:uppercase;color:var(--dark_foreground);margin:2px 0 16px}
.side p{color:var(--dark_foreground);font-size:15px;line-height:1.45;margin:10px 0;overflow-wrap:anywhere}
.side p.err{color:var(--red)}
.side button{height:64px;padding:0 18px;text-align:left;font-size:15px;letter-spacing:.14em;text-transform:uppercase;color:var(--foreground)}
.side button.on{background:var(--accent);color:var(--background)}
.side button.rec.on{background:var(--red)}
.side button[disabled]{opacity:.4}
.main{flex:1;min-width:0;display:flex;flex-direction:column;gap:3px;overflow-y:auto;touch-action:pan-y}
.row{display:grid;grid-template-columns:140px 1fr auto;align-items:center;gap:18px;min-height:60px;padding:0 18px;background:var(--dark_background)}
.row b{font-size:13px;font-weight:400;letter-spacing:.14em;text-transform:uppercase;color:var(--dark_foreground)}
.row span{font-size:16px;color:var(--bright_foreground);white-space:nowrap;overflow:hidden;text-overflow:ellipsis}
.row i{font-style:normal;font-size:14px;color:var(--foreground);font-variant-numeric:tabular-nums}
.mt{height:10px;background:color-mix(in srgb,var(--foreground) 12%,transparent);-webkit-mask:repeating-linear-gradient(90deg,#000 0 6px,transparent 6px 8px);mask:repeating-linear-gradient(90deg,#000 0 6px,transparent 6px 8px)}
.mt>div{height:100%;width:0;background:var(--accent);transition:width .4s var(--spring)}
.mt.warn>div{background:var(--signal,var(--yellow))}
.seg{display:flex;gap:3px}
.seg button{height:44px;min-width:64px;padding:0 12px;font-size:14px;color:var(--foreground)}
.seg button.on{background:var(--accent);color:var(--background)}
.deck{display:grid;grid-template-columns:repeat(auto-fill,minmax(180px,1fr));gap:3px;margin-bottom:12px}
.deck button{height:96px;padding:12px 18px;text-align:left;align-content:end;font-size:15px;letter-spacing:.14em;text-transform:uppercase;color:var(--foreground)}
.deck button.on{background:var(--accent);color:var(--background)}
.deck button[disabled]{opacity:.4}
`
const BITRATES = [3000, 6000, 8000, 12000, 20000]
const FPS = [30, 60]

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
  const ca = h('div', 'ca', root), side = h('div', 'side', ca), main = h('div', 'main', ca)
  const clock = h('h2', '', side, '00:00'), what = h('h3', '', side, 'Ready')
  const rec = h('button', 'gl rec', side, 'Record'), live = h('button', 'gl', side, 'Go live')
  const mark = h('button', 'gl', side, 'Mark this moment')
  const clips = h('button', 'gl', side, 'Cut highlights')
  const note = h('p', '', side)
  rec.onclick = () => send('toggle record')
  live.onclick = () => send('toggle stream')
  mark.onclick = () => send('mark')
  clips.onclick = () => send('clips')

  const row = (label, el) => {
    const r = h('div', 'row', main)
    h('b', '', r, label)
    r.append(el)
    return [r, h('i', '', r)]
  }
  // Scenes as a deck of big buttons: tap one to glide to it.
  const deck = h('div', 'deck', main)
  let names = ''
  const meter = () => { const m = h('div', 'mt'); h('div', '', m); return m }
  const rate = meter(), [, rateN] = row('Stream', rate)
  const drop = meter(), [, dropN] = row('Dropped', drop)
  const enc = h('span'), [, encN] = row('Encoder', enc)
  const file = h('span'), [, sizeN] = row('Recording', file)
  const server = h('span'), [, ] = row('Server', server)
  const seg = (vals, key, fmt) => {
    const s = h('div', 'seg')
    const bs = vals.map(v => { const b = h('button', 'gl', s, fmt(v)); b.onclick = () => send(`set ${key} ${v}`); return b })
    return [s, v => bs.forEach((b, i) => b.classList.toggle('on', vals[i] == v))]
  }
  const [bsel, bon] = seg(BITRATES, 'bitrate', v => `${v / 1000}M`); row('Bitrate', bsel)
  const [fsel, fon] = seg(FPS, 'fps', v => `${v}`); row('Frame rate', fsel)

  const mmss = s => {
    const p = n => String(n).padStart(2, '0')
    return s >= 3600 ? `${s / 3600 | 0}:${p(s / 60 % 60 | 0)}:${p(s % 60)}` : `${p(s / 60 | 0)}:${p(s % 60)}`
  }
  send('status')

  return data => {
    const j = JSON.parse(new TextDecoder().decode(data))
    const s = j.state
    if (!s) return
    const t = Math.max(s.rec ?? 0, s.live ?? 0)
    clock.textContent = mmss(t)
    what.textContent = s.picking ? 'Pick a screen on the desktop'
      : s.stopping ? 'Finishing'
      : s.rec != null && s.live != null ? 'Recording · live'
      : s.rec != null ? 'Recording' : s.live != null ? 'Live' : 'Ready'
    rec.classList.toggle('on', s.rec != null)
    rec.textContent = s.rec != null ? 'Stop recording' : 'Record'
    live.classList.toggle('on', s.live != null)
    live.textContent = s.live != null ? 'End stream' : 'Go live'
    live.disabled = !s.server
    mark.disabled = s.rec == null
    note.className = s.err ? 'err' : ''
    note.textContent = s.err || (s.server ? '' : 'Set a server to go live: aoscast set server rtmp://… then aoscast key')
    rate.firstChild.style.width = `${Math.min(100, s.kbps / s.bitrate * 100)}%`
    rateN.textContent = s.live != null ? `${(s.kbps / 1000).toFixed(1)} Mb/s` : ''
    drop.classList.toggle('warn', s.drops > 0)
    drop.firstChild.style.width = `${Math.min(100, s.drops * 10)}%`
    dropN.textContent = s.live != null ? String(s.drops) : ''
    enc.textContent = { nvenc: 'NVIDIA NVENC', vaapi: 'VA-API', x264: 'x264 (CPU)' }[s.enc] || 'Picked when you start'
    encN.textContent = ''
    file.textContent = s.file ? s.file.split('/').pop() : '~/Videos/Cast'
    sizeN.textContent = s.rec != null ? `${s.mb} MB${s.marks ? ` · ${s.marks} marks` : ''}` : ''
    server.textContent = s.server || 'None'
    bon(s.bitrate), fon(s.fps)
    if (s.scenes.join('\n') != names) {
      names = s.scenes.join('\n')
      deck.replaceChildren(...s.scenes.map(n => { const b = h('button', 'gl'); b.textContent = n; b.onclick = () => send(`scene ${n}`); return b }))
      deck.hidden = s.scenes.length < 2
    }
    const on = s.rec != null || s.live != null
    for (const b of deck.children) b.classList.toggle('on', b.textContent == s.scene), b.disabled = !on
  }
}
