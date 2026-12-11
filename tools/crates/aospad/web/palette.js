// The palette tab: the desktop's command palette. Wire format: src/palette.rs.
// Tap a result to see it large beside the list (wide screens; tap again runs it),
// type a sum or a conversion for the calculator, or ask your agent about any result.
const CSS = `
.pl{flex:1;min-height:0;display:flex;flex-direction:column;padding:8px 20px 20px;gap:10px}
.pl .top{display:flex;align-items:center;gap:16px;height:64px;flex:none;padding:0 20px;background:var(--dark_background)}
.pl .top>b{color:var(--accent);font-size:22px}
.pl .top>small{font-size:11px;letter-spacing:.14em;color:var(--dark_foreground);white-space:nowrap}
.pl input{flex:1;min-width:0;height:100%;font-size:22px;color:var(--bright_foreground);caret-color:var(--accent);outline:0;-webkit-user-select:text;user-select:text;touch-action:manipulation}
.pl input::placeholder{color:var(--dark_foreground)}
.pl .tabs{position:relative;display:flex;height:40px;flex:none}
.pl .tabs button{position:relative;z-index:1;padding:0 14px;font-size:12px;letter-spacing:.14em;text-transform:uppercase;color:var(--dark_foreground);transition:color .2s}
.pl .tabs button.on{color:var(--background)}
.pl .tabs s{position:absolute;top:0;bottom:0;left:var(--x,0);width:var(--w,0);background:var(--accent);transition:left .45s var(--ease),width .45s var(--ease)}
.pl .body{flex:1;min-height:0;display:flex;gap:2px}
.pl ul{flex:1;min-width:0;overflow-y:auto;list-style:none;touch-action:pan-y;-webkit-overflow-scrolling:touch}
.pl li{display:flex;align-items:baseline;gap:14px;height:56px;padding:0 20px;line-height:56px;white-space:nowrap}
.pl ul.in li{animation:pl-in .35s var(--ease) both;animation-delay:calc(var(--i,0) * 18ms)}
@keyframes pl-in{from{opacity:0;transform:translateY(8px)}}
.pl li>em{flex:none;width:34px;font-style:normal;font-size:10px;letter-spacing:.14em;color:var(--dark_foreground)}
.pl li.Agent>em,.pl li.Calc>em{color:var(--accent)}
.pl li b{font-size:17px;font-weight:500;color:var(--bright_foreground);overflow:hidden;text-overflow:ellipsis;flex:none;max-width:60%}
.pl li b u{color:var(--accent);text-decoration-color:var(--accent);text-underline-offset:5px}
.pl li span{flex:1;min-width:0;font-size:14px;color:var(--dark_foreground);overflow:hidden;text-overflow:ellipsis}
.pl li i{font-style:normal;font-size:13px;color:var(--dark_foreground)}
.pl li i.on{background:var(--accent);color:var(--background);padding:0 8px;line-height:20px;font-size:10px;letter-spacing:.14em}
.pl li.sel,.pl li:active,.pl li.ran{background:color-mix(in srgb,var(--accent) 14%,transparent);box-shadow:inset 2px 0 var(--accent)}
.pl li.ran *{color:var(--bright_foreground)}
.pl p{padding:20px;color:var(--dark_foreground);font-size:16px}
.pl aside{display:none;flex:0 0 44%;min-width:0;overflow-y:auto;padding:24px;background:var(--dark_background);animation:pl-in .3s var(--ease)}
.pl.wide aside.on{display:block}
.pl aside h6{font-size:10px;letter-spacing:.14em;text-transform:uppercase;color:var(--accent);font-weight:500}
.pl aside .tt{margin:12px 0 18px;font-size:20px;font-weight:500;color:var(--bright_foreground);overflow-wrap:anywhere}
.pl aside .big{font-size:40px;color:var(--accent);margin-bottom:16px;overflow-wrap:anywhere}
.pl aside dl{display:grid;grid-template-columns:96px 1fr;gap:8px 0;margin-bottom:16px}
.pl aside dt{font-size:10px;letter-spacing:.14em;text-transform:uppercase;color:var(--dark_foreground);line-height:18px}
.pl aside dd{font-size:14px;overflow-wrap:anywhere}
.pl aside pre{font:inherit;font-size:12.5px;line-height:18px;color:var(--foreground);opacity:.85;white-space:pre-wrap;overflow-wrap:anywhere;margin-bottom:16px}
.pl .sw{display:flex;gap:4px;margin-bottom:18px}.pl .sw i{flex:1;max-width:40px;height:56px}
.pl .map{position:relative;aspect-ratio:16/9;max-height:150px;margin-bottom:18px}
.pl .map i{position:absolute;box-shadow:inset 0 0 0 1px var(--dark_foreground)}
.pl .map i.me{background:color-mix(in srgb,var(--accent) 22%,transparent);box-shadow:inset 0 0 0 1px var(--accent)}
.pl .keys{display:flex;gap:10px;margin-bottom:18px}.pl .keys kbd{font:inherit;padding:0 14px;line-height:44px;background:var(--lighter_background);letter-spacing:.14em;text-transform:uppercase}
.pl .acts{display:flex;flex-wrap:wrap;gap:8px;margin-top:8px}
.pl aside button{height:44px;padding:0 18px;font-size:12px;letter-spacing:.14em;text-transform:uppercase;color:var(--bright_foreground)}
.pl aside button.go{background:var(--accent);color:var(--background)}
.pl .ask{display:flex;gap:8px;margin-top:16px;height:44px}
.pl .ask input{font-size:15px;padding:0 12px;background:var(--background);height:auto}
`
const TABS = [['All'], ['Apps', 'App'], ['Windows', 'Window'], ['Settings', 'Setting'], ['Keys', 'Keybind'], ['Files', 'File'], ['Clips', 'Clip']]
const TAG = { App: 'APP', Window: 'WIN', Setting: 'SET', Keybind: 'KEY', File: 'FILE', Clip: 'CLIP', Calc: '=', Agent: 'AI' }

