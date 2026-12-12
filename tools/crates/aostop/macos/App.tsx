// aostop for macOS: the task manager with AI agents' share of the machine.
// The numbers come from `aostop --feed`, the same JSON as the companion app's task tab.
import { useCallback, useState } from 'react'
import { GlassButton, GlassCard, GlassTabs } from '@kit'
import { bytes, send, Trace, useFeed } from '@shell'

type Proc = { pid: number; name: string; cpu: number; mem: number; agent: boolean }
type Top = { cpu: number; load: number; agent: [number, number]; mem: [number, number]; swap: [number, number]; cores: number[]; p: Proc[] }
const N = 60
/** Clearer than the kit's cards, so the backdrop's colour shows through. */
const TINT = 0.55
const push = (a: number[], x: number) => [...a.slice(1 - N), x]
const pct = (x: number) => (x * 100).toFixed(0)

export default function App() {
  const [t, setT] = useState<Top | null>(null)
  const [h, setH] = useState({ cpu: [] as number[], acpu: [] as number[], mem: [] as number[], amem: [] as number[] })
  const [sort, setSort] = useState<'cpu' | 'mem'>('cpu')
  const [agents, setAgents] = useState(false)
  const [sel, setSel] = useState<number | null>(null)
  const [ending, setEnding] = useState<number | null>(null)

  useFeed(useCallback((j: any) => {
    const n: Top = { ...j, p: (j.p ?? []).map((r: any[]) => ({ pid: r[0], name: r[1], cpu: r[2], mem: r[3], agent: !!r[5] })) }
    const total = Math.max(n.mem[1], 1)
    setT(n)
    setH((h) => ({ cpu: push(h.cpu, n.cpu), acpu: push(h.acpu, n.agent[0]), mem: push(h.mem, n.mem[0] / total), amem: push(h.amem, n.agent[1] / total) }))
  }, []))

  // SIGTERM, then SIGKILL for a process that ignored it.
  const end = (pid: number) => {
    send({ kill: pid, sig: ending === pid ? 9 : 15 })
    if (ending === pid) setSel(null)
    setEnding(ending === pid ? null : pid)
  }

  if (!t) return null
  const total = Math.max(t.mem[1], 1)
  const list = t.p.filter((p) => !agents || p.agent).sort((a, b) => (sort === 'cpu' ? b.cpu - a.cpu : b.mem - a.mem)).slice(0, 40)
  const ag = t.p.filter((p) => p.agent)
  const picked = t.p.find((p) => p.pid === sel)

  return (
    <div className="grid min-h-0 flex-1 grid-cols-[minmax(0,1fr)_400px] gap-3 p-3 pt-0">
      <div className="grid min-h-0 grid-rows-2 gap-3">
        <Tile label="CPU" big={pct(t.cpu)} unit="%" sub={`${t.cores.length} threads · load ${t.load.toFixed(2)}`} agent={`agents ${pct(t.agent[0])}%`} a={h.cpu} b={h.acpu} />
        <Tile label="Memory" big={(t.mem[0] / 2 ** 30).toFixed(1)} unit={`/ ${(total / 2 ** 30).toFixed(0)} GB`} sub={`swap ${bytes(t.swap[0])}`} agent={`agents ${bytes(t.agent[1])}`} a={h.mem} b={h.amem} />
      </div>
      <div className="flex min-h-0 flex-col gap-3">
        <GlassCard tint={TINT} className="rounded-none p-5">
          <div className="caps" style={{ color: 'var(--signal)' }}>Agents</div>
          <div className="num mt-1 text-4xl font-semibold">{ag.length} <span className="text-base font-normal" style={{ color: 'var(--dim)' }}>{ag.length === 1 ? 'process' : 'processes'}</span></div>
          <div className="num mt-1 text-sm" style={{ color: 'var(--dim)' }}>{pct(t.agent[0])}% CPU · {bytes(t.agent[1])}</div>
          <div className="mt-3 h-1.5 w-full" style={{ background: 'color-mix(in srgb, var(--signal) 22%, transparent)' }}>
            <div className="h-full transition-[width] duration-500" style={{ width: `${Math.min(100, t.agent[0] * 100)}%`, background: 'var(--signal)' }} />
          </div>
        </GlassCard>
        <GlassCard tint={TINT} className="flex min-h-0 flex-1 flex-col rounded-none">
          <div className="flex items-center gap-2 p-3">
            <GlassTabs aria-label="Sort" size="sm" value={sort} onValueChange={setSort} options={[{ value: 'cpu', label: 'CPU' }, { value: 'mem', label: 'Memory' }]} className="rounded-none" highlightClassName="rounded-none bg-white dark:bg-[#2a2950]" />
            <div className="flex-1" />
            <GlassButton size="sm" material={agents ? 'tinted' : 'clear'} className={`rounded-none ${agents ? 'bg-[var(--signal)] text-white' : ''}`} onClick={() => setAgents(!agents)}>Agents</GlassButton>
          </div>
          <div className="min-h-0 flex-1 overflow-y-auto">
            {list.map((p) => (
              <div key={p.pid} onClick={() => (setSel(sel === p.pid ? null : p.pid), setEnding(null))}
                className="flex h-7 items-center gap-2.5 pr-4 text-[13px]"
                style={{ background: sel === p.pid ? 'color-mix(in srgb, var(--accent) 18%, transparent)' : undefined, boxShadow: sel === p.pid ? 'inset 2px 0 var(--accent)' : undefined }}>
                <span className="truncate pl-4" style={{ color: p.agent ? 'var(--signal)' : undefined }}>{p.name}</span>
                <span className="flex-1" />
                <span className="num font-mono text-xs" style={{ color: 'var(--dim)' }}>{sort === 'cpu' ? `${(p.cpu * 100).toFixed(1)}%` : bytes(p.mem)}</span>
              </div>
            ))}
          </div>
          {picked && (
            <div className="flex items-center gap-3 p-3">
              <span className="min-w-0 flex-1 truncate text-sm">{picked.name}</span>
              <GlassButton size="sm" material="tinted" className={`rounded-none text-white ${ending === picked.pid ? 'bg-[var(--warn)]' : 'bg-[var(--accent)]'}`} onClick={() => end(picked.pid)}>
                {ending === picked.pid ? 'Force quit' : 'End'}
              </GlassButton>
            </div>
          )}
        </GlassCard>
      </div>
    </div>
  )
}

function Tile({ label, big, unit, sub, agent, a, b }: { label: string; big: string; unit: string; sub: string; agent: string; a: number[]; b: number[] }) {
  return (
    <GlassCard tint={TINT} className="flex min-h-0 flex-col rounded-none p-5">
      <div className="caps">{label}</div>
      <div className="num mt-1 text-5xl font-semibold tracking-tight">{big}<span className="ml-1 text-lg font-normal" style={{ color: 'var(--dim)' }}>{unit}</span></div>
      <div className="num mt-1 flex gap-4 text-sm"><span style={{ color: 'var(--dim)' }}>{sub}</span><span style={{ color: 'var(--signal)' }}>{agent}</span></div>
      <div className="relative mt-4 min-h-0 flex-1">
        <Trace data={a} color="var(--accent)" />
        <Trace data={b} color="var(--signal)" />
      </div>
    </GlassCard>
  )
}
