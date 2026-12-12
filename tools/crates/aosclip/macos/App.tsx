// aosclip for macOS: the menu-bar panel. History, captures, text from the
// screen and "ask your agent"; the app (App.swift) does the work.
import { useCallback, useState } from 'react'
import { GlassButton, GlassButtonGroup, GlassButtonGroupItem, GlassButtonGroupSeparator, GlassCard } from '@kit'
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
    <div className="flex min-h-0 flex-1 flex-col gap-3 p-3.5">
      <div className="flex items-baseline">
        <span className="caps">Clipboard</span>
        <span className="flex-1" />
        <span className="num font-mono text-xs" style={{ color: 'var(--dim)' }}>{items.length}</span>
      </div>
      <GlassInput className="w-full rounded-none" size="sm" placeholder="Search" value={find} onChange={(e) => setFind(e.target.value)} />
      <GlassButtonGroup aria-label="Capture" material="clear" className="w-full rounded-none">
        <GlassButtonGroupItem className="flex-1" onClick={() => send({ shot: 'save' })}>Capture</GlassButtonGroupItem>
        <GlassButtonGroupSeparator />
        <GlassButtonGroupItem className="flex-1" onClick={() => send({ shot: 'text' })}>Text</GlassButtonGroupItem>
        <GlassButtonGroupSeparator />
        <GlassButtonGroupItem className="flex-1" style={{ color: 'var(--signal)' }} onClick={() => send({ shot: 'ask' })}>Ask</GlassButtonGroupItem>
      </GlassButtonGroup>
      {asking && (
        <form onSubmit={(e) => (e.preventDefault(), send({ ask: q }), setQ(''))}>
          <GlassInput autoFocus className="w-full rounded-none" size="sm" placeholder="Ask your agent (Enter: what it shows)" value={q} onChange={(e) => setQ(e.target.value)} />
        </form>
      )}
      <GlassCard tint={0.5} className="min-h-0 flex-1 overflow-y-auto rounded-none">
        {shown.map(([id, t]) => (
          <div key={id} onClick={() => send({ copy: id })}
            className="group flex items-center gap-2.5 py-2 pr-2.5 pl-3.5 text-[13px] hover:bg-[color-mix(in_srgb,var(--accent)_16%,transparent)] hover:shadow-[inset_2px_0_var(--accent)]">
            {t.startsWith('Image ') && <span className="caps" style={{ color: 'var(--mint)' }}>img</span>}
            <span className="line-clamp-2 flex-1 break-all">{t}</span>
            <button aria-label="Delete" onClick={(e) => (e.stopPropagation(), send({ delete: id }))}
              className="invisible px-1 group-hover:visible" style={{ color: 'var(--dim)' }}>✕</button>
          </div>
        ))}
        {!shown.length && <div className="p-6 text-center text-sm" style={{ color: 'var(--dim)' }}>{find ? 'Nothing matches' : 'Copy something and it shows here'}</div>}
      </GlassCard>
      {status && <div className="text-xs" style={{ color: 'var(--dim)' }}>{status}</div>}
      <div className="flex">
        <GlassButton size="sm" className="rounded-none" onClick={() => send({ clear: 1 })}>Clear</GlassButton>
        <span className="flex-1" />
        <GlassButton size="sm" className="rounded-none" onClick={() => send({ quit: 1 })}>Quit</GlassButton>
      </div>
    </div>
  )
}
