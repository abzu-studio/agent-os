// aostop for macOS: the task manager with AI agents' share of the machine.
// The numbers come from `aostop --feed`, the same JSON as the companion app's task tab.
import { useCallback, useState } from 'react'
import { GlassButton, GlassCard, GlassTabs } from '@kit'
import { Switch } from '@kit/controls/Switch'
import { Bar, bytes, send, Trace, useAccent, useFeed } from '@shell'

type Proc = { pid: number; name: string; cpu: number; mem: number; agent: boolean }
type Top = { cpu: number; load: number; agent: [number, number]; mem: [number, number]; swap: [number, number]; cores: number[]; p: Proc[] }
const N = 60
const push = (a: number[], x: number) => [...a.slice(1 - N), x]
const pct = (x: number) => (x * 100).toFixed(0)
/** What the agents' card bends: still pills in the blue's tones (no motion, so no repaint). */
const PILLS = ['brand', 'tone', 'soft', 'tone', 'brand', 'soft', 'tone', 'soft']

export default function App() {
  const accent = useAccent()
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

  const bar = (
    <Bar name="aostop">
      <GlassTabs aria-label="Sort by" className="mx-auto" value={sort} onValueChange={setSort} options={[{ value: 'cpu', label: 'CPU' }, { value: 'mem', label: 'Memory' }]} />
      <Switch label="Agents only" size="sm" color={accent} checked={agents} onChange={setAgents} />
    </Bar>
  )
  if (!t) return bar
  const total = Math.max(t.mem[1], 1)
  const list = t.p.filter((p) => !agents || p.agent).sort((a, b) => (sort === 'cpu' ? b.cpu - a.cpu : b.mem - a.mem)).slice(0, 40)
  const ag = t.p.filter((p) => p.agent)
  const picked = t.p.find((p) => p.pid === sel)

  return (
    <>
      {bar}
      <main className="grid min-h-0 flex-1 grid-cols-[minmax(0,1fr)_380px] gap-3 p-3 pt-0">
        <div className="grid min-h-0 grid-rows-2 gap-3">
          <Tile label="CPU" big={pct(t.cpu)} unit="%" sub={`${t.cores.length} threads · load ${t.load.toFixed(2)}`} agent={`Agents ${pct(t.agent[0])}%`} color="var(--muted-foreground)" a={h.cpu} b={h.acpu} />
          <Tile label="Memory" big={(t.mem[0] / 2 ** 30).toFixed(1)} unit={`of ${(total / 2 ** 30).toFixed(0)} GB`} sub={`Swap ${bytes(t.swap[0])}`} agent={`Agents ${bytes(t.agent[1])}`} color="var(--muted-foreground)" a={h.mem} b={h.amem} />
        </div>
        <div className="flex min-h-0 flex-col gap-3">
          <div className="panel relative overflow-hidden bg-stage">
            <div aria-hidden className="absolute inset-0 flex flex-col justify-center gap-3 opacity-90">
              {[0, 3].map((s) => (
                <div key={s} className="flex gap-3" style={{ marginLeft: s ? -40 : -8 }}>
                  {PILLS.map((_, i) => <span key={i} className="h-11 w-24 shrink-0 rounded-full" style={{ background: `var(--${PILLS[(i + s) % PILLS.length]})` }} />)}
                </div>
              ))}
            </div>
            <GlassCard role="group" aria-label="Agents" className="relative m-5 p-5">
              <p className="text-[13px] font-semibold">Agents</p>
              <p className="num mt-0.5 text-[44px] leading-none font-light tracking-[-0.04em]">{ag.length}<span className="ml-2 text-[15px] tracking-normal opacity-60">{ag.length === 1 ? 'process' : 'processes'}</span></p>
              <p className="num mt-2 text-[12px] font-semibold opacity-60">{pct(t.agent[0])}% CPU · {bytes(t.agent[1])}</p>
            </GlassCard>
          </div>
          <section className="panel flex min-h-0 flex-1 flex-col p-2">
            <div className="min-h-0 flex-1 overflow-y-auto">
              {list.map((p) => (
                <div key={p.pid} onClick={() => (setSel(sel === p.pid ? null : p.pid), setEnding(null))}
                  className={`flex h-8 items-center gap-2.5 rounded-lg px-3 text-[13px] ${sel === p.pid ? 'bg-brand text-white' : 'hover:bg-muted'}`}>
                  {p.agent && <span className={`size-1.5 shrink-0 rounded-full ${sel === p.pid ? 'bg-white' : 'bg-brand'}`} />}
                  <span className="truncate">{p.name}</span>
                  <span className="flex-1" />
                  <span className={`num font-mono text-xs ${sel === p.pid ? 'text-white/80' : 'text-muted-foreground'}`}>{sort === 'cpu' ? `${(p.cpu * 100).toFixed(1)}%` : bytes(p.mem)}</span>
                </div>
              ))}
            </div>
            {picked && (
              <div className="flex items-center gap-2 border-t border-border px-2 pt-2">
                <span className="min-w-0 flex-1 truncate text-[13px] font-medium">{picked.name}</span>
                <GlassButton size="sm" material="tinted" className={`text-white ${ending === picked.pid ? 'bg-danger' : 'bg-brand'}`} onClick={() => end(picked.pid)}>
                  {ending === picked.pid ? 'Force Quit' : 'End'}
                </GlassButton>
              </div>
            )}
          </section>
        </div>
      </main>
    </>
  )
}

function Tile({ label, big, unit, sub, agent, color, a, b }: { label: string; big: string; unit: string; sub: string; agent: string; color: string; a: number[]; b: number[] }) {
  return (
    <section className="panel flex min-h-0 flex-col p-5">
      <p className="text-[13px] font-semibold">{label}</p>
      <p className="num mt-0.5 text-[56px] leading-none font-light tracking-[-0.04em]">{big}<span className="ml-1.5 text-[17px] tracking-normal text-muted-foreground">{unit}</span></p>
      <p className="num mt-2 flex gap-4 text-[13px]"><span className="text-muted-foreground">{sub}</span><span className="text-brand">{agent}</span></p>
      <div className="relative mt-4 min-h-0 flex-1">
        <Trace data={a} color={color} />
        <Trace data={b} color="var(--brand)" />
      </div>
    </section>
  )
}
