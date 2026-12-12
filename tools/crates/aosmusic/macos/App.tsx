// aosmusic for macOS: YouTube Music without a browser. Every line of the
// daemon (state, lists, errors) arrives through the app; commands go back as
// {cmd} (the same text commands as the companion app's music tab).
import { useCallback, useEffect, useRef, useState } from 'react'
import { GlassButtonGroup, GlassButtonGroupItem, GlassButton, GlassCard, GlassTabs } from '@kit'
import { GlassInput } from '@kit/glass-input'
import { RangeSlider } from '@kit/controls/RangeSlider'
import { send, useFeed } from '@shell'

type Track = { id?: string; open?: string; title: string; by: string; art?: string; dur?: string }
type Shelf = { title: string; items: Track[] }
type View = 'home' | 'library' | 'likes' | 'next' | 'search' | 'open'

const cmd = (c: string) => send({ cmd: c })
const image = (t: Track) => t.art || (t.id ? `https://i.ytimg.com/vi/${t.id}/hqdefault.jpg` : '')
const clock = (s: number) => `${Math.floor(s / 60)}:${String(Math.floor(s % 60)).padStart(2, '0')}`
const TINT = 0.55

/** Calls `f` once `ms` have passed without another call (a slider's last value). */
function useSettle<T>(f: (v: T) => void, ms: number) {
  const t = useRef(0)
  return (v: T) => (clearTimeout(t.current), (t.current = window.setTimeout(() => f(v), ms)))
}

