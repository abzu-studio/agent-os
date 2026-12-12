// The music tab: YouTube Music through aosmusic. Wire format: src/music.rs
// (text commands out, aosmusic's JSON lines in). Left: what's playing, with
// seek, transport, like, dislike and volume. Right: search, your home feed,
// Explore (charts, new releases), library, history and likes (your account's
// once signed in), an opened album or playlist, lyrics that follow the song,
// and Up next, which you can reorder (play next, remove, shuffle, clear).
const CSS = `
.mu{flex:1;min-height:0;display:flex;gap:32px;padding:8px 20px 20px}
.np{width:380px;flex:none;display:flex;flex-direction:column;gap:14px}
.art{position:relative;aspect-ratio:1;background:var(--dark_background) center/cover no-repeat}
.art b{position:absolute;inset:0;display:flex;align-items:center;justify-content:center;padding:30px;text-align:center;font-size:15px;color:var(--dark_foreground)}
.art.has b{display:none}
.art.vid{background-size:auto 134%}
.np h2{font-size:26px;font-weight:600;line-height:1.15;color:var(--bright_foreground);max-height:2.3em;overflow:hidden}
.np .by{margin-top:-8px;font-size:16px;color:var(--accent);white-space:nowrap;overflow:hidden;text-overflow:ellipsis}
.sk{position:relative;height:28px;touch-action:none}
.sk::before{content:"";position:absolute;inset:13px 0;background:var(--muted)}
.sk i{position:absolute;left:0;top:12px;height:4px;background:var(--grad)}
.sk u{top:10px;width:2px;height:8px;margin-left:-1px}
.tm{display:flex;justify-content:space-between;margin-top:-10px;color:var(--dark_foreground)}
.tp{display:grid;grid-template-columns:1fr 1.4fr 1fr 1fr 1fr;gap:3px}
.tp button{height:64px;display:flex;align-items:center;justify-content:center;background:var(--dark_background);color:var(--bright_foreground)}
.tp button svg{width:26px;height:26px;fill:currentColor}
.tp .pp{background:var(--accent);color:var(--background)}
.tp .lk.on{color:var(--red)}
.tp .dl svg{transform:rotate(180deg)}
.vo{display:flex;align-items:center;gap:12px;color:var(--dark_foreground)}
.vo .sk{flex:1}
.side{flex:1;min-width:0;display:flex;flex-direction:column}
.tabs{display:flex;gap:2px;height:52px;flex:none}
.tabs input{flex:1;min-width:0;padding:0 16px;font-size:18px;background:var(--dark_background);color:var(--bright_foreground);user-select:text;-webkit-user-select:text;touch-action:auto}
.tabs input::placeholder{color:var(--dark_foreground)}
.tabs button{padding:0 18px;font-size:15px;background:var(--dark_background);color:var(--dark_foreground)}
.tabs button.on{color:var(--bright_foreground);background:var(--selection)}
.ls{flex:1;min-height:0;overflow-y:auto;margin-top:8px;contain:inline-size}
.ls,.ls *{touch-action:pan-y}
.ls button{display:grid;grid-template-columns:52px 1fr auto auto;align-items:center;gap:14px;width:100%;height:64px;padding-right:4px;text-align:left}
.ls button i{width:48px;height:48px;display:flex;align-items:center;justify-content:center;font-style:normal;font-size:22px;color:var(--dark_foreground)}
.ls button i:active{color:var(--accent)}
.ls img{width:52px;height:52px;object-fit:cover;background:var(--dark_background)}
.ls span{min-width:0;display:flex;flex-direction:column;gap:3px}
.ls b,.ls small{white-space:nowrap;overflow:hidden;text-overflow:ellipsis}
.ls b{font-size:16px;font-weight:500;color:var(--bright_foreground)}
.ls small{font-size:13px;color:var(--dark_foreground)}
.ls em{font-style:normal;color:var(--dark_foreground)}
.ls button.on b{color:var(--accent)}
.ls p{padding:40px 8px;font-size:15px;line-height:1.5;color:var(--dark_foreground)}
.ls h3{margin:18px 0 10px;font-size:19px;font-weight:600;color:var(--bright_foreground)}
.ls h3:first-child{margin-top:4px}
.rw{display:flex;gap:14px;overflow-x:auto;padding-bottom:6px;scrollbar-width:none}
.rw,.rw *{touch-action:pan-x pan-y}
.gd{display:grid;grid-template-columns:repeat(auto-fill,minmax(170px,1fr));gap:18px 14px}
.ls .cd{display:flex;flex-direction:column;gap:4px;width:170px;height:auto;padding:0;flex:none}
.gd .cd{width:auto}
.cd img{width:100%;height:auto;aspect-ratio:1}
.cd b,.cd small{width:100%}
.ls .hd{display:flex;align-items:center;gap:12px;margin-bottom:6px}
.ls .hd h3{margin:0;flex:1;min-width:0;white-space:nowrap;overflow:hidden;text-overflow:ellipsis}
.ls .act{width:auto;height:48px;padding:0 20px;display:inline-flex;font-size:15px;color:var(--bright_foreground)}
.ly{padding:8px 4px 40vh}
.ly p{padding:7px 0;font-size:22px;line-height:1.3;color:var(--dark_foreground);transition:color .2s}
.ly p.on{color:var(--bright_foreground)}
.ly pre{white-space:pre-wrap;font:inherit;font-size:18px;line-height:1.6;color:var(--foreground)}
`
const ICON = {
  prev: 'M6 5h3v14H6zM10 12l9-7v14z',
  play: 'M7 4l13 8-13 8z',
  pause: 'M6 4h4v16H6zM14 4h4v16h-4z',
  next: 'M15 5h3v14h-3zM14 12L5 19V5z',
  like: 'M12 21l-1.5-1.3C5 15 2 12.2 2 8.6 2 5.6 4.4 3.3 7.3 3.3c1.7 0 3.4.8 4.7 2.1 1.3-1.3 3-2.1 4.7-2.1 2.9 0 5.3 2.3 5.3 5.3 0 3.6-3 6.4-8.5 11.1z',
  thumb: 'M2 21h4V9H2zm20-11a2 2 0 0 0-2-2h-6.3l1-4.6v-.3c0-.4-.2-.8-.4-1.1L13.2 1 6.6 7.6C6.2 8 6 8.5 6 9v10a2 2 0 0 0 2 2h9c.8 0 1.5-.5 1.8-1.2l3-7.1c.1-.2.2-.5.2-.7z',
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
  const art = h('div', 'art', np), artMsg = h('b', '', art)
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
    const set = f => (fill.style.width = f * 100 + '%', th.style.left = f * 100 + '%')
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
  btn('dl', 'thumb', 'dislike').ariaLabel = 'Dislike: skip it, never again'
  const vo = h('div', 'vo', np)
  h('span', '', vo, 'Volume')
  let lastVol = 0
  const vol = bar(vo, f => send(`vol ${Math.round(f * 100)}`), f => {
    if (performance.now() - lastVol > 120) lastVol = performance.now(), send(`vol ${Math.round(f * 100)}`)
  })

  // Search, the feeds, library, likes, lyrics, an opened list, up next
  const tabs = h('div', 'tabs', side), q = h('input', '', tabs), ls = h('div', 'ls', side)
  q.type = 'search', q.placeholder = 'Search YouTube Music', q.enterKeyHint = 'search'
  const lists = {}, ask = { home: 'home', explore: 'explore', library: 'library', likes: 'likes', history: 'history' }
  let view = 'home', busy = '', back = 'home', lyr = null, lyrLine = -1
  const get = name => (busy = name, send(ask[name]))
  // The feeds are fetched once (the desktop keeps them fresh); the rest each time.
  const fresh = name => !(name == 'home' || name == 'explore') || !lists[name]
  const tab = (name, label) => {
    const b = h('button', '', tabs, label)
    b.onclick = () => {
      view = name
      if (ask[name] && fresh(name) && (name != 'library' || st?.account)) get(name)
      if (name == 'lyrics') wantLyrics()
      draw()
    }
    return [name, b]
  }
  const tabBtns = [tab('home', 'Home'), tab('explore', 'Explore'), tab('library', 'Library'), tab('likes', 'Likes'), tab('lyrics', 'Lyrics'), tab('next', 'Up next')]
  q.onkeydown = e => {
    if (e.key != 'Enter' || !q.value.trim()) return
    send(`search ${q.value.trim().replace(/\s+/g, ' ')}`)
    view = busy = 'search', q.blur(), draw()
  }
  // The playing song's lyrics, asked for once per song while the tab shows.
  const wantLyrics = () => st?.id && lyr?.id != st.id && (lyr = { id: st.id, wait: true }, lyrLine = -1, send('lyrics'))
  const open = t => (back = view, view = busy = 'open', send(`open ${t.open}`), draw())
  const sub = name => (back = view, view = name, get(name), draw())
  const img = (parent, t, size) => {
    const i = h('img', '', parent)
    i.loading = 'lazy'
    const src = t.art || t.id && `https://i.ytimg.com/vi/${t.id}/${size}.jpg`
    if (src) i.src = src
  }
  // A list row: a song plays (`play` gives the command) or anything else opens;
  // its side button plays a song next (`act` in Up next removes it instead).
  const row = (t, i, play, act = ['+', t => `add ${t.id}`]) => {
    const b = h('button', st?.id && t.id == st.id ? 'on' : '', ls)
    b.classList.remove('gl')
    img(b, t, 'default')
    const s = h('span', '', b)
    h('b', '', s, t.title)
    h('small', '', s, t.by)
    h('em', '', b, t.dur || '')
    b.onclick = () => t.open ? open(t) : send(play(t, i))
    if (t.open) return h('i', '', b)
    const a = h('i', '', b, act[0])
    a.ariaLabel = act[0] == '+' ? 'Play next' : 'Remove'
    a.onclick = e => (e.stopPropagation(), send(act[1](t, i)))
  }
  // A square card: a song plays (with its radio), anything else opens.
  const card = (parent, t) => {
    const b = h('button', 'cd', parent)
    b.classList.remove('gl')
    img(b, t, 'hqdefault')
    h('b', '', b, t.title)
    h('small', '', b, t.by)
    b.onclick = () => t.open ? open(t) : send(`play ${t.id}`)
  }
  const shelves = l => l.forEach(s => {
    h('h3', '', ls, s.title)
    const r = h('div', 'rw', ls)
    s.items.forEach(t => card(r, t))
  })
  // A list's heading: Back before the title, other actions after it.
  const head = (title, acts) => {
    const hd = h('div', 'hd', ls), t = h('h3', '', hd, title)
    for (const [label, f] of acts) (label == 'Back' ? hd.insertBefore(h('button', 'act', null, label), t) : h('button', 'act', hd, label)).onclick = f
  }
  const signIn = () => {
    h('p', '', ls, 'Sign in to bring your own feed, library, history and likes. Google\'s sign-in page opens on the desktop: sign in there, then close that window.')
    const b = h('button', 'act', ls, 'Sign in')
    b.onclick = () => (send('login'), b.textContent = 'Waiting for you to sign in on the desktop…')
  }
  const lyrics = () => {
    if (!st?.id) return h('p', '', ls, 'Play a song to see its lyrics.')
    if (!lyr || lyr.wait) return h('p', '', ls, 'Finding the lyrics…')
    const box = h('div', 'ly', ls)
    if (lyr.lines) return lyr.lines.forEach(([at, words]) => {
      const p = h('p', '', box, words || '♪')
      p.dataset.tap = 1
      p.onclick = () => (send(`seek ${Math.floor(at)}`), st.pos = at, seen = performance.now())
    })
    if (lyr.text) return h('pre', '', box, lyr.text)
    h('p', '', ls, 'No lyrics found for this song.')
  }
  const draw = () => {
    const at = { open: back, history: 'library' }[view] || view
    for (const [n, b] of tabBtns) b.classList.toggle('on', n == at)
    ls.replaceChildren()
    lyrLine = -1
    const note = s => h('p', '', ls, s)
    if (view == 'next') {
      const up = st?.next || []
      if (!up.length) return note('Nothing queued yet. Play a song and YouTube Music fills this.')
      head('Up next', [['Shuffle', () => send('shuffle')], ['Clear', () => send('clear')]])
      return up.forEach((t, i) => row(t, i, () => `up ${i}`, ['×', (t, i) => `drop ${i}`]))
    }
    if (view == 'lyrics') return lyrics(), tick()
    if ((view == 'library' || view == 'history') && !st?.account) return signIn()
    if (busy == view) return note({ search: 'Searching…', home: 'Loading your feed…', explore: 'Loading charts and new releases…', open: 'Opening…' }[view] || 'Loading…')
    const l = lists[view]
    if (view == 'home' || view == 'explore') return l?.length ? shelves(l) : note('YouTube Music sent nothing. Try again in a moment.')
    if (view == 'library') {
      head('Playlists', [['History', () => sub('history')]])
      const g = h('div', 'gd', ls)
      ;(l || []).forEach(t => card(g, t))
      const out = h('button', 'act', ls, 'Sign out')
      out.style.marginTop = '24px'
      return out.onclick = () => send('logout')
    }
    if (view == 'open' || view == 'history') {
      head(view == 'open' ? lists.openTitle || '' : 'Recently played', [['Back', () => (view = back, draw())]])
      if (!l?.length) return note('Nothing to play here.')
      return l.forEach((t, i) => row(t, i, t => view == 'open' ? `play ${t.id} open` : `play ${t.id}`))
    }
    if (!l) return note(view == 'search' ? 'Search for a song, an artist or an album.' : '')
    if (!l.length) return note(view == 'search' ? 'Nothing found.' : st?.account ? 'No liked songs yet.' : 'No likes yet. Tap the heart while a song plays, or sign in under Library to bring your account\'s.')
    l.forEach((t, i) => row(t, i, t => view == 'likes' ? `play ${t.id} LM` : `play ${t.id}`))
  }

  const paint = () => {
    const on = !!st?.id
    art.classList.toggle('has', on)
    art.style.backgroundImage = on ? `url("${st.art}")` : ''
    art.classList.toggle('vid', on && st.art.includes('ytimg'))
    artMsg.textContent = 'Nothing playing. Search on the right, or press Super+Y on the desktop.'
    title.textContent = on ? st.title : 'YouTube Music'
    by.textContent = on ? st.by : ''
    pp.innerHTML = svg(ICON[on && st.playing ? 'pause' : 'play'])
    lk.classList.toggle('on', on && st.liked)
    vol.set(on ? st.vol / 100 : 0)
    tick()
  }
  // The position moves between updates on its own while playing; so does
  // the lyrics' line, kept in the middle of the list.
  const tick = () => {
    const pos = st ? Math.min(st.dur, st.pos + (st.playing ? (performance.now() - seen) / 1000 : 0)) : 0
    seek.set(st?.dur ? pos / st.dur : 0)
    cur.textContent = clock(pos), len.textContent = clock(st?.dur)
    if (view != 'lyrics' || !lyr?.lines || lyr.id != st?.id) return
    const n = lyr.lines.findLastIndex(([at]) => at <= pos + 0.3)
    if (n == lyrLine) return
    const ps = ls.querySelectorAll('.ly p')
    ps[lyrLine]?.classList.remove('on')
    lyrLine = n
    ps[n]?.classList.add('on')
    ps[n]?.scrollIntoView({ block: 'center', behavior: 'smooth' })
  }
  const timer = setInterval(() => root.isConnected ? tick() : clearInterval(timer), 250)
  get('home'), draw(), paint()

  return data => {
    const m = JSON.parse(new TextDecoder().decode(data))
    if ('state' in m) {
      const was = st?.id + st?.account + JSON.stringify(st?.next)
      st = m.state, seen = performance.now()
      if (view == 'lyrics') wantLyrics()
      paint()
      if (st?.id + st?.account + JSON.stringify(st?.next) != was) draw()
    } else if (m.lyrics) {
      if (m.lyrics.id == lyr?.id) (lyr = m.lyrics, view == 'lyrics' && draw())
    } else if (m.list == 'home' && !m.shelves) {
      // Signed in or out: the feed is someone else's now.
      lists.home = lists.library = lists.likes = lists.history = null
      send('home')
      if (view == 'home') busy = 'home'
      if (ask[view] && view != 'home') get(view)
      draw()
    } else if (m.list) {
      lists[m.list] = m.items || m.shelves
      if (m.list == 'open') lists.openTitle = m.title
      if (busy == m.list) busy = ''
      if (view == m.list) draw()
    } else if (m.err) {
      busy = '', draw(), h('p', '', ls, m.err)
    }
  }
}
