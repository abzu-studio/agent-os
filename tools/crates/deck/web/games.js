// The games tab (module "gaming"): the desktop's Steam games, last played first; tap one to
// play it on the desktop, or on the console screen if one is set. Wire format: src/games.rs.
const CSS = `
.gs{flex:1;min-height:0;display:flex;gap:28px;padding:8px 20px 20px}
.side{width:340px;display:flex;flex-direction:column;gap:3px}
.side h2{font-size:64px;font-weight:200;letter-spacing:-.04em;color:var(--bright_foreground)}
.side h3{font-size:16px;color:var(--foreground);margin-bottom:14px}
.side p{color:var(--dark_foreground);font-size:15px;line-height:1.45;margin-bottom:12px}
.side button{height:56px;padding:0 18px;text-align:left;font-size:16px;color:var(--foreground)}
.gm{margin:0 0 14px;padding:14px 16px;background:var(--accent);color:var(--background)}
.gm b{display:block;font-size:13px;font-weight:600;letter-spacing:.08em;text-transform:uppercase;opacity:.8}
.gm span{display:block;margin-top:4px;font-size:20px;font-weight:600;white-space:nowrap;overflow:hidden;text-overflow:ellipsis}
.list{flex:1;min-height:0;overflow-y:auto;touch-action:pan-y;display:flex;flex-direction:column;gap:3px}
.row{display:grid;grid-template-columns:1fr auto;align-items:baseline;gap:4px 18px;padding:14px 18px;text-align:left;color:var(--foreground)}
.row span{font-size:18px;color:var(--bright_foreground);white-space:nowrap;overflow:hidden;text-overflow:ellipsis}
.row time{font-size:15px}
.row small{grid-column:1/3;font-size:14px;color:var(--dark_foreground)}
.row.on{background:var(--selection)}
.row.on span{color:var(--accent)}
.err{padding:20px;font-size:16px;color:var(--dark_foreground)}
`

export default (root, post) => {
  const h = (tag, cls, parent, text) => {
    const e = document.createElement(tag)
    if (cls) e.className = cls
    if (text) e.textContent = text
    parent?.append(e)
    return e
  }
  const send = (...b) => post(new Uint8Array(b))
  root.replaceChildren(h('style', '', null, CSS))
  const gs = h('div', 'gs', root), side = h('div', 'side', gs), list = h('div', 'list', gs)
  const count = h('h2', '', side), label = h('h3', '', side)
  const gm = h('div', 'gm', side), gmName = h('span', '', null)
  gm.append(h('b', '', null, 'Game mode'), gmName)
  const state = h('p', '', side)
  h('button', 'gl', side, 'Open Steam').onclick = () => send(0)
  const bp = h('button', 'gl', side, 'Big Picture')
  bp.onclick = () => send(1)
  const size = b => b >= 1e9 ? `${(b / 1e9).toFixed(1)} GB` : `${Math.max(1, b / 1e6 | 0)} MB`
  const when = t => {
    if (!t) return 'Never played'
    const s = Date.now() / 1000 - t
    return s < 3600 ? `${Math.max(1, s / 60 | 0)} min ago` : s < 86400 ? `${s / 3600 | 0} h ago`
      : s < 7 * 86400 ? `${s / 86400 | 0} d ago` : new Date(t * 1000).toLocaleDateString(undefined, { month: 'short', day: 'numeric' })
  }
  let last = ''

  return data => {
    const { steam, game, console: tv, apps } = JSON.parse(new TextDecoder().decode(data))
    const where = tv ? `the console screen (${tv})` : 'the desktop'
    bp.textContent = tv ? 'Big Picture on the console screen' : 'Big Picture'
    gm.hidden = game == null
    gmName.textContent = game || 'Game'
    count.textContent = apps.length
    label.textContent = `game${apps.length == 1 ? '' : 's'} installed`
    state.textContent = steam ? `Steam is running. Tap a game to play it on ${where}.`
      : 'Steam is closed; tapping a game starts it, then the game.'
    // The list only changes when the library does: keep the scroll position otherwise.
    const key = JSON.stringify(apps) + game
    if (key == last) return
    last = key
    if (!apps.length) return list.replaceChildren(h('div', 'err', null, 'No games installed yet. Open Steam to install one.'))
    list.replaceChildren(...apps.map(([id, name, bytes, played]) => {
      const r = h('button', 'row gl')
      if (game && game == name) r.classList.add('on')
      h('span', '', r, name)
      h('time', '', r, when(played))
      h('small', '', r, size(bytes))
      r.onclick = () => (r.classList.add('on'), send(2, ...new TextEncoder().encode(String(id))))
      return r
    }))
  }
}