export default function App() {
  const [s, setS] = useState<any>({})
  const [at, setAt] = useState(0)
  const [home, setHome] = useState<Shelf[] | null>(null)
  const [lists, setLists] = useState<Record<string, Track[]>>({})
  const [openTitle, setOpenTitle] = useState('')
  const [busy, setBusy] = useState('')
  const [err, setErr] = useState('')
  const [missing, setMissing] = useState<string[]>([])
  const [view, setView] = useState<View>('home')
  const [back, setBack] = useState<View>('home')
  const [find, setFind] = useState('')
  const [now, setNow] = useState(Date.now())

  const get = (l: string) => (setBusy(l.split(' ')[0]), cmd(l))

  useFeed(useCallback((m: any) => {
    if (m.missing) setMissing(m.missing)
    if (m.state) {
      setS(m.state)
      setAt(Date.now())
    }
    if (m.err) (setErr(m.err), setBusy(''))
    if (m.list) {
      if (m.list === 'home') setHome(m.shelves === null ? null : (m.shelves ?? []))
      else setLists((l) => ({ ...l, [m.list]: m.items ?? [] }))
      if (m.list === 'open') setOpenTitle(m.title ?? '')
      setBusy((b) => (b === m.list ? '' : b))
    }
  }, []))

  // The feed once connected, and again after signing in or out (it comes back null).
  useEffect(() => void (s.account !== undefined && home === null && get('home')), [s.account !== undefined, home])
  useEffect(() => void ((view === 'library' || view === 'likes') && !lists[view] && get(view)), [view])
  useEffect(() => {
    if (!s.playing) return
    const t = setInterval(() => setNow(Date.now()), 500)
    return () => clearInterval(t)
  }, [s.playing])

  const dur = s.dur ?? 0
  const pos = Math.min(dur, (s.pos ?? 0) + (s.playing ? (now - at) / 1000 : 0))
  const seek = useSettle((v: number) => cmd(`seek ${Math.round(v)}`), 250)
  const vol = useSettle((v: number) => cmd(`vol ${Math.round(v)}`), 80)
  const on = !!s.id

  const open = (t: Track) => {
    if (t.open) (setBack(view), setView('open'), get(`open ${t.open}`))
    else if (t.id) cmd(`play ${t.id}`)
  }

  return (
    <div className="grid min-h-0 flex-1 grid-cols-[360px_minmax(0,1fr)] gap-3 p-3 pt-0">
      <GlassCard tint={TINT} className="flex min-h-0 flex-col gap-4 rounded-none p-5">
        <div className="caps">Now playing</div>
        <div className="aspect-square w-full overflow-hidden" style={{ background: 'color-mix(in srgb, var(--ink) 6%, transparent)' }}>
          {on && <img src={image(s)} alt="" className="size-full object-cover" />}
        </div>
        <div className="min-h-[4.5rem]">
          <div className="line-clamp-2 text-2xl font-semibold">{on ? s.title : 'YouTube Music'}</div>
          <div className="truncate" style={{ color: 'var(--accent)' }}>{s.by}</div>
        </div>
        <div>
          <RangeSlider key={s.id} label="Position" showValue={false} size="sm" min={0} max={Math.max(dur, 1)} value={pos} onChange={seek} color="#8b93ff" />
          <div className="num flex justify-between font-mono text-xs" style={{ color: 'var(--dim)' }}><span>{clock(pos)}</span><span>{clock(dur)}</span></div>
        </div>
        <GlassButtonGroup aria-label="Playback" material="clear" className="w-full rounded-none">
          <GlassButtonGroupItem aria-label="Previous" className="flex-1" onClick={() => cmd('prev')}>⏮</GlassButtonGroupItem>
          <GlassButtonGroupItem aria-label={s.playing ? 'Pause' : 'Play'} className="flex-1 text-lg" onClick={() => cmd('toggle')}>{s.playing ? '⏸' : '▶'}</GlassButtonGroupItem>
          <GlassButtonGroupItem aria-label="Next" className="flex-1" onClick={() => cmd('next')}>⏭</GlassButtonGroupItem>
          <GlassButtonGroupItem aria-label="Like" className="flex-1" style={{ color: 'var(--signal)' }} onClick={() => cmd('like')}>{s.liked ? '♥' : '♡'}</GlassButtonGroupItem>
        </GlassButtonGroup>
        <RangeSlider label="Volume" size="sm" startIcon="none" endIcon="volume" min={0} max={100} value={s.vol ?? 0} onChange={vol} color="#f08ad8" />
      </GlassCard>

      <GlassCard tint={TINT} className="flex min-h-0 flex-col gap-3 rounded-none p-4">
        {missing.length > 0 && (
          <div className="flex items-center gap-3 p-3 text-sm" style={{ background: 'color-mix(in srgb, var(--signal) 16%, transparent)' }}>
            <span className="flex-1">aosmusic plays through mpv and yt-dlp. Install them with Homebrew: <code className="font-mono">brew install mpv yt-dlp</code></span>
            <GlassButton size="sm" className="rounded-none" onClick={() => send({ copy: 1 })}>Copy</GlassButton>
          </div>
        )}
        <div className="flex items-center gap-3">
          <form className="flex-1" onSubmit={(e) => {
            e.preventDefault()
            const q = find.trim().split(/\s+/).join(' ')
            if (q) (get(`search ${q}`), setView('search'))
          }}>
            <GlassInput className="w-full rounded-none" size="sm" placeholder="Search YouTube Music" value={find} onChange={(e) => setFind(e.target.value)} />
          </form>
          <GlassTabs aria-label="Lists" size="sm" className="rounded-none" highlightClassName="rounded-none bg-white dark:bg-[#2a2950]"
            value={view === 'open' ? back : view === 'search' ? null : view} onValueChange={setView}
            options={[{ value: 'home', label: 'Home' }, { value: 'library', label: 'Library' }, { value: 'likes', label: 'Likes' }, { value: 'next', label: 'Up next' }]} />
        </div>
        <div className="min-h-0 flex-1 overflow-y-auto">
          {busy === view || (view === 'open' && busy === 'open') ? <Note>Loading…</Note> : (
            <>
              {view === 'home' && (home?.length ? home.map((sh, i) => (
                <section key={i} className="mb-5">
                  <h2 className="mb-2 text-lg font-semibold">{sh.title}</h2>
                  <div className="flex gap-3.5 overflow-x-auto pb-1">{sh.items.map((t, k) => <Card key={k} t={t} onClick={() => open(t)} />)}</div>
                </section>
              )) : <Note>YouTube Music sent no feed yet. Try again in a moment.</Note>)}
              {view === 'library' && (!s.account ? (
                <div className="py-8">
                  <Note>Sign in to bring your own feed, library and likes. Google's sign-in page opens in your browser: sign in there, then close it.</Note>
                  <GlassButton size="sm" className="rounded-none" onClick={() => cmd('login')}>Sign in</GlassButton>
                </div>
              ) : (
                <>
                  <div className="grid grid-cols-[repeat(auto-fill,minmax(150px,1fr))] gap-4">{(lists.library ?? []).map((t, k) => <Card key={k} t={t} onClick={() => open(t)} />)}</div>
                  <GlassButton size="sm" className="mt-5 rounded-none" onClick={() => cmd('logout')}>Sign out</GlassButton>
                </>
              ))}
              {view === 'next' && (s.next?.length ? <Rows l={s.next} playing={s.id} play={(i) => cmd(`up ${i}`)} /> : <Note>Nothing queued yet. Play a song and YouTube Music fills this.</Note>)}
              {view === 'likes' && ((lists.likes ?? []).length ? <Rows l={lists.likes} playing={s.id} play={(_, t) => cmd(`play ${t.id} LM`)} /> : <Note>{s.account ? 'No liked songs yet.' : 'No likes yet. Press the heart while a song plays.'}</Note>)}
              {view === 'search' && ((lists.search ?? []).length ? <Rows l={lists.search} playing={s.id} play={(_, t) => cmd(`play ${t.id}`)} /> : <Note>No songs found.</Note>)}
              {view === 'open' && (
                <>
                  <div className="mb-2 flex items-center gap-3">
                    <GlassButton size="sm" className="rounded-none" onClick={() => setView(back)}>Back</GlassButton>
                    <span className="truncate text-lg font-semibold">{openTitle}</span>
                  </div>
                  <Rows l={lists.open ?? []} playing={s.id} play={(_, t) => cmd(`play ${t.id} open`)} />
                </>
              )}
            </>
          )}
        </div>
        {err && <div className="text-xs" style={{ color: 'var(--signal)' }}>{err}</div>}
      </GlassCard>
    </div>
  )
}

