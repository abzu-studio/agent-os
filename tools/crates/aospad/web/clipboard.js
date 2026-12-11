// The clipboard tab: aosclip's history, and the desktop clipboard from afar.
// Wire format: src/clip.rs (JSON in, text commands out). Tap an entry to put
// it back on the desktop clipboard; write or paste here to send text there.
const CSS = `
.cb{flex:1;min-height:0;display:flex;gap:32px;padding:4px 20px 20px}
.hs{flex:1;min-width:0;overflow-y:auto;display:flex;flex-direction:column;gap:3px}
.hs,.hs *{touch-action:pan-y}
.it{display:flex;align-items:stretch;flex:none;background:var(--dark_background)}
.it button{flex:1;min-width:0;display:flex;flex-direction:column;gap:6px;padding:14px 18px;text-align:left}
.it p{font-size:17px;line-height:1.35;color:var(--bright_foreground);display:-webkit-box;-webkit-line-clamp:3;-webkit-box-orient:vertical;overflow:hidden;overflow-wrap:anywhere}
.it small{display:block;font-size:13px;color:var(--dark_foreground)}
.it small::first-letter{text-transform:uppercase}
.it .x{flex:none;width:64px;align-items:center;justify-content:center;font-size:22px;color:var(--dark_foreground)}
.it.image p,.it.data p{color:var(--accent)}
.it.done{background:color-mix(in srgb,var(--accent) 22%,var(--dark_background));transition:background .6s}
.it.done small{color:var(--accent)}
.hs .none{margin:auto;color:var(--dark_foreground);font-size:16px}
.sd{width:340px;flex:none;display:flex;flex-direction:column;gap:6px}
.sd h3{margin:16px 0 4px;font-size:14px;letter-spacing:.12em;text-transform:uppercase;color:var(--dark_foreground)}
.sd h3:first-child{margin-top:0}
.sd textarea{height:180px;resize:none;padding:14px 16px;font-size:17px;line-height:1.35;background:var(--dark_background);color:var(--bright_foreground);user-select:text;-webkit-user-select:text;touch-action:auto}
.sd textarea::placeholder{color:var(--muted)}
.sd button{height:56px;padding:0 18px;text-align:left;font-size:16px;color:var(--foreground)}
.sd .go{background:var(--accent);color:var(--background);font-weight:600}
.sd .go:disabled{opacity:.35}
.sd .clr{margin-top:auto;color:var(--red)}
.sd .clr.armed{background:var(--red);color:var(--background)}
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
  const cb = h('div', 'cb', root), hs = h('div', 'hs', cb), sd = h('div', 'sd', cb)
  h('h3', '', sd, 'Send to the desktop')
  const ta = h('textarea', '', sd)
  ta.placeholder = 'Type or paste here'
  const go = h('button', 'go gl', sd, 'Copy on the desktop')
  // The socket takes 64 KiB a message.
  const fits = () => (go.disabled = !ta.value.trim() || new TextEncoder().encode(ta.value).length > 65000)
  ta.oninput = fits
  fits()
  go.onclick = () => (send('set ' + ta.value), ta.value = '', fits())
  h('h3', '', sd, 'Capture')
  h('button', 'gl', sd, 'Screenshot the desktop').onclick = () => send('shot x')
  // Clearing the history takes a deliberate hold, never a stray tap.
  const clr = h('button', 'clr gl', sd, 'Hold to clear history')
  let t
  clr.onpointerdown = () => (clr.classList.add('armed'), t = setTimeout(() => send('clear x'), 600))
  clr.onpointerup = clr.onpointercancel = () => (clr.classList.remove('armed'), clearTimeout(t))
  let copied
  return data => {
    const { items } = JSON.parse(new TextDecoder().decode(data))
    hs.replaceChildren()
    if (!items.length) h('div', 'none', hs, 'Nothing copied yet. Copies on the desktop show up here.')
    for (const [id, kind, text] of items) {
      const it = h('div', 'it ' + kind, hs), b = h('button', '', it)
      h('p', '', b, text)
      const note = h('small', '', b, id == copied ? 'Copied on the desktop' : kind)
      if (id == copied) it.classList.add('done')
      b.onclick = () => (copied = id, send('copy ' + id), it.classList.add('done'), note.textContent = 'Copied on the desktop')
      h('button', 'x', it, '×').onclick = () => send('delete ' + id)
    }
  }
}
