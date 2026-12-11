// The desktop tab: Hyprland workspaces and the focused window. Wire format: src/desktop.rs.
const CSS = `
.dk{flex:1;min-height:0;display:flex;gap:28px;padding:8px 20px 20px}
.ws{flex:1;display:grid;grid-template:repeat(3,1fr) .55fr/repeat(3,1fr);gap:3px}
.ws .mod,.ws .md,.ws .lk{flex-direction:row;align-items:flex-end;gap:16px}
.ws .mod b,.ws .md b,.ws .lk b{position:static;font-size:30px;margin-right:auto}
.ws .md b,.ws .lk b{color:var(--foreground)}
.t{position:relative;display:flex;flex-direction:column;justify-content:flex-end;gap:4px;padding:16px 18px;text-align:left;background:var(--dark_background);color:var(--dark_foreground)}
.t b{position:absolute;top:10px;left:16px;font-size:64px;font-weight:200;letter-spacing:-.04em;color:var(--muted)}
.t span{font-size:15px;color:var(--foreground);white-space:nowrap;overflow:hidden;text-overflow:ellipsis}
.t.used b{color:var(--foreground)}
.t.on{background:var(--selection)}
.t.on b{color:var(--bright_foreground)}
.moving .t{background:color-mix(in srgb,var(--accent) 8%,var(--dark_background))}
.moving .t.on{opacity:.4}
.win{width:340px;display:flex;flex-direction:column;gap:3px}
.win p{color:var(--dark_foreground);margin-bottom:6px}
.win h2{font-size:24px;font-weight:600;line-height:1.15;color:var(--bright_foreground);max-height:3.45em;overflow:hidden}
.win .app{color:var(--accent)}
.win button{height:56px;padding:0 18px;text-align:left;font-size:16px;background:var(--dark_background);color:var(--foreground)}
.win button.on{background:var(--accent);color:var(--background)}
.card{padding:14px 16px 16px;margin:0 -16px 22px;touch-action:none}
.card .app{margin:6px 0 0}
.card small{display:block;margin-top:12px;color:var(--dark_foreground)}
.ghost{position:fixed;z-index:9;pointer-events:none;transform:translate(-50%,-130%);max-width:300px;padding:10px 14px;white-space:nowrap;overflow:hidden;text-overflow:ellipsis;font-size:16px;background:var(--dark_background);color:var(--bright_foreground);box-shadow:0 14px 36px color-mix(in srgb,var(--darker_background) 80%,transparent)}
.win.none small{visibility:hidden}
.t.drop{background:color-mix(in srgb,var(--accent) 22%,var(--dark_background))}
.win .close{margin-top:auto;color:var(--red)}
.win .close.armed{background:var(--red);color:var(--background)}
.win.none button{opacity:.3;pointer-events:none}
.gm{margin:0 -16px 22px;padding:14px 16px;background:var(--accent);color:var(--background)}
.gm b{display:block;font-size:13px;font-weight:600;letter-spacing:.08em;text-transform:uppercase;opacity:.8}
.bt{display:flex;align-items:baseline;gap:10px;margin:0 0 18px;color:var(--foreground)}
.bt b{font-size:28px;font-weight:300;color:var(--bright_foreground)}
.bt.chg b{color:var(--accent)}
.bt.low b{color:var(--signal)}
.gm span{display:block;margin-top:4px;font-size:20px;font-weight:600;white-space:nowrap;overflow:hidden;text-overflow:ellipsis}
`