const Note = ({ children }: { children: string }) => <p className="py-6 text-sm" style={{ color: 'var(--dim)' }}>{children}</p>

/** A song plays (with its radio); an album or playlist opens. */
function Card({ t, onClick }: { t: Track; onClick: () => void }) {
  return (
    <button onClick={onClick} className="w-[150px] shrink-0 text-left">
      <img src={image(t)} alt="" loading="lazy" className="aspect-square w-full object-cover" style={{ background: 'color-mix(in srgb, var(--ink) 6%, transparent)' }} />
      <div className="mt-1.5 truncate text-[13px] font-medium">{t.title}</div>
      <div className="truncate text-xs" style={{ color: 'var(--dim)' }}>{t.by}</div>
    </button>
  )
}

function Rows({ l, playing, play }: { l: Track[]; playing?: string; play: (i: number, t: Track) => void }) {
  return l.map((t, i) => {
    const on = !!t.id && t.id === playing
    return (
      <button key={i} onClick={() => play(i, t)} className="flex w-full items-center gap-3 py-1.5 pr-3 text-left"
        style={{ background: on ? 'color-mix(in srgb, var(--accent) 16%, transparent)' : undefined, boxShadow: on ? 'inset 2px 0 var(--accent)' : undefined }}>
        <img src={image(t)} alt="" loading="lazy" className="ml-2.5 size-11 object-cover" />
        <span className="min-w-0 flex-1">
          <span className="block truncate text-[13px]" style={{ color: on ? 'var(--accent)' : undefined }}>{t.title}</span>
          <span className="block truncate text-xs" style={{ color: 'var(--dim)' }}>{t.by}</span>
        </span>
        <span className="num font-mono text-xs" style={{ color: 'var(--dim)' }}>{t.dur}</span>
      </button>
    )
  })
}
