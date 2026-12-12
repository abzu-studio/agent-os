// aosclip for macOS: the menu-bar panel. History, captures, text from the
// screen and "ask your agent"; the app (App.swift) does the work.
import { useCallback, useState } from 'react'
import { HugeiconsIcon } from '@hugeicons/react'
import { AiMagicIcon, Camera01Icon, Delete02Icon, ScanImageIcon, Search01Icon } from '@hugeicons/core-free-icons'
import { GlassButton, GlassButtonGroup, GlassButtonGroupItem, GlassButtonGroupSeparator } from '@kit'
import { GlassInput } from '@kit/glass-input'
import { send, useFeed } from '@shell'

/** A panel under the menu bar: no title bar to leave room for. */
export const bar = false

export default function App() {
  const [items, setItems] = useState<[string, string][]>([])
  const [status, setStatus] = useState('')
  const [asking, setAsking] = useState(false)
  const [find, setFind] = useState('')
  const [q, setQ] = useState('')

  useFeed(useCallback((m: any) => {
    if (m.items) setItems(m.items)
    if (m.status !== undefined) setStatus(m.status)
    if (m.asking !== undefined) setAsking(m.asking)
  }, []))

  const f = find.toLowerCase()
  const shown = f ? items.filter(([, t]) => t.toLowerCase().includes(f)) : items

  return (
    <div className="flex min-h-0 flex-1 flex-col gap-3 p-4">
      <header className="flex items-center gap-2">
        <span className="font-display text-xl">Clipboard</span>
        <span className="num text-[13px] text-muted-foreground">{items.length}</span>
        <GlassButton size="sm" aria-label="Clear history" className="ml-auto w-8 !px-0" icon={<HugeiconsIcon icon={Delete02Icon} />} onClick={() => send({ clear: 1 })} />
      </header>
      <GlassInput className="w-full bg-muted" material="tinted" placeholder="Search" start={<HugeiconsIcon icon={Search01Icon} />} value={find} onChange={(e) => setFind(e.target.value)} />
      <GlassButtonGroup aria-label="Capture" className="w-full bg-white dark:bg-[#1c1d20] dark:text-white">
        <GlassButtonGroupItem className="flex-1" onClick={() => send({ shot: 'save' })}><HugeiconsIcon icon={Camera01Icon} />Capture</GlassButtonGroupItem>
        <GlassButtonGroupSeparator />
        <GlassButtonGroupItem className="flex-1" onClick={() => send({ shot: 'text' })}><HugeiconsIcon icon={ScanImageIcon} />Text</GlassButtonGroupItem>
        <GlassButtonGroupSeparator />
        <GlassButtonGroupItem className="flex-1 text-brand" onClick={() => send({ shot: 'ask' })}><HugeiconsIcon icon={AiMagicIcon} />Ask</GlassButtonGroupItem>
      </GlassButtonGroup>
      {asking && (
        <form onSubmit={(e) => (e.preventDefault(), send({ ask: q }), setQ(''))}>
          <GlassInput autoFocus className="w-full bg-muted" material="tinted" placeholder="Ask your agent (Enter: what it shows)" value={q} onChange={(e) => setQ(e.target.value)} />
        </form>
      )}
      <section className="panel min-h-0 flex-1 overflow-y-auto p-1.5">
        {shown.map(([id, t]) => (
          <div key={id} onClick={() => send({ copy: id })} className="group flex items-center gap-2.5 rounded-lg px-2.5 py-2 text-[13px] hover:bg-muted">
            {t.startsWith('Image ') && <span className="shrink-0 rounded-full bg-muted px-2 py-0.5 text-[11px] font-medium text-muted-foreground">Image</span>}
            <span className="line-clamp-2 flex-1 break-all">{t}</span>
            <button aria-label="Delete" onClick={(e) => (e.stopPropagation(), send({ delete: id }))}
              className="invisible text-muted-foreground group-hover:visible [&_svg]:size-3.5"><HugeiconsIcon icon={Delete02Icon} /></button>
          </div>
        ))}
        {!shown.length && <p className="p-6 text-center text-[13px] text-muted-foreground">{find ? 'Nothing matches' : 'Copy something and it shows here'}</p>}
      </section>
      <footer className="flex items-center gap-2">
        <span className="min-w-0 flex-1 truncate text-xs text-muted-foreground">{status}</span>
        <GlassButton size="sm" onClick={() => send({ quit: 1 })}>Quit</GlassButton>
      </footer>
    </div>
  )
}
