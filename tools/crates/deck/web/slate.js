// The Slate tab (module "slate"): the desktop's files, folders and shortcuts where they sit
// on its grid; tap one to open it on the desktop. Send files from this device onto the
// desktop, and free a workspace's windows (they float) or tile them again. Wire format:
// tools/crates/slate/src/feed.rs.
const CSS = `
.sl8{flex:1;min-height:0;display:flex;gap:28px;padding:8px 20px 20px}
.sl8 .side{width:320px;flex:none;display:flex;flex-direction:column;gap:3px;overflow-y:auto}
.sl8 h2{font-size:64px;font-weight:200;letter-spacing:-.04em;color:var(--bright_foreground)}
.sl8 h3{font-size:16px;color:var(--foreground);margin-bottom:14px}
.sl8 h5{margin:18px 0 6px;font-size:11px;font-weight:500;letter-spacing:.14em;text-transform:uppercase;color:var(--accent)}
.sl8 .side>button{height:56px;padding:0 18px;text-align:left;font-size:16px;color:var(--foreground)}
.sl8 .up{font-size:13px;color:var(--dark_foreground);min-height:20px;margin-top:6px}
.sl8 .w{display:flex;align-items:center;justify-content:space-between;height:52px;padding:0 16px;font-size:15px;color:var(--foreground);text-align:left}
.sl8 .w.on span:first-child{color:var(--accent)}
.sl8 .w i{font-style:normal;font-size:11px;letter-spacing:.14em;text-transform:uppercase;padding:4px 9px;color:var(--dark_foreground);background:color-mix(in srgb,var(--foreground) 8%,transparent)}
.sl8 .w i.free{color:var(--background);background:var(--accent)}
.sl8 .grid{flex:1;min-width:0;overflow:auto;touch-action:pan-x pan-y;display:grid;grid-auto-columns:104px;grid-auto-rows:112px;gap:3px;align-content:start}
.sl8 .it{display:flex;flex-direction:column;align-items:center;justify-content:flex-start;gap:8px;padding:14px 6px 8px;color:var(--foreground);overflow:hidden}
.sl8 .it b{font-family:Mono;font-weight:400;font-size:40px;line-height:44px;color:var(--foreground)}
.sl8 .it.k0 b{color:var(--accent)}
.sl8 .it.k1 b{color:var(--bright_foreground)}
.sl8 .it span{font-size:12px;line-height:1.3;text-align:center;overflow-wrap:anywhere;display:-webkit-box;-webkit-line-clamp:2;-webkit-box-orient:vertical;overflow:hidden}
.sl8 .it.on{background:var(--accent);color:var(--background)}
.sl8 .it.on b{color:var(--background)}
.sl8 .err{padding:20px;font-size:16px;color:var(--dark_foreground)}
`
// Sent in pieces small enough for one message each.
const CHUNK = 36000

export default (root, post) => {
  const h = (tag, cls, parent, text) => {
    const e = document.createElement(tag)
    if (cls) e.className = cls
    if (text) e.textContent = text
    parent?.append(e)
    return e
  }
  const send = s => post(new TextEncoder().encode(s))
  root.replaceChildren(h('style', '', null, CSS))
  const sl = h('div', 'sl8', root), side = h('div', 'side', sl), grid = h('div', 'grid', sl)
  const count = h('h2', '', side), label = h('h3', '', side)
  const pick = h('input', '', null)
  pick.type = 'file'
  pick.multiple = true
  pick.hidden = true
  side.append(pick)
  const upBtn = h('button', 'gl', side, 'Send files to the desktop')
  const up = h('p', 'up', side)
  upBtn.onclick = () => pick.click()
  h('h5', '', side, 'Workspaces')
  const wsList = h('div', '', side)
  wsList.style.cssText = 'display:flex;flex-direction:column;gap:3px'
  h('p', 'up', side, 'Free: every window floats; drag one with Super and the left button.')

  const b64 = bytes => {
    let s = ''
    for (let i = 0; i < bytes.length; i += 0x8000) s += String.fromCharCode(...bytes.subarray(i, i + 0x8000))
    return btoa(s)
  }
  pick.onchange = async () => {
    const files = [...pick.files]
    pick.value = ''
    for (const [n, f] of files.entries()) {
      const name = f.name.replace(/[\/\t\n]/g, '_').replace(/^\.+/, '')
      for (let off = 0; off < f.size || off == 0; off += CHUNK) {
        const part = new Uint8Array(await f.slice(off, off + CHUNK).arrayBuffer())
        send(`put ${off}\t${name}\t${b64(part)}`)
        up.textContent = `Sending ${name} (${n + 1}/${files.length}) ${Math.min(100, Math.round((off + part.length) / Math.max(1, f.size) * 100))}%`
        // Let the socket drain between pieces.
        await new Promise(r => setTimeout(r, 0))
        if (f.size == 0) break
      }
      send(`done ${name}`)
    }
    up.textContent = files.length ? `Sent ${files.length} file${files.length == 1 ? '' : 's'} to the desktop` : ''
  }

  let last = ''
  return data => {
    const s = JSON.parse(new TextDecoder().decode(data))
    count.textContent = s.items.length
    label.textContent = `item${s.items.length == 1 ? '' : 's'} on the desktop`
    wsList.replaceChildren(...s.ws.map(([name, wins, free]) => {
      const r = h('button', 'w gl' + (name == s.on ? ' on' : ''))
      h('span', '', r, `${/^\d+$/.test(name) ? 'Workspace ' : ''}${name} · ${wins} window${wins == 1 ? '' : 's'}`)
      h('i', free ? 'free' : '', r, free ? 'Free' : 'Tiled')
      r.onclick = () => send(`free ${name}`)
      return r
    }))
    const key = JSON.stringify(s.items)
    if (key == last) return
    last = key
    if (!s.items.length) return grid.replaceChildren(h('div', 'err', null, 'The desktop is empty. Send files from here, or drop them on the desktop.'))
    grid.replaceChildren(...s.items.map(([name, text, kind, glyph, col, row]) => {
      const t = h('button', `it gl k${kind}`)
      t.style.gridColumn = col + 1
      t.style.gridRow = row + 1
      h('b', '', t, String.fromCodePoint(glyph))
      h('span', '', t, text)
      t.onclick = () => {
        grid.querySelectorAll('.on').forEach(e => e.classList.remove('on'))
        t.classList.add('on')
        send(`open ${name}`)
      }
      return t
    }))
  }
}