export default (root, post) => {
  const h = (tag, cls, parent, text) => {
    const e = document.createElement(tag)
    if (cls) e.className = cls
    if (tag == 'button' && !/^(nm|sub|t$)/.test(cls)) e.classList.add('gl')
    if (text) e.textContent = text
    parent?.append(e)
    return e
  }
  const send = (...b) => post(new Uint8Array(b))
  let moving = false
  root.replaceChildren(h('style', '', null, CSS))
  const dk = h('div', 'dk', root), grid = h('div', 'ws', dk), side = h('div', 'win', dk)
  const move = on => (dk.classList.toggle('moving', moving = on), mv.classList.toggle('on', on))
  // Workspaces 1-9, then the modules workspace (n 0) across the bottom.
  const NS = [1, 2, 3, 4, 5, 6, 7, 8, 9, 0]
  const tiles = NS.map(n => {
    const t = h('button', 't', grid)
    if (!n) t.classList.add('mod')
    h('b', '', t, n || 'Modules')
    t.onclick = () => (send(moving ? 1 : 0, n), move(false))
    return [t, h('span', '', t), h('span', '', t)]
  })
  // Light/dark, as the bar's sun/moon: held until the next scheduled switch.
  const md = h('button', 't', grid), mdName = h('b', '', md), mdTo = h('span', '', md)
  md.classList.add('md')
  md.onclick = () => send(5)
  // Lock, as Super+L: the password is only ever typed at the desktop.
  const lk = h('button', 't', grid)
  lk.classList.add('lk'), h('b', '', lk, 'Lock'), h('span', '', lk, 'Password at the desktop')
  lk.onclick = () => send(6)
  // A laptop's battery, as in the bar: the accent while charging, the signal colour when low.
  const bt = h('div', 'bt', side), btPct = h('b', '', bt), btSt = h('span', '', bt)
  // Auto game mode (gaming module): shown while a fullscreen game holds it.
  const gm = h('div', 'gm', side), gmName = h('span', '', null)
  gm.append(h('b', '', null, 'Game mode'), gmName)
  h('p', '', side, 'Focused window')
  // Drag the focused window onto a workspace tile to move it there.
  const card = h('div', 'card', side), title = h('h2', '', card), app = h('div', 'app', card)
  h('small', '', card, 'Drag onto a workspace to move it')
  card.onpointerdown = ev => {
    if (side.classList.contains('none')) return
    card.setPointerCapture(ev.pointerId)
    let ghost, over
    card.onpointermove = m => {
      if (!ghost && Math.hypot(m.clientX - ev.clientX, m.clientY - ev.clientY) < 8) return
      ghost ||= root.appendChild(h('div', 'ghost', null, title.textContent))
      ghost.style.left = m.clientX + 'px', ghost.style.top = m.clientY + 'px'
      over = tiles.findIndex(([t]) => t.contains(document.elementFromPoint(m.clientX, m.clientY)))
      tiles.forEach(([t], i) => t.classList.toggle('drop', i == over))
    }
    card.onpointerup = () => ghost && over >= 0 && send(1, NS[over])
    card.onlostpointercapture = () => (card.onpointermove = null, ghost?.remove(), tiles.forEach(([t]) => t.classList.remove('drop')))
  }
  const fs = h('button', '', side, 'Fullscreen'), fl = h('button', '', side, 'Float'), mv = h('button', '', side, 'Move to workspace')
  fs.onclick = () => send(2)
  fl.onclick = () => send(3)
  mv.onclick = () => move(!moving)
  // Closing a window takes a deliberate hold, never a stray tap.
  const close = h('button', 'close', side, 'Hold to close')
  let t
  close.onpointerdown = () => (close.classList.add('armed'), t = setTimeout(() => send(4), 600))
  close.onpointerup = close.onpointercancel = () => (close.classList.remove('armed'), clearTimeout(t))

  return data => {
    const { ws, on, win, light, game, bat } = JSON.parse(new TextDecoder().decode(data))
    bt.hidden = !bat
    if (bat) {
      const [pct, chg, plugged] = bat
      btPct.textContent = pct + '%'
      btSt.textContent = chg ? 'Charging' : plugged ? 'Plugged in' : 'On battery'
      bt.classList.toggle('chg', chg)
      bt.classList.toggle('low', !plugged && pct <= 15)
    }
    gm.hidden = game == null
    gmName.textContent = game || 'Game'
    mdName.textContent = light ? 'Light' : 'Dark'
    mdTo.textContent = `Tap for ${light ? 'dark' : 'light'}`
    for (const [i, [t, top, sub]] of tiles.entries()) {
      const is = w => NS[i] ? w?.id == NS[i] : w?.name == 'modules', w = ws?.find(is)
      t.classList.toggle('on', is(on))
      t.classList.toggle('used', !!w?.windows)
      top.textContent = w?.windows ? w.lastwindowtitle.trim() || 'Untitled' : ''
      sub.textContent = w?.windows ? `${w.windows} window${w.windows > 1 ? 's' : ''}` : 'Empty'
    }
    const has = !!win?.address
    side.classList.toggle('none', !has)
    title.textContent = has ? win.title.trim() || 'Untitled' : 'Nothing focused'
    app.textContent = has ? win.class : ''
    fs.classList.toggle('on', has && win.fullscreen > 0)
    fl.classList.toggle('on', has && win.floating)
  }
}
