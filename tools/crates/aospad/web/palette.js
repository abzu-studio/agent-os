// The palette tab: the desktop's command palette. Wire format: src/palette.rs.
const CSS = `
.pl{flex:1;min-height:0;display:flex;flex-direction:column;padding:8px 20px 20px;gap:10px}
.pl .top{display:flex;align-items:center;gap:16px;height:64px;flex:none;padding:0 6px 0 20px;background:var(--dark_background)}
.pl input{flex:1;min-width:0;height:100%;font-size:22px;color:var(--bright_foreground);caret-color:var(--accent);outline:0;-webkit-user-select:text;user-select:text;touch-action:manipulation}
.pl input::placeholder{color:var(--dark_foreground)}
.pl .tabs{position:relative;display:flex;height:44px}
.pl .tabs button{position:relative;z-index:1;padding:0 14px;font-size:15px;color:var(--dark_foreground);transition:color .2s}
.pl .tabs button.on{color:var(--background)}
.pl .tabs s{position:absolute;top:0;bottom:0;left:var(--x,0);width:var(--w,0);background:var(--accent);transition:left .45s var(--ease),width .45s var(--ease)}
.pl ul{flex:1;min-height:0;overflow-y:auto;list-style:none;touch-action:pan-y;-webkit-overflow-scrolling:touch}
.pl li{display:flex;align-items:baseline;gap:14px;height:60px;padding:0 20px;line-height:60px;white-space:nowrap}
.pl li b{font-size:18px;font-weight:500;color:var(--bright_foreground);overflow:hidden;text-overflow:ellipsis;flex:none;max-width:60%}
.pl li span{flex:1;min-width:0;font-size:15px;color:var(--dark_foreground);overflow:hidden;text-overflow:ellipsis}
.pl li i{font-style:normal;font-size:14px;color:var(--dark_foreground)}
.pl li.c i{color:var(--accent)}
.pl li:active,.pl li.ran{background:color-mix(in srgb,var(--accent) 14%,transparent);box-shadow:inset 2px 0 var(--accent)}
.pl li:active *,.pl li.ran *{color:var(--bright_foreground)}
.pl p{padding:20px;color:var(--dark_foreground);font-size:16px}
`
const TABS = [['All'], ['Apps', 'App'], ['Windows', 'Window'], ['Settings', 'Setting'], ['Keys', 'Keybind'], ['Files', 'File']]

// As aospal's matching: prefix, word start, anywhere, then the letters in order.
const score = (q, s) => {
  if (!q) return 0
  s = s.toLowerCase()
  if (s.startsWith(q)) return 1000 - s.length
  const i = s.indexOf(q)
  if (i > 0) return (/[a-z0-9]/.test(s[i - 1]) ? 500 : 800) - i
  let at = 0, gaps = 0
  for (const c of q) {
    const j = s.indexOf(c, at)
    if (j < 0) return null
    gaps += Math.min(j - at, 8), at = j + 1
  }
  return 200 - gaps * 4
}

export default (root, post) => {
  const h = (tag, cls, parent, text) => {
    const e = document.createElement(tag)
    if (cls) e.className = cls
    if (text != null) e.textContent = text
    parent?.append(e)
    return e
  }
  root.replaceChildren(h('style', '', null, CSS))
  const pl = h('div', 'pl', root), top = h('div', 'top', pl)
  const input = h('input', '', top)
  input.placeholder = 'Search apps, windows, settings and files'
  input.enterKeyHint = 'go'
  input.autocapitalize = 'off'
  input.spellcheck = false
  const tabs = h('div', 'tabs', pl), mark = h('s', '', tabs), list = h('ul', '', pl)
  // ag: the desktop's "ask your agent" row (k 'Agent'), none without an agent.
  let items = [], ag, tab = 0
  const tb = TABS.map(([n], i) => {
    const b = h('button', '', tabs, n)
    b.onclick = () => (tab = i, show())
    return b
  })
  const run = (li, id) => (li.classList.add('ran'), setTimeout(() => li.classList.remove('ran'), 400), post(new TextEncoder().encode(id)))
  const show = () => {
    tb.forEach((b, i) => b.classList.toggle('on', i == tab))
    mark.style.cssText = `--x:${tb[tab].offsetLeft}px;--w:${tb[tab].offsetWidth}px`
    const q = input.value.trim().toLowerCase(), kind = TABS[tab][1]
    const found = items
      .filter(it => !kind || it.k == kind)
      .map(it => [score(q, it.t) ?? (it.k == 'Window' ? score(q, it.s) : null), it])
      .filter(([s]) => s != null)
      .sort((a, b) => b[0] - a[0])
      .slice(0, 200)
      .map(([, it]) => it)
    if (!kind && q && ag) found.push({ ...ag, s: input.value.trim(), id: 'c:' + input.value.trim() })
    list.replaceChildren(...found.map(it => {
      const li = h('li', it.k == 'Agent' ? 'c' : '')
      h('b', '', li, it.t)
      h('span', '', li, it.s)
      h('i', '', li, it.h || it.k)
      li.onclick = () => run(li, it.id)
      return li
    }))
    if (!found.length) list.append(h('p', '', null, items.length ? 'Nothing matches' : 'Loading…'))
  }
  input.oninput = show
  input.onkeydown = e => e.key == 'Enter' && list.querySelector('li')?.click()
  show()
  return data => {
    items = JSON.parse(new TextDecoder().decode(data))
    ag = items.find(it => it.k == 'Agent')
    items = items.filter(it => it != ag)
    input.placeholder = 'Search apps, windows, settings, files' + (ag ? `, or ${ag.t[0].toLowerCase() + ag.t.slice(1)}` : '')
    show()
  }
}
