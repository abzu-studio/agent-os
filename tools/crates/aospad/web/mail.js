// The mail tab: aosmail's brief and one thread at a time, from afar. Wire format:
// src/line.rs (aosmail's JSON lines in, its text commands out; see aosmail's serve.rs).
// Left: what needs you, then what's worth knowing, then what was filed. Right: the
// selected thread, its brief, its text and the reply, which you edit here and send
// by holding Send. Nothing is sent any other way. The agent runs only when asked:
// Brief (what's new) and Draft (one reply).
const CSS = `
.ml{flex:1;min-height:0;display:flex;gap:20px;padding:4px 20px 20px}
.ml .ls{width:min(440px,42%);flex:none;overflow-y:auto;touch-action:pan-y;display:flex;flex-direction:column;gap:3px}
.ml h3{display:flex;align-items:baseline;gap:12px;margin:14px 0 6px;font-size:13px;letter-spacing:.14em;text-transform:uppercase;color:var(--dark_foreground)}
.ml h3 b{font-size:40px;font-weight:300;letter-spacing:-.04em;color:var(--bright_foreground)}
.ml h3.s b{font-size:24px}
.ml .r{display:flex;flex-direction:column;gap:6px;padding:14px 16px;text-align:left;flex:none}
.ml .r.on{background:color-mix(in srgb,var(--accent) 14%,var(--dark_background));box-shadow:inset 2px 0 var(--accent)}
.ml .r p{font-size:15px;color:var(--bright_foreground);display:flex;gap:10px;align-items:center}
.ml .r p span{overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
.ml .r small{font-size:12.5px;color:var(--dark_foreground);overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
.ml .due{flex:none;padding:2px 8px;font-size:11px;letter-spacing:.14em;text-transform:uppercase;background:var(--signal);color:var(--background)}
.ml .fl{display:flex;align-items:center;gap:14px;padding:14px 16px;margin-top:10px;font-size:12px;letter-spacing:.12em;text-transform:uppercase;color:var(--dark_foreground)}
.ml .fl button{margin-left:auto;height:44px;padding:0 18px;font-size:12px;letter-spacing:.14em;text-transform:uppercase;color:var(--bright_foreground)}
.ml .rd{flex:1;min-width:0;display:flex;flex-direction:column;gap:12px;padding:22px 24px;background:color-mix(in srgb,var(--dark_background) 94%,transparent);overflow:hidden}
.ml .who{font-size:12px;letter-spacing:.14em;text-transform:uppercase;color:var(--accent)}
.ml .sub{font-size:21px;color:var(--bright_foreground);line-height:1.3}
.ml .br{display:flex;gap:12px;align-items:baseline;padding:12px 14px;background:var(--lighter_background,color-mix(in srgb,var(--foreground) 8%,transparent));color:var(--bright_foreground);font-size:14px;line-height:1.5}
.ml .br i{flex:none;font-style:normal;padding:2px 8px;font-size:11px;letter-spacing:.14em;background:var(--signal);color:var(--background)}
.ml .tx{flex:1;min-height:80px;overflow-y:auto;touch-action:pan-y;white-space:pre-wrap;font-size:14px;line-height:1.6;color:var(--foreground)}
.ml .at{font-size:12.5px;color:var(--dark_foreground)}
.ml textarea{height:30%;min-height:120px;resize:none;padding:14px 16px;border:0;outline:0;background:var(--background);color:var(--bright_foreground);font:15px/1.55 Mono,monospace;box-shadow:inset 0 0 0 1px color-mix(in srgb,var(--signal) 50%,transparent)}
.ml textarea:focus{box-shadow:inset 0 0 0 1px var(--accent)}
.ml .lb{display:flex;gap:14px;font-size:11.5px;letter-spacing:.14em;text-transform:uppercase;color:var(--dark_foreground)}
.ml .lb b{font-weight:500;color:var(--signal)}
.ml .lb button{all:unset;cursor:pointer;color:var(--dark_foreground)}
.ml .lb button.on{color:var(--bright_foreground)}
.ml nav{all:unset;display:flex;gap:6px;align-items:center}
.ml nav button{height:52px;padding:0 22px;font-size:12px;letter-spacing:.14em;text-transform:uppercase;color:var(--bright_foreground)}
.ml nav .send{margin-left:auto;position:relative;overflow:hidden;background:var(--accent);color:var(--background);min-width:150px;touch-action:none}
.ml nav .send s{position:absolute;inset:0;transform-origin:left;transform:scaleX(var(--p,0));background:color-mix(in srgb,var(--accent) 45%,var(--bright_foreground))}
.ml nav .send span{position:relative}
.ml nav small{font-size:11px;letter-spacing:.14em;text-transform:uppercase;color:var(--dark_foreground)}
.ml .none{margin:auto;max-width:440px;text-align:center;color:var(--dark_foreground);font-size:15px;line-height:1.6}
.ml .busy{color:var(--signal)}
.ml .top{display:flex;gap:6px;align-items:center;flex:none}
.ml .top input{flex:1;min-width:0;height:48px;padding:0 14px;border:0;outline:0;background:var(--background);color:var(--bright_foreground);font:14px Mono,monospace;box-shadow:inset 0 0 0 1px color-mix(in srgb,var(--foreground) 18%,transparent)}
.ml .top input:focus{box-shadow:inset 0 0 0 1px var(--accent)}
.ml .top button{height:48px;padding:0 16px;font-size:12px;letter-spacing:.14em;text-transform:uppercase;color:var(--bright_foreground)}
.ml .top button.pri{background:var(--accent);color:var(--background)}
.ml .day{margin:12px 16px 4px;font-size:11.5px;letter-spacing:.14em;text-transform:uppercase;color:var(--dark_foreground)}
.ml .r.un p::before{content:'';flex:none;width:5px;height:5px;background:var(--accent);margin-left:-11px}
`
// How long Send is held before it sends; let go earlier and nothing is sent.
const HOLD = 700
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
  const ml = h('div', 'ml', root)
  let st = { items: [] }, sel = null, bodies = {}, typed = null, q = '', all = false
  const when = t => {
    const d = new Date(t * 1000), now = new Date()
    if (d.toDateString() == now.toDateString()) return d.toTimeString().slice(0, 5)
    return d.toLocaleDateString(undefined, { month: 'short', day: 'numeric' })
  }
  const who = i => i.name || i.addr
  // Keep what's being typed: a state update repaints the list, never the reply.
  const keep = () => {
    const ta = ml.querySelector('textarea')
    if (ta && sel && ta.value != (cur()?.draft ?? '')) send(`draft ${sel} ${JSON.stringify(ta.value)}`)
  }
  const cur = () => st.items.find(i => i.id == sel)
  const rows = () => {
    if (all) {
      // All mail, newest first (the engine sends them so), or what a search finds.
      const w = q.toLowerCase()
      return [st.items.filter(i => !w || [i.name, i.addr, i.subject, i.brief].some(f => f?.toLowerCase().includes(w))), []]
    }
    // Unsorted mail waits at the end of need-you until the agent has read it.
    const f = st.items.filter(i => i.lane == 'focus' || i.lane == 'new').sort((a, b) => !a.due - !b.due || (a.lane == 'new') - (b.lane == 'new'))
    return [f, st.items.filter(i => i.lane == 'fyi')]
  }
  const paint = () => {
    const [focus, fyi] = rows()
    if (!sel || !cur()) sel = (focus[0] || fyi[0])?.id ?? null
    if (!st.accounts?.length) {
      ml.replaceChildren(h('p', 'none', null, 'No mail account yet. Add one on the desktop: open Mail (Super+O) and press A.'))
      return
    }
    const ls = h('div', 'ls')
    const top = h('div', 'top', ls)
    for (const [label, a] of [['Brief', false], ['All mail', true]])
      h('button', 'gl' + (all == a ? ' pri' : ''), top, label).onclick = () => { keep(); all = a; q = ''; sel = null; paint() }
    const find = h('input', '', top)
    find.placeholder = 'Search'
    find.value = q
    find.oninput = () => { q = find.value; all = true; sel = null; paint(); const f = ml.querySelector('.top input'); f.focus(); f.setSelectionRange(q.length, q.length) }
    const fresh = st.items.filter(i => i.lane == 'new').length
    if (fresh && st.agent) h('button', 'gl pri', top, `Brief ${fresh} new`).onclick = () => send('brief')
    if (st.undo) h('button', 'gl', top, 'Undo').onclick = () => send('undo')
    const sec = (list, label, big) => {
      const t = h('h3', big ? '' : 's', ls)
      h('b', '', t, String(list.length))
      h('span', '', t, label)
      let day = ''
      for (const i of list) {
        const d = new Date(i.date * 1000).toDateString()
        if (all && d != day) { day = d; h('div', 'day', ls, d == new Date().toDateString() ? 'Today' : d.slice(0, 10)) }
        const r = h('button', 'gl r' + (i.id == sel ? ' on' : '') + (i.seen ? '' : ' un'), ls)
        const p = h('p', '', r)
        if (i.due) h('i', 'due', p, i.due)
        h('span', '', p, i.brief || i.subject)
        h('small', '', r, `${who(i)} · ${i.subject} · ${when(i.date)}`)
        r.onclick = () => { keep(); sel = i.id; typed = null; paint() }
      }
    }
    sec(focus, all ? (q ? 'found' : 'all mail') : 'need you', true)
    if (fyi.length) sec(fyi, 'worth knowing', false)
    if (all) { ml.replaceChildren(ls, reader()); return }
    const filed = st.items.filter(i => i.lane == 'filed'), later = st.items.filter(i => i.lane == 'later').length
    const fl = h('div', 'gl fl', ls)
    h('span', '', fl, `filed ${filed.length}${later ? ` · later ${later}` : ''}`)
    if (st.busy) h('span', 'busy', fl, st.busy == 'sorting' || st.busy == 'drafting' ? `${st.agent || 'agent'} ${st.busy}` : st.busy)
    if (filed.length) h('button', 'gl', fl, 'File all').onclick = () => send('fileall')
    ml.replaceChildren(ls, reader())
  }
  const reader = () => {
    const rd = h('div', 'gl rd'), i = cur()
    if (!i) {
      h('p', 'none', rd, 'Nothing needs you.')
      return rd
    }
    if (bodies[i.id] == null) { bodies[i.id] = ''; send(`read ${i.id}`) }
    h('div', 'who', rd, `${who(i)} · ${when(i.date)}`)
    h('div', 'sub', rd, i.subject)
    if (i.brief) { const b = h('div', 'br', rd); h('i', '', b, 'BRIEF'); h('span', '', b, i.brief) }
    if (i.atts?.length) h('div', 'at', rd, `${i.atts.length} attached: ${i.atts.join(', ')}`)
    h('div', 'tx', rd, bodies[i.id] || '…')
    const reply = ['focus', 'later', 'new'].includes(i.lane)
    if (reply) {
      const lb = h('div', 'lb', rd)
      h('b', '', lb, 'Reply')
      h('span', '', lb, i.draft ? 'edit freely' : 'no draft yet')
      if (st.agent) h('button', '', lb, 'Draft').onclick = () => { typed = null; send(`redraft ${i.id} ${i.tone || 'brief'}`) }
      h('span', '', lb).style.flex = '1'
      for (const t of ['brief', 'warm', 'formal']) {
        const b = h('button', (i.tone || 'brief') == t ? 'on' : '', lb, t)
        b.onclick = () => { typed = null; send(`redraft ${i.id} ${t}`) }
      }
      const ta = h('textarea', '', rd)
      ta.value = typed ?? i.draft
      ta.placeholder = 'Write your reply.'
      ta.oninput = () => typed = ta.value
      ta.onblur = keep
    }
    const nav = h('nav', '', rd)
    h('button', 'gl', nav, 'Done').onclick = () => send(`done ${i.id}`)
    h('button', 'gl', nav, 'Delete').onclick = () => send(`delete ${i.id}`)
    h('button', 'gl', nav, i.seen ? 'Unread' : 'Read').onclick = () => send(`seen ${i.id} ${i.seen ? 0 : 1}`)
    if (reply) h('button', 'gl', nav, 'Later').onclick = () => (keep(), send(`later ${i.id}`))
    else h('button', 'gl', nav, 'Needs me').onclick = () => send(`focus ${i.id}`)
    if (reply) {
      h('small', '', nav, 'hold to send').style.marginLeft = 'auto'
      const s = h('button', 'send', nav)
      s.style.marginLeft = '0'
      h('s', '', s)
      h('span', '', s, 'Send')
      let t0 = 0, raf = 0
      const stop = () => { cancelAnimationFrame(raf); t0 = 0; s.style.setProperty('--p', 0) }
      const tick = () => {
        const p = Math.min(1, (performance.now() - t0) / HOLD)
        s.style.setProperty('--p', p)
        if (p < 1) { raf = requestAnimationFrame(tick); return }
        stop()
        const text = ml.querySelector('textarea')?.value ?? ''
        if (!text.trim()) return
        if (text != i.draft) send(`draft ${i.id} ${JSON.stringify(text)}`)
        send(`send ${i.id}`)
        typed = null
        navigator.vibrate?.(20)
      }
      s.onpointerdown = e => { s.setPointerCapture(e.pointerId); t0 = performance.now(); raf = requestAnimationFrame(tick) }
      s.onpointerup = s.onpointercancel = s.onpointerleave = stop
    }
    return rd
  }
  paint()
  return data => {
    const v = JSON.parse(new TextDecoder().decode(data))
    if (v.state) {
      st = v.state
      // Typing in the reply: refresh only the list beside it.
      if (document.activeElement?.tagName == 'TEXTAREA' && cur()) {
        const rd = ml.querySelector('.rd')
        paint()
        if (rd) ml.querySelector('.rd').replaceWith(rd)
      } else paint()
    } else if (v.list == 'body') {
      bodies[v.id] = v.text
      if (v.id == sel) { const tx = ml.querySelector('.tx'); if (tx) tx.textContent = v.text }
    }
  }
}
