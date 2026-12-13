// The voice tab: scope in the companion app, as the parley module. Wire format:
// src/voice.rs (JSON in, text commands out). What voice is doing and Talk
// (a tap of Super+Space) on top, the desktop's Scope as a strip in voice's own
// look (your voice as a ribbon, the agent's knot while it thinks, its tool calls
// as pulses, its answer with the figure it drew for it), the conversation, and its settings.
const CSS = `
.vc{flex:1;min-height:0;display:flex;gap:32px;padding:4px 20px 20px}
.cv{flex:1;min-width:0;display:flex;flex-direction:column}
.cv header{display:flex;align-items:center;gap:18px;height:84px;flex:none}
.sc{height:132px;flex:none;width:100%;display:block;background:#131317;border-radius:14px}
.cv h2{font-size:30px;font-weight:300;text-transform:capitalize;color:var(--bright_foreground)}
.cv header small{color:var(--dark_foreground);font-size:14px}
.cv header button{margin-left:auto;height:56px;padding:0 30px;font-size:18px;font-weight:600;background:var(--accent);color:var(--background)}
.cv.live header button{background:var(--red)}
.lg{flex:1;min-height:0;overflow-y:auto;display:flex;flex-direction:column;gap:10px;padding-top:8px}
.lg,.lg *{touch-action:pan-y}
.lg p{max-width:80%;padding:12px 16px;font-size:17px;line-height:1.35;user-select:text;-webkit-user-select:text}
.lg .you{align-self:flex-end;background:var(--dark_background);color:var(--bright_foreground)}
.lg .say{background:color-mix(in srgb,var(--accent) 16%,var(--dark_background));color:var(--bright_foreground)}
.lg .act{padding:2px 16px;font-size:14px;color:var(--accent);font-family:ui-monospace,Menlo,monospace}
.lg .show{padding:2px 16px;font-size:26px;font-weight:300;color:var(--signal)}
.lg .err{color:var(--red)}
.lg .none{margin:auto;color:var(--dark_foreground)}
.cv form{flex:none;display:flex;margin-top:10px}
.cv input{flex:1;height:56px;padding:0 16px;font-size:17px;outline:0;background:var(--dark_background);color:var(--bright_foreground);user-select:text;-webkit-user-select:text;touch-action:auto}
.cv input::placeholder{color:var(--muted)}
.set{width:340px;flex:none;display:flex;flex-direction:column;gap:6px;overflow-y:auto}
.set,.set *{touch-action:pan-y}
.set h3{margin:16px 0 4px;font-size:14px;letter-spacing:.12em;text-transform:uppercase;color:var(--dark_foreground)}
.set div{display:grid;grid-template-columns:repeat(3,1fr);gap:3px}
.set button{height:48px;font-size:15px;text-transform:capitalize;color:var(--foreground)}
.set button.on{background:var(--accent);color:var(--background)}
`
const OPAL = ['#b3dbff', '#d1c7ff', '#ffcce0', '#ffe0c2']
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
  const st = h('div', '', head), phase = h('h2', '', st), sub = h('small', '', st)
  const talk = h('button', 'gl', head, 'Talk')
  talk.onclick = () => send('talk x')
  const sc = h('canvas', 'sc', cv), lg = h('div', 'lg', cv), set = h('div', 'set', vc)
  // A typed request, for when you can't talk.
  const form = h('form', '', cv), ask = h('input', '', form)
  ask.placeholder = 'Or type what you need'
  ask.enterKeyHint = 'send'
  form.onsubmit = e => { e.preventDefault(); if (ask.value.trim()) send('ask ' + ask.value.trim()); ask.value = '' }
  // The Scope strip: drawn only while voice is awake, and held still with reduced motion.
  let state = '', tool = '', fig = '', raf = 0
  const css = n => getComputedStyle(root).getPropertyValue(n).trim()
  const draw = now => {
    raf = 0
    const r = devicePixelRatio || 1, w = sc.clientWidth, H = sc.clientHeight, x = sc.getContext('2d')
    if (sc.width != w * r) [sc.width, sc.height] = [w * r, H * r]
    x.setTransform(r, 0, 0, r, 0, 0)
    const live = state && state != 'idle', still = document.documentElement.classList.contains('still')
    // The last frames fade out behind the shape (gone at once when still).
    x.globalCompositeOperation = 'destination-out'
    x.fillStyle = `rgba(0,0,0,${still || !live ? 1 : .22})`
    x.fillRect(0, 0, w, H)
    x.globalCompositeOperation = 'source-over'
    const t = still ? 1 : now / 1000
    // Voice's own colours, as on the desktop: an opal, cool while you talk and warmer
    // as the agent thinks, works and answers; satin shapes, nothing glows.
    const from = { thinking: 1, acting: 1, speaking: 2 }[state] || 0, y = H / 2
    const col = state == 'error' ? '#ff5a4d' : x.createLinearGradient(w * .06, 0, w * .94, 0)
    if (state != 'error') OPAL.slice(from, from + 2).forEach((c, i) => col.addColorStop(i, c))
    x.strokeStyle = x.fillStyle = col
    x.beginPath()
    if (state == 'thinking') {
      // The 3:4:5 knot turning in perspective, as on the desktop.
      const sa = Math.sin(t * .5), ca = Math.cos(t * .5), b = .38 + Math.sin(t * .23) * .2, sb = Math.sin(b), cb = Math.cos(b)
      for (let i = 0; i <= 240; i++) {
        const th = i / 240 * Math.PI * 2, px = Math.sin(3 * th + t * .3), py = Math.sin(4 * th), pz = Math.sin(5 * th + t * .2)
        const X = px * ca + pz * sa, Z = pz * ca - px * sa, Y = py * cb - Z * sb, f = 1 / (1 + (py * sb + Z * cb) * .28)
        x.lineTo(w / 2 + X * H * .42 * f, y + Y * H * .32 * f)
      }
    } else if (state == 'acting') {
      const p = (t * .35) % 1, a = w * .06 + w * .88 * p * .8, b = a + w * .1
      x.moveTo(w * .06, y + 12); x.lineTo(a, y + 12); x.lineTo(a, y - 12); x.lineTo(b, y - 12); x.lineTo(b, y + 12); x.lineTo(w * .94, y + 12)
    } else {
      // A voice: the trace and its mirror, one ribbon.
      const amp = !live ? 0 : state == 'listening' || state == 'speaking' ? H * .34 : H * .08
      for (let i = 0; i <= 400; i++) {
        const f = 1 - Math.abs(i / 200 - 1), e = Math.sin(Math.PI * f) ** 2 * (.45 + .55 * Math.abs(Math.sin(t * 3.1 + f * 4)))
        x.lineTo(w * (.04 + .92 * f), y + (i > 200 ? -1 : 1) * amp * e * Math.abs(Math.sin(f * 46 + t * 11) * .6 + Math.sin(f * 17 - t * 5) * .4))
      }
    }
    x.globalAlpha = live ? .5 : .2
    if (state != 'acting') x.fill('evenodd')
    x.lineWidth = 1.5
    x.stroke()
    x.globalAlpha = 1
    if (tool && state == 'acting') { x.fillStyle = col; x.font = '12px Mono, monospace'; x.fillText(tool.toUpperCase(), w * .06, y - 22) }
    if (fig && state == 'speaking') { x.fillStyle = '#f7f7ff'; x.font = '300 22px Mono, monospace'; x.fillText(fig, w * .06, 30) }
    if (live && !still && sc.isConnected) raf = requestAnimationFrame(draw)
  }
  // A row of choices: [label, value], the command it sends, and the current value.
  const row = (title, cmd) => {
    h('h3', '', set, title)
    const g = h('div', '', set)
    return (opts, cur) => {
      g.replaceChildren()
      for (const [label, v] of opts) h('button', v == cur ? 'gl on' : 'gl', g, label).onclick = () => send(`${cmd} ${v}`)
    }
  }
  const voice = row('Voice', 'voice'), model = row('Claude', 'model'), speak = row('Replies', 'speak')
  return data => {
    const s = JSON.parse(new TextDecoder().decode(data)), live = !!s.state && s.state != 'idle'
    cv.className = 'cv' + (s.state == 'error' ? ' error' : live ? ' live' : '')
    phase.textContent = s.state || 'Asleep'
    sub.textContent = live ? 'Hold Super+Space or tap Talk' : 'Starts when you talk'
    talk.textContent = live ? 'Stop' : 'Talk'
    const end = lg.scrollHeight - lg.scrollTop - lg.clientHeight < 40
    lg.replaceChildren()
    if (!s.log.length) h('div', 'none', lg, 'Tap Talk, or hold Super+Space, and say what you need.')
    for (const [k, t] of s.log) h('p', k, lg, t)
    state = s.state || ''
    tool = (s.log.findLast(l => l[0] == 'act') || [])[1] || ''
    // The figure the agent drew for the answer it is speaking: the line before it.
    const cue = s.log.at(-2) || []
    fig = cue[0] == 'show' ? cue[1] : ''
    if (!raf) raf = requestAnimationFrame(draw)
    if (end) lg.scrollTop = lg.scrollHeight
    voice(s.voices.map((n, i) => [n, i]), s.voice)
    model([['Haiku', 'haiku'], ['Sonnet', 'sonnet'], ['Opus', 'opus']], s.model)
    speak([['Spoken', 'on'], ['Text', 'off']], s.speak ? 'on' : 'off')
  }
}
