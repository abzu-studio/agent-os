// The voice tab: aosvoice on the iPad, as the aostalk module. Wire format:
// src/voice.rs (JSON in, text commands out). What voice is doing and Talk
// (a tap of Super+Space) on top, the conversation, and its settings.
const CSS = `
.vc{flex:1;min-height:0;display:flex;gap:32px;padding:4px 20px 20px}
.cv{flex:1;min-width:0;display:flex;flex-direction:column}
.cv header{display:flex;align-items:center;gap:18px;height:84px;flex:none}
.cv header i{width:14px;height:14px;background:var(--muted)}
.cv.live header i{background:var(--accent);box-shadow:0 0 18px var(--accent)}
.cv.error header i{background:var(--red)}
.cv h2{font-size:30px;font-weight:300;text-transform:capitalize;color:var(--bright_foreground)}
.cv header small{color:var(--dark_foreground);font-size:14px}
.cv header button{margin-left:auto;height:56px;padding:0 30px;font-size:18px;font-weight:600;background:var(--grad);color:#fff}
.cv.live header button{background:var(--red)}
.lg{flex:1;min-height:0;overflow-y:auto;display:flex;flex-direction:column;gap:10px;padding-top:8px}
.lg,.lg *{touch-action:pan-y}
.lg p{max-width:80%;padding:12px 16px;font-size:17px;line-height:1.35;user-select:text;-webkit-user-select:text}
.lg .you{align-self:flex-end;background:var(--dark_background);color:var(--bright_foreground)}
.lg .say{background:color-mix(in srgb,var(--accent) 16%,var(--dark_background));color:var(--bright_foreground)}
.lg .act{padding:2px 16px;font-size:14px;color:var(--accent);font-family:ui-monospace,Menlo,monospace}
.lg .err{color:var(--red)}
.lg .none{margin:auto;color:var(--dark_foreground)}
.set{width:340px;flex:none;display:flex;flex-direction:column;gap:6px;overflow-y:auto}
.set,.set *{touch-action:pan-y}
.set h3{margin:16px 0 4px;font-size:14px;letter-spacing:.12em;text-transform:uppercase;color:var(--dark_foreground)}
.set div{display:grid;grid-template-columns:repeat(3,1fr);gap:3px}
.set button{height:48px;font-size:15px;text-transform:capitalize;color:var(--foreground)}
.set button.on{background:var(--grad);color:#fff}
`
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
  const vc = h('div', 'vc', root), cv = h('div', 'cv', vc), head = h('header', '', cv)
  h('i', '', head)
  const st = h('div', '', head), phase = h('h2', '', st), engine = h('small', '', st)
  const talk = h('button', 'gl', head, 'Talk')
  talk.onclick = () => send('talk x')
  const lg = h('div', 'lg', cv), set = h('div', 'set', vc)
  // A row of choices: [label, value], the command it sends, and the current value.
  const row = (title, cmd) => {
    h('h3', '', set, title)
    const g = h('div', '', set)
    return (opts, cur) => {
      g.replaceChildren()
      for (const [label, v] of opts) h('button', v == cur ? 'gl on' : 'gl', g, label).onclick = () => send(`${cmd} ${v}`)
    }
  }
  const voice = row('Voice', 'voice'), hear = row('Hearing', 'hear'), model = row('Claude', 'model'), speak = row('Replies', 'speak')
  return data => {
    const s = JSON.parse(new TextDecoder().decode(data)), live = !!s.state && s.state != 'idle'
    cv.className = 'cv' + (s.state == 'error' ? ' error' : live ? ' live' : '')
    phase.textContent = s.state || 'Asleep'
    engine.textContent = s.engine || 'Starts when you talk'
    talk.textContent = live ? 'Stop' : 'Talk'
    const end = lg.scrollHeight - lg.scrollTop - lg.clientHeight < 40
    lg.replaceChildren()
    if (!s.log.length) h('div', 'none', lg, 'Tap Talk, or hold Super+Space, and say what you need.')
    for (const [k, t] of s.log) h('p', k, lg, t)
    if (end) lg.scrollTop = lg.scrollHeight
    voice(s.voices.map((n, i) => [n, i]), s.voice)
    hear([['Auto', 'auto'], ['GPU', 'gpu'], ['CPU', 'cpu']], s.hear)
    model([['Haiku', 'haiku'], ['Sonnet', 'sonnet'], ['Opus', 'opus']], s.model)
    speak([['Spoken', 'on'], ['Text', 'off']], s.speak ? 'on' : 'off')
  }
}
