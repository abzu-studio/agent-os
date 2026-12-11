// The activity tab: aoslive in the companion app. Wire format: src/activity.rs
// (JSON in, text commands out). AI agent sessions first (any agent), each a scope trace that beats while it
// works, with Allow and Deny on a permission request; then the notification center: tap one to open it,
// × to dismiss it, or Clear all. The header's switch shows or hides the desktop's live cards.
const CSS = `
.ac{flex:1;min-height:0;overflow-y:auto;display:grid;grid-template-columns:repeat(auto-fill,minmax(340px,1fr));align-content:start;gap:3px;padding:4px 20px 20px}
.ac,.ac *{touch-action:pan-y}
.ac header{grid-column:1/-1;display:flex;align-items:center;height:60px;margin-top:12px}
.ac header h3{margin-right:auto;font-size:14px;letter-spacing:.12em;text-transform:uppercase;color:var(--dark_foreground)}
.ac header button{height:44px;padding:0 20px;font-size:15px;color:var(--bright_foreground)}
.ac header button.on{background:var(--accent);color:var(--background)}
.ac .c{position:relative;display:flex;gap:16px;align-items:center;min-height:92px;padding:14px 18px;text-align:left}
.ac .c i{flex:none;width:52px;height:52px;display:grid;place-items:center;background:var(--accent);color:var(--background);font:600 22px Mono,monospace;font-style:normal}
.ac .c.agent i{background:color-mix(in srgb,var(--foreground) 8%,transparent);color:var(--accent)}
.ac .c.agent svg{width:52px;height:52px;fill:none;stroke:currentColor;stroke-width:2}
.ac .c.ask i,.ac .c.waiting i{color:var(--yellow)}
.ac .c.working path{animation:beat 1s linear infinite}
@keyframes beat{to{transform:translateX(-26px)}}
@media (prefers-reduced-motion:reduce){.ac .c.working path{animation:none}}
.ac .c div{flex:1;min-width:0;display:flex;flex-direction:column;gap:5px}
.ac .c b{font-size:17px;font-weight:500;color:var(--bright_foreground);white-space:nowrap;overflow:hidden;text-overflow:ellipsis}
.ac .c small{font-size:14px;color:var(--foreground);overflow:hidden;text-overflow:ellipsis;display:-webkit-box;-webkit-line-clamp:2;-webkit-box-orient:vertical}
.ac .c code{font:13px ui-monospace,Menlo,monospace;color:var(--foreground);white-space:pre-wrap;word-break:break-all;max-height:5.6em;overflow:hidden}
.ac .c.critical{box-shadow:inset 3px 0 var(--red)}
.ac .c nav{all:unset;display:flex;gap:3px;margin-top:6px}
.ac .c nav button{height:44px;padding:0 22px;font-size:15px;color:var(--bright_foreground)}
.ac .c nav .yes{background:var(--accent);color:var(--background)}
.ac .c .x{position:absolute;top:6px;right:6px;width:40px;height:40px;font-size:20px;color:var(--foreground)}
.ac .c em{position:absolute;bottom:10px;right:14px;font:12px Mono,monospace;font-style:normal;color:var(--dark_foreground)}
.ac .none{grid-column:1/-1;padding:30px 0;color:var(--dark_foreground)}
`
// aoskit::Trace shapes in a 52 px tile: Run spikes (one beat per 26 px, three wide so it can scroll one beat a
// second, like the desktop's), Wait square wave, Flat when done.
const TRACE = { working: 'M0 26' + 'h7l3-12 4 24 3-12h9'.repeat(3), waiting: 'M0 32h9V20h9v12h9V20h9v12h9V20h7', done: 'M0 26h52' }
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
  const ac = h('div', 'ac', root)
  const ago = t => {
    const s = Date.now() / 1000 - t
    return s < 60 ? 'now' : s < 3600 ? `${s / 60 | 0}m` : s < 86400 ? `${s / 3600 | 0}h` : `${s / 86400 | 0}d`
  }
  const paint = s => {
    ac.replaceChildren()
    if (s.off) return h('div', 'none', ac, 'Live activities are not running on the desktop (aoslive).')
    const top = h('header', '', ac)
    h('h3', '', top, s.agents.length ? 'Agents' : 'Live cards')
    // The desktop's cards: hidden, sessions and players stay here, in the bar and the center.
    const sw = h('button', s.cards ? 'gl on' : 'gl', top, s.cards ? 'Cards on desktop' : 'Cards hidden')
    sw.onclick = () => send(`cards ${s.cards ? 0 : 1}`)
    for (const a of s.agents) {
      const c = h('div', `c gl agent ${a.ask ? 'ask' : a.state}`, ac)
      h('i', '', c).innerHTML = `<svg viewBox="0 0 52 52"><path d="${TRACE[a.ask ? 'waiting' : a.state] || TRACE.done}"/></svg>`
      const d = h('div', '', c)
      h('b', '', d, a.project || a.agent)
      if (!a.ask) {
        h('small', '', d, [a.agent, { working: 'Working', waiting: 'Waiting for you', done: 'Done' }[a.state], a.what].filter(Boolean).join(' · '))
        continue
      }
      h('small', '', d, `${a.agent} wants to use ${a.ask.tool}`)
      h('code', '', d, a.ask.detail)
      const n = h('nav', '', d)
      h('button', 'gl', n, 'Deny').onclick = () => send('deny ' + a.ask.id)
      h('button', 'yes', n, 'Allow').onclick = () => send('allow ' + a.ask.id)
    }
    const head = h('header', '', ac)
    h('h3', '', head, 'Notifications')
    if (s.notes.length) h('button', 'gl', head, 'Clear all').onclick = () => send('dismiss 0')
    else h('div', 'none', ac, 'No notifications')
    for (const n of s.notes) {
      const c = h('div', `c gl${n.critical ? ' critical' : ''}`, ac)
      c.onclick = () => send(`invoke ${n.id} default`)
      h('i', '', c, (n.app || n.summary).slice(0, 1).toUpperCase())
      const d = h('div', '', c)
      h('b', '', d, n.summary || n.app)
      h('small', '', d, n.body || n.app)
      const acts = n.actions.filter(([k, l]) => k != 'default' && l)
      if (acts.length) {
        const nav = h('nav', '', d)
        for (const [k, l] of acts) h('button', 'gl', nav, l).onclick = e => (e.stopPropagation(), send(`invoke ${n.id} ${k}`))
      }
      const x = h('button', 'x', c, '×')
      x.onclick = e => (e.stopPropagation(), send('dismiss ' + n.id))
      h('em', '', c, ago(n.at))
    }
  }
  return data => paint(JSON.parse(new TextDecoder().decode(data)))
}
