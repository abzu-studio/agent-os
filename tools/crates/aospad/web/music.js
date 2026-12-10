// The music tab: YouTube Music through aosmusic. Wire format: src/music.rs
// (text commands out, aosmusic's JSON lines in). Left: what's playing, with
// seek, transport, like and volume. Right: search, your likes, up next.
const CSS = `
.mu{flex:1;min-height:0;display:flex;gap:32px;padding:8px 20px 20px}
.np{width:380px;flex:none;display:flex;flex-direction:column;gap:14px}
.art{position:relative;aspect-ratio:1;background:var(--dark_background) center/cover no-repeat}
.art b{position:absolute;inset:0;display:flex;align-items:center;justify-content:center;padding:30px;text-align:center;font-size:15px;color:var(--dark_foreground)}
.art.has b{display:none}
.art.vid{background-size:auto 134%}
.art i{position:absolute;top:12px;left:12px;padding:4px 8px;font-style:normal;font-size:12px;font-weight:700;background:var(--yellow);color:var(--background)}
.np h2{font-size:26px;font-weight:600;line-height:1.15;color:var(--bright_foreground);max-height:2.3em;overflow:hidden}
.np .by{margin-top:-8px;font-size:16px;color:var(--accent);white-space:nowrap;overflow:hidden;text-overflow:ellipsis}
.sk{position:relative;height:28px;touch-action:none}
.sk::before{content:"";position:absolute;inset:13px 0;background:var(--muted)}
.sk i{position:absolute;left:0;top:12px;height:4px;background:var(--accent);box-shadow:0 0 12px var(--accent)}
.sk u{top:5px;width:34px;height:18px;margin-left:-17px}
.tm{display:flex;justify-content:space-between;margin-top:-10px;color:var(--dark_foreground)}
.tp{display:grid;grid-template-columns:1fr 1.4fr 1fr 1fr;gap:3px}
.tp button{height:64px;display:flex;align-items:center;justify-content:center;background:var(--dark_background);color:var(--bright_foreground)}
.tp button svg{width:26px;height:26px;fill:currentColor}
.tp .pp{background:var(--accent);color:var(--background)}
.tp .lk.on{color:var(--red)}
.vo{display:flex;align-items:center;gap:12px;color:var(--dark_foreground)}
.vo .sk{flex:1}
.skip{height:44px;background:var(--yellow);color:var(--background);font-weight:700}
.side{flex:1;min-width:0;display:flex;flex-direction:column}
.tabs{display:flex;gap:2px;height:52px;flex:none}
.tabs input{flex:1;min-width:0;padding:0 16px;font-size:18px;background:var(--dark_background);color:var(--bright_foreground);user-select:text;-webkit-user-select:text;touch-action:auto}
.tabs input::placeholder{color:var(--dark_foreground)}
.tabs button{padding:0 18px;font-size:15px;background:var(--dark_background);color:var(--dark_foreground)}
.tabs button.on{color:var(--bright_foreground);box-shadow:inset 0 -2px var(--accent)}
.ls{flex:1;min-height:0;overflow-y:auto;margin-top:8px}
.ls,.ls *{touch-action:pan-y}
.ls button{display:grid;grid-template-columns:52px 1fr auto;align-items:center;gap:14px;width:100%;height:64px;padding-right:16px;text-align:left;box-shadow:inset 0 -1px var(--dark_background)}
.ls img{width:52px;height:52px;object-fit:cover;background:var(--dark_background)}
.ls span{min-width:0;display:flex;flex-direction:column;gap:3px}
.ls b,.ls small{white-space:nowrap;overflow:hidden;text-overflow:ellipsis}
.ls b{font-size:16px;font-weight:500;color:var(--bright_foreground)}
.ls small{font-size:13px;color:var(--dark_foreground)}
.ls em{font-style:normal;color:var(--dark_foreground)}
.ls button.on b{color:var(--accent)}
.ls p{padding:40px 8px;font-size:15px;color:var(--dark_foreground)}
`
const ICON = {
  prev: 'M6 5h3v14H6zM10 12l9-7v14z',
  play: 'M7 4l13 8-13 8z',
  pause: 'M6 4h4v16H6zM14 4h4v16h-4z',
  next: 'M15 5h3v14h-3zM14 12L5 19V5z',
  like: 'M12 21l-1.5-1.3C5 15 2 12.2 2 8.6 2 5.6 4.4 3.3 7.3 3.3c1.7 0 3.4.8 4.7 2.1 1.3-1.3 3-2.1 4.7-2.1 2.9 0 5.3 2.3 5.3 5.3 0 3.6-3 6.4-8.5 11.1z',
}

