// The AirDrop tab: be visible to iPhones, iPads and Macs, answer what they
// send, and send received files on. Wire format: src/drop.rs (aosdrop's
// state JSON in, text commands out).
const CSS = `
.ad{flex:1;min-height:0;display:flex;gap:32px;padding:4px 20px 20px}
.side{width:360px;flex:none;display:flex;flex-direction:column;gap:6px}
.side h2{font-size:56px;font-weight:200;letter-spacing:-.04em;color:var(--bright_foreground)}
.side p{color:var(--dark_foreground);font-size:15px;line-height:1.45;margin-bottom:10px}
.side p.err{color:var(--red)}
.side button{height:56px;padding:0 18px;text-align:left;font-size:16px;color:var(--foreground)}
.side button.on{background:var(--grad);color:#fff;font-weight:600}
h3{margin:16px 0 4px;font-size:14px;letter-spacing:.12em;text-transform:uppercase;color:var(--dark_foreground)}
.rq{display:flex;flex-direction:column;gap:10px;padding:16px 18px;background:color-mix(in srgb,var(--accent) 18%,var(--dark_background))}
.rq b{font-size:17px;color:var(--bright_foreground)}
.rq small{font-size:14px;color:var(--foreground);overflow-wrap:anywhere}
.rq div{display:flex;gap:6px}
.rq button{flex:1;height:52px;text-align:center}
.rq .yes{background:var(--grad);color:#fff;font-weight:600}
.ls{flex:1;min-width:0;overflow-y:auto;touch-action:pan-y;display:flex;flex-direction:column;gap:3px}
.it{display:flex;align-items:stretch;flex:none;background:var(--dark_background)}
.it>button{flex:1;min-width:0;display:flex;flex-direction:column;gap:6px;padding:14px 18px;text-align:left}
.it p{font-size:17px;color:var(--bright_foreground);white-space:nowrap;overflow:hidden;text-overflow:ellipsis}
.it small{font-size:13px;color:var(--dark_foreground)}
.it .to{flex:none;padding:0 20px;font-size:15px;color:var(--accent)}
.it.out small{color:var(--accent)}
.ls .none{margin:auto;color:var(--dark_foreground);font-size:16px;text-align:center;line-height:1.5}
.pk{position:absolute;inset:0;z-index:2;display:flex;align-items:center;justify-content:center;background:rgb(0 0 0/.35)}
.pk>div{width:min(560px,90%);display:flex;flex-direction:column;gap:3px;padding:20px;background:color-mix(in srgb,var(--background) 92%,transparent);-webkit-backdrop-filter:blur(24px);backdrop-filter:blur(24px)}
.pk button{height:60px;padding:0 18px;text-align:left;font-size:17px;color:var(--bright_foreground);background:var(--dark_background)}
.pk .x{margin-top:10px;background:none;color:var(--dark_foreground)}
.pk p{padding:12px 4px;color:var(--dark_foreground);font-size:15px}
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
  root.style.position = 'relative'
  const ad = h('div', 'ad', root), side = h('div', 'side', ad), ls = h('div', 'ls', ad)
  const big = h('h2', '', side), note = h('p', '', side)
  const vis = h('button', 'gl', side)
  const reqs = h('div', '', side)
  reqs.style.cssText = 'display:flex;flex-direction:column;gap:6px'
  let st = {}, picking = null, pk
  // The device sheet: nearby devices, live, while a file is being sent on.
  const sheet = () => {
    pk?.remove()
    pk = null
    if (!picking) return
    pk = h('div', 'pk', root)
    const box = h('div', '', pk)
    h('h3', '', box, 'AirDrop ' + picking.split('/').pop())
    for (const p of st.peers || []) h('button', 'gl', box, p.name).onclick = () => (send(`send ${p.id}\t${picking}`), picking = null, sheet())
    if (!st.peers?.length) h('p', '', box, st.radio == 'on' ? 'Looking for iPhones, iPads and Macs set to Everyone…' : 'Starting AirDrop…')
    h('button', 'x', box, 'Cancel').onclick = () => (picking = null, sheet())
  }
  let browse
  const draw = () => {
    const left = st.visible ? Math.max(0, st.visible - Date.now() / 1000) : 0
    big.textContent = left ? `${Math.ceil(left / 60)} min` : 'Off'
    note.className = st.error ? 'err' : ''
    note.textContent = st.error || (left
      ? 'Everyone nearby can AirDrop to the desktop. Files land in Downloads.'
      : 'iPhones, iPads and Macs can send here while this is on. Set theirs to Everyone to send to them.')
    vis.className = 'gl' + (left ? ' on' : '')
    vis.textContent = left ? 'Turn off' : 'Receive for 10 minutes'
    vis.onclick = () => send(left ? 'off' : 'on')
    reqs.replaceChildren()
    for (const r of st.requests || []) {
      const c = h('div', 'rq', reqs)
      h('b', '', c, `${r.sender} wants to AirDrop`)
      h('small', '', c, r.items.join(', '))
      const row = h('div', '', c)
      h('button', 'gl', row, 'Decline').onclick = () => send('decline ' + r.id)
      h('button', 'gl yes', row, 'Accept').onclick = () => send('accept ' + r.id)
    }
    ls.replaceChildren()
    for (const o of st.sends || []) {
      const it = h('div', 'it out', ls), b = h('button', '', it)
      h('p', '', b, o.items.join(', '))
      h('small', '', b, `${{ waiting: 'Starting', sending: 'Sending to', delivered: 'Sent to', declined: 'Declined by', failed: "Couldn't send to" }[o.status]} ${o.to}`)
    }
    if (!st.recent?.length && !st.sends?.length) h('div', 'none', ls, 'Nothing received yet.\nWhat iPhones, iPads and Macs send shows up here.')
    else if (st.recent?.length) h('h3', '', ls, 'Received')
    for (const r of st.recent || []) {
      const it = h('div', 'it', ls), b = h('button', '', it)
      h('p', '', b, r.path.split('/').pop())
      h('small', '', b, `${r.from} · ${new Date(r.at * 1000).toLocaleString(undefined, { month: 'short', day: 'numeric', hour: 'numeric', minute: '2-digit' })}`)
      b.onclick = () => send('open ' + r.path)
      if (r.path.startsWith('/')) h('button', 'to gl', it, 'AirDrop…').onclick = () => {
        picking = r.path
        send('browse')
        clearInterval(browse)
        browse = setInterval(() => picking ? send('browse') : clearInterval(browse), 10000)
        sheet()
      }
    }
    sheet()
  }
  const tick = setInterval(draw, 15000)
  return data => {
    if (!root.isConnected) return clearInterval(tick), clearInterval(browse)
    st = JSON.parse(new TextDecoder().decode(data))
    draw()
  }
}