// aospal's matching (items.rs fuzzy): letters in order; runs, word starts and the
// start score most, skipped letters cost a little. [score, matched indexes] or null.
const fuzzy = (q, s) => {
  if (!q) return [0, []]
  const l = s.toLowerCase(), m = q.length, n = s.length
  if (m > n) return null
  const bonus = j => !j ? 24 : !/[\p{L}\p{N}]/u.test(s[j - 1]) ? 12 : /\p{Ll}/u.test(s[j - 1]) && /\p{Lu}/u.test(s[j]) ? 10 : 0
  const best = Array.from({ length: m }, () => new Array(n).fill(-Infinity)), from = best.map(r => r.map(() => 0))
  for (let i = 0; i < m; i++) {
    let gap = [-Infinity, 0]
    for (let j = i; j < n; j++) {
      if (i && j >= 2 && best[i - 1][j - 2] + j - 2 > gap[0]) gap = [best[i - 1][j - 2] + j - 2, j - 2]
      if (l[j] != q[i]) continue
      const here = 16 + bonus(j)
      if (!i) { best[i][j] = here - Math.min(j, 15); continue }
      const run = best[i - 1][j - 1] + 18 + here, skip = gap[0] - (j - 1) + here
      if (run == -Infinity && skip == -Infinity) continue
      ;[best[i][j], from[i][j]] = skip > run ? [skip, gap[1]] : [run, j - 1]
    }
  }
  let j = 0
  for (let k = 1; k < n; k++) if (best[m - 1][k] > best[m - 1][j]) j = k
  if (best[m - 1][j] == -Infinity) return null
  const score = best[m - 1][j] - Math.floor(n / 3), hit = []
  for (let i = m - 1; i >= 0; i--) hit.push(j), j = from[i][j]
  return [score, hit]
}