export default (root, post) => {
  const h = (tag, cls, parent, text) => {
    const e = document.createElement(tag)
    if (cls) e.className = cls
    if (tag == 'button' && !/^(nm|sub|t$)/.test(cls)) e.classList.add('gl')
    if (text != null) e.textContent = text
    parent?.append(e)
    return e
  }
  const send = s => post(new TextEncoder().encode(s))
  const svg = d => `<svg viewBox="0 0 24 24"><path d="${d}"/></svg>`
  const clock = s => (s = Math.max(0, Math.floor(s || 0)), `${Math.floor(s / 60)}:${String(s % 60).padStart(2, '0')}`)
  root.replaceChildren(h('style', '', null, CSS))
  const mu = h('div', 'mu', root), np = h('div', 'np', mu), side = h('div', 'side', mu)

  // Now playing
  const art = h('div', 'art', np), artMsg = h('b', '', art), ad = h('i', '', art, 'Ad')
  const title = h('h2', '', np), by = h('div', 'by', np)
  // A bar you drag along; `done` gets the 0-1 position on release.
  const bar = (parent, done, during) => {
    const b = h('div', 'sk', parent), fill = h('i', '', b), th = h('u', 'th', b)
    let dragging = false
    const at = e => Math.min(1, Math.max(0, (e.clientX - b.getBoundingClientRect().left) / b.clientWidth))
    b.onpointerdown = e => (b.setPointerCapture(e.pointerId), dragging = true, b.classList.add('held'), set(at(e)), during?.(at(e)))
    b.onpointermove = e => dragging && (set(at(e)), during?.(at(e)))
    b.onpointerup = e => dragging && (dragging = false, b.classList.remove('held'), done(at(e)))
    b.onlostpointercapture = () => (dragging = false, b.classList.remove('held'))
    const set = f => (fill.style.width = f * 100 + '%', th.style.left = `calc(${f} * (100% - 34px) + 17px)`)
    return { set: f => dragging || set(f) }
  }
  let st = null, seen = 0
  const seek = bar(np, f => st && (send(`seek ${Math.round(f * st.dur)}`), st.pos = f * st.dur, seen = performance.now()))
  const tm = h('div', 'tm', np), cur = h('span', '', tm), len = h('span', '', tm)
  const tp = h('div', 'tp', np)
  const btn = (cls, icon, cmd) => {
    const b = h('button', cls, tp)
    b.innerHTML = svg(ICON[icon])
    b.onclick = () => send(cmd)
    return b
  }
  btn('', 'prev', 'prev')
  const pp = btn('pp', 'play', 'toggle')
  btn('', 'next', 'next')
  const lk = btn('lk', 'like', 'like')
  const skip = h('button', 'skip', np, 'Skip ad')
  skip.onclick = () => send('skip')
  const vo = h('div', 'vo', np)
  h('span', '', vo, 'Volume')
  let lastVol = 0
  const vol = bar(vo, f => send(`vol ${Math.round(f * 100)}`), f => {
    if (performance.now() - lastVol > 120) lastVol = performance.now(), send(`vol ${Math.round(f * 100)}`)
  })

  // Search, likes, up next
  const tabs = h('div', 'tabs', side), q = h('input', '', tabs), ls = h('div', 'ls', side)
  q.type = 'search', q.placeholder = 'Search YouTube Music', q.enterKeyHint = 'search'
  const lists = { search: null, likes: null }
  let view = 'search', busy = ''
  const tab = (name, label) => {
    const b = h('button', '', tabs, label)
    b.onclick = () => {
      view = name
      if (name == 'likes') busy = 'likes', send('likes')
      draw()
    }
    return [name, b]
  }
  const tabBtns = [tab('search', 'Results'), tab('likes', 'Likes'), tab('next', 'Up next')]
  q.onkeydown = e => {
    if (e.key != 'Enter' || !q.value.trim()) return
    send(`search ${q.value.trim().replace(/\s+/g, ' ')}`)
    view = busy = 'search', q.blur(), draw()
  }
  const row = (t, i, play) => {
    const b = h('button', st?.id && t.id == st.id ? 'on' : '', ls)
    b.classList.remove('gl')
    const img = h('img', '', b)
    img.loading = 'lazy'
    const src = t.art || t.id && `https://i.ytimg.com/vi/${t.id}/default.jpg`
    if (src) img.src = src
    const s = h('span', '', b)
    h('b', '', s, t.title)
    h('small', '', s, t.by)
    h('em', '', b, t.dur || '')
    b.onclick = () => send(play(t, i))
  }
  const draw = () => {
    for (const [n, b] of tabBtns) b.classList.toggle('on', n == view)
    ls.replaceChildren()
    const note = s => h('p', '', ls, s)
    if (view == 'next') {
      const up = st?.next || []
      if (!up.length) return note('Nothing queued yet. Play a song and YouTube Music fills this.')
      return up.forEach((t, i) => row(t, i, () => `up ${i}`))
    }
    const l = lists[view]
    if (busy == view) return note(view == 'search' ? 'Searching…' : 'Loading your likes…')
    if (!l) return note(view == 'search' ? 'Search for a song, an artist or an album.' : '')
    if (!l.length) return note(view == 'search' ? 'No songs found.' : 'No likes here. Sign in once on the desktop: aosmusic login')
    l.forEach((t, i) => row(t, i, t => view == 'likes' ? `play ${t.id} LM` : `play ${t.id}`))
  }

  const paint = () => {
    const on = !!st
    art.classList.toggle('has', on)
    art.style.backgroundImage = on ? `url("${st.art}")` : ''
    art.classList.toggle('vid', on && st.art.includes('ytimg'))
    artMsg.textContent = 'Nothing playing. Search on the right, or press Super+Y on the desktop.'
    ad.style.display = skip.style.display = on && st.ad ? '' : 'none'
    title.textContent = on ? st.title : 'YouTube Music'
    by.textContent = on ? st.by : ''
    pp.innerHTML = svg(ICON[on && st.playing ? 'pause' : 'play'])
    lk.classList.toggle('on', on && st.liked)
    vol.set(on ? st.vol / 100 : 0)
    tick()
  }
  // The position moves between updates on its own while playing.
  const tick = () => {
    const pos = st ? Math.min(st.dur, st.pos + (st.playing ? (performance.now() - seen) / 1000 : 0)) : 0
    seek.set(st?.dur ? pos / st.dur : 0)
    cur.textContent = clock(pos), len.textContent = clock(st?.dur)
  }
  const timer = setInterval(() => root.isConnected ? tick() : clearInterval(timer), 250)
  draw(), paint()

  return data => {
    const m = JSON.parse(new TextDecoder().decode(data))
    if ('state' in m) {
      const was = st?.id + JSON.stringify(st?.next)
      st = m.state, seen = performance.now()
      paint()
      if (st?.id + JSON.stringify(st?.next) != was) draw()
    } else if (m.list) {
      lists[m.list] = m.items
      if (busy == m.list) busy = ''
      if (view == m.list) draw()
    } else if (m.err) {
      busy = '', draw(), h('p', '', ls, m.err)
    }
  }
}
