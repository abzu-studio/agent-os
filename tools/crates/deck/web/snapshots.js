// The snapshots tab: the system snapshots, newest first, each a boot menu entry. Wire format: src/snap.rs.
const CSS = `
.sn{flex:1;min-height:0;display:flex;gap:28px;padding:8px 20px 20px}
.side{width:340px;display:flex;flex-direction:column;gap:3px}
.side p{color:var(--dark_foreground);font-size:15px;line-height:1.45;margin-bottom:12px}
.side h2{font-size:64px;font-weight:200;letter-spacing:-.04em;color:var(--bright_foreground)}
.side h3{font-size:16px;color:var(--foreground);margin-bottom:14px}
.side button{height:56px;padding:0 18px;text-align:left;font-size:16px;color:var(--foreground)}
.side button.on{background:var(--accent);color:var(--background)}
.list{flex:1;min-height:0;overflow-y:auto;touch-action:pan-y;display:flex;flex-direction:column;gap:3px}
.row{display:grid;grid-template-columns:84px 1fr auto;align-items:baseline;gap:4px 18px;padding:14px 18px;background:var(--dark_background)}
.row b{grid-row:span 2;font-size:30px;font-weight:200;color:var(--muted)}
.row span{font-size:16px;color:var(--bright_foreground);white-space:nowrap;overflow:hidden;text-overflow:ellipsis}
.row small{grid-column:2/4;font-size:14px;color:var(--dark_foreground);white-space:nowrap;overflow:hidden;text-overflow:ellipsis}
.row time{font-size:15px;color:var(--foreground)}
.row:first-child{background:var(--selection)}
.row:first-child b{color:var(--accent)}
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
  root.replaceChildren(h('style', '', null, CSS))
  const sn = h('div', 'sn', root), side = h('div', 'side', sn), list = h('div', 'list', sn)
  const count = h('h2', '', side), label = h('h3', '', side)
  h('p', '', side, 'Taken before every update and install. To go back, restart and pick one under Snapshots in the boot menu.')
  const take = h('button', 'gl', side, 'Take a snapshot')
  take.onclick = () => (take.classList.add('on'), take.textContent = 'Taking…', post(new Uint8Array([0])))
  const when = d => {
    const t = new Date(d.replace(' ', 'T')), s = (Date.now() - t) / 1000
    return s < 3600 ? `${Math.max(1, s / 60 | 0)} min ago` : s < 86400 ? `${s / 3600 | 0} h ago`
      : t.toLocaleDateString(undefined, { month: 'short', day: 'numeric' })
  }

  return data => {
    const j = JSON.parse(new TextDecoder().decode(data))
    take.classList.remove('on'), take.textContent = 'Take a snapshot'
    if (j.error) return list.replaceChildren(h('div', 'err', null, j.error)), count.textContent = label.textContent = ''
    const all = Object.values(j)[0] ?? []
    // The boot menu lists "single" and "pre" snapshots; a "post" only names what the update changed.
    const after = new Map(all.filter(s => s.type == 'post').map(s => [s['pre-number'], s.description]))
    const shown = all.filter(s => s.number && s.type != 'post').reverse()
    count.textContent = shown.length
    label.textContent = `snapshot${shown.length == 1 ? '' : 's'} in the boot menu`
    list.replaceChildren(...shown.map(s => {
      const r = h('div', 'row')
      h('b', '', r, s.number)
      h('span', '', r, s.type == 'pre' ? `Before ${s.description || 'an update'}` : s.description || 'Snapshot')
      h('time', '', r, when(s.date))
      h('small', '', r, after.get(s.number) || (s.type == 'pre' ? 'Update under way' : new Date(s.date.replace(' ', 'T')).toLocaleString(undefined, { weekday: 'short', month: 'short', day: 'numeric', hour: 'numeric', minute: '2-digit' })))
      return r
    }))
  }
}