export default (root, post) => {
  const h = (tag, cls, parent, text) => {
    const e = document.createElement(tag)
    if (cls) e.className = cls
    if (text != null) e.textContent = text
    parent?.append(e)
    return e
  }
  const send = s => post(new TextEncoder().encode(s))
  root.replaceChildren(h('style', '', null, CSS))
  const pl = h('div', 'pl', root), top = h('div', 'top', pl)
  h('b', '', top, '>')
  const input = h('input', '', top), stat = h('small', '', top)
  input.placeholder = 'Search apps, windows, settings and files'
  input.enterKeyHint = 'go'
  input.autocapitalize = 'off'
  input.spellcheck = false
  const tabs = h('div', 'tabs', pl), mark = h('s', '', tabs)
  const body = h('div', 'body', pl), list = h('ul', '', body), side = h('aside', '', body)
  // ag: the desktop's "ask your agent" row (k 'Agent'), none without an agent.
  let items = [], ag, tab = 0, sel = null, calc = null, found = []
  const wide = () => pl.classList.toggle('wide', root.clientWidth >= 900)
  new ResizeObserver(wide).observe(root)
  const tb = TABS.map(([n], i) => {
    const b = h('button', '', tabs, n)
    b.onclick = () => (tab = i, show())
    return b
  })
  const run = (li, id) => (li && (li.classList.add('ran'), setTimeout(() => li.classList.remove('ran'), 400)), send(id))
  const lit = (b, t, hit) => {
    const on = new Set(hit)
    let run = ''
    const flush = u => run && (u ? h('u', '', b, run) : b.append(run), run = '')
    ;[...t].forEach((c, i) => {
      if (i && on.has(i) != on.has(i - 1)) flush(on.has(i - 1))
      run += c
    })
    flush(on.has(t.length - 1))
  }
  const pick = (li, it) => {
    // Wide: the first tap shows it, the second runs it. Narrow: tap runs.
    if (!pl.classList.contains('wide') || sel?.id == it.id) return run(li, it.id)
    sel = it
    list.querySelectorAll('.sel').forEach(e => e.classList.remove('sel'))
    li.classList.add('sel')
    if (it.k == 'Calc' || it.k == 'Agent') preview(it, null)
    else send('?' + it.id)
  }
  const preview = (it, d) => {
    side.replaceChildren()
    side.classList.add('on')
    side.style.animation = 'none', side.offsetWidth, side.style.animation = ''
    h('h6', '', side, it.k == 'Agent' ? ag?.h || 'Agent' : it.k)
    h('div', 'tt', side, it.k == 'Calc' ? calc.expr + ' =' : it.t)
    if (it.k == 'Calc') {
      h('div', 'big', side, calc.value)
      d = { verb: 'Copy', facts: calc.table }
    }
    if (it.k == 'Agent') d = { verb: 'Ask', body: [input.value.trim()] }
    if (!d) return
    if (d.big) h('div', 'big', side, d.big)
    if (d.swatch?.length) { const s = h('div', 'sw', side); d.swatch.forEach(c => h('i', '', s).style.background = c) }
    if (d.map?.length) {
      const m = h('div', 'map gl', side)
      d.map.forEach(([x, y, w, hh, me]) => h('i', me ? 'me' : '', m).style.cssText = `left:${x * 100}%;top:${y * 100}%;width:${w * 100}%;height:${hh * 100}%`)
    }
    if (d.keys?.length) { const k = h('div', 'keys', side); d.keys.forEach(x => h('kbd', 'gl', k, x)) }
    if (d.facts?.length) { const dl = h('dl', '', side); d.facts.forEach(([k, v]) => (h('dt', '', dl, k), h('dd', '', dl, v))) }
    if (d.body?.filter(Boolean).length) h('pre', '', side, d.body.join('\n'))
    const acts = h('div', 'acts', side)
    const go = h('button', 'go gl', acts, d.verb)
    go.onclick = () => run(null, it.k == 'Calc' ? '=:' + calc.value : it.id)
    if (d.alt) h('button', 'gl', acts, d.alt[0]).onclick = () => run(null, d.alt[1])
    // Ask your agent about it, with what it is (and its folder) attached.
    if (d.ask && ag) {
      const f = h('div', 'ask', side), q = h('input', 'gl', f), b = h('button', 'go gl', f, ag.t)
      q.placeholder = 'Ask about it'
      q.enterKeyHint = 'send'
      b.onclick = () => (send(d.ask.replace('{q}', q.value.trim() || 'Take a look at this.')), q.value = '')
      q.onkeydown = e => e.key == 'Enter' && b.click()
    }
  }
  const show = () => {
    tb.forEach((b, i) => b.classList.toggle('on', i == tab))
    mark.style.cssText = `--x:${tb[tab].offsetLeft}px;--w:${tb[tab].offsetWidth}px`
    const t0 = performance.now(), raw = input.value.trim(), q = raw.toLowerCase(), kind = TABS[tab][1]
    // Keywords, an app's or a file's place: the words as typed.
    const weak = s => s.toLowerCase().includes(q) ? [fuzzy(q, s)[0] / 2 - 20, []] : null
    found = items
      .filter(it => !kind || it.k == kind)
      .map(it => [fuzzy(q, it.t) ?? (/Window|Clip|File/.test(it.k) ? weak(it.s) : null), it])
      .filter(([m]) => m)
      .sort((a, b) => b[0][0] - a[0][0])
      .slice(0, 200)
      .map(([m, it]) => ({ ...it, hit: m[1] }))
    if (!kind && raw) {
      if (calc && calc.q == raw) found.unshift({ k: 'Calc', t: '= ' + calc.value, s: calc.expr, h: '', id: '=:' + calc.value })
      if (ag) found.push({ ...ag, s: raw, id: 'c:' + raw })
    }
    stat.textContent = items.length ? `${found.length} · ${(performance.now() - t0).toFixed(1)} MS` : ''
    list.replaceChildren(...found.map((it, i) => {
      const li = h('li', it.k)
      li.style.setProperty('--i', Math.min(i, 12))
      h('em', '', li, TAG[it.k] || '')
      lit(h('b', '', li), it.t, it.hit || [])
      h('span', '', li, it.s)
      h('i', it.h == 'ON' ? 'on' : '', li, it.h || '')
      li.onclick = () => pick(li, it)
      if (sel?.id == it.id) li.classList.add('sel')
      return li
    }))
    if (!found.length) list.append(h('p', '', null, items.length ? 'Nothing matches' : 'Loading…'))
  }
  input.oninput = () => {
    const q = input.value.trim()
    if (q) send('#' + q)
    else calc = null
    show()
  }
  input.onkeydown = e => e.key == 'Enter' && list.querySelector('li')?.click()
  wide()
  show()
  return data => {
    const m = JSON.parse(new TextDecoder().decode(data))
    if (Array.isArray(m)) {
      // The first list rows in one after another; later ones just update.
      if (!items.length) list.classList.add('in'), setTimeout(() => list.classList.remove('in'), 700)
      ag = m.find(it => it.k == 'Agent')
      items = m.filter(it => it != ag)
      input.placeholder = 'Search apps, windows, settings, files' + (ag ? `, or ${ag.t[0].toLowerCase() + ag.t.slice(1)}` : '')
    } else if ('calc' in m) {
      calc = m.calc && { ...m.calc, q: m.q }
    } else if (m.id == sel?.id) {
      return preview(sel, m.detail)
    }
    show()
  }
}
