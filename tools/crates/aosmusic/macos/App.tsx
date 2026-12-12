// aosmusic for macOS: YouTube Music without a browser. Every line of the
// daemon (state, lists, errors) arrives through the app; commands go back as
// {cmd} (the same text commands as the companion app's music tab).
import { useCallback, useEffect, useRef, useState, type FormEvent } from 'react'
import { HugeiconsIcon } from '@hugeicons/react'
import { ArrowLeft01Icon, FavouriteIcon, NextIcon, PauseIcon, PlayIcon, PreviousIcon, Search01Icon } from '@hugeicons/core-free-icons'
import { GlassButtonGroup, GlassButtonGroupItem, GlassButtonGroupSeparator, GlassButton, GlassTabs } from '@kit'
import { GlassInput } from '@kit/glass-input'
import { RangeSlider } from '@kit/controls/RangeSlider'
import { Bar, send, useAccent, useFeed } from '@shell'

type Track = { id?: string; open?: string; title: string; by: string; art?: string; dur?: string }
type Shelf = { title: string; items: Track[] }
type View = 'home' | 'library' | 'likes' | 'next' | 'search' | 'open'

const cmd = (c: string) => send({ cmd: c })
const image = (t: Track) => t.art || (t.id ? `https://i.ytimg.com/vi/${t.id}/hqdefault.jpg` : '')
const clock = (s: number) => `${Math.floor(s / 60)}:${String(Math.floor(s % 60)).padStart(2, '0')}`
/** Under the transport when nothing plays: the blue's tones for the glass to bend. */
const PILLS = ['brand', 'tone', 'soft', 'tone', 'soft', 'brand']

/** Calls `f` once `ms` have passed without another call (a slider's last value). */
function useSettle<T>(f: (v: T) => void, ms: number) {
  const t = useRef(0)
  return (v: T) => (clearTimeout(t.current), (t.current = window.setTimeout(() => f(v), ms)))
}

export default function App() {
  const accent = useAccent()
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

  const search = (e: FormEvent) => {
    e.preventDefault()
    const q = find.trim().split(/\s+/).join(' ')
    if (q) (get(`search ${q}`), setView('search'))
  }

  return (
    <>
      <Bar name="aosmusic">
        <GlassTabs aria-label="Lists" className="mx-auto"
          value={view === 'open' ? back : view === 'search' ? null : view} onValueChange={setView}
          options={[{ value: 'home', label: 'Home' }, { value: 'library', label: 'Library' }, { value: 'likes', label: 'Likes' }, { value: 'next', label: 'Up Next' }]} />
        <form onSubmit={search}>
          <GlassInput className="w-64 bg-muted" material="tinted" placeholder="Search YouTube Music" start={<HugeiconsIcon icon={Search01Icon} />} value={find} onChange={(e) => setFind(e.target.value)} />
        </form>
      </Bar>
      <main className="grid min-h-0 flex-1 grid-cols-[360px_minmax(0,1fr)] gap-3 p-3 pt-0">
        <section className="panel flex min-h-0 flex-col gap-4 overflow-y-auto p-4">
          <div className="relative aspect-square w-full shrink-0 overflow-hidden rounded-xl bg-stage">
            {on ? <img src={image(s)} alt="" className="size-full object-cover" /> : (
              <div aria-hidden className="flex h-full flex-col justify-center gap-3 opacity-90">
                {[0, 2, 4].map((k) => (
                  <div key={k} className="flex gap-3" style={{ marginLeft: -(k * 14 + 10) }}>
                    {PILLS.map((_, i) => <span key={i} className="h-11 w-24 shrink-0 rounded-full" style={{ background: `var(--${PILLS[(i + k) % PILLS.length]})` }} />)}
                  </div>
                ))}
              </div>
            )}
            <GlassButtonGroup aria-label="Playback" material="clear" tint={0.45} className="absolute inset-x-4 bottom-4" size="lg">
              <GlassButtonGroupItem aria-label="Previous" className="flex-1" onClick={() => cmd('prev')}><HugeiconsIcon icon={PreviousIcon} /></GlassButtonGroupItem>
              <GlassButtonGroupItem aria-label={s.playing ? 'Pause' : 'Play'} className="flex-1" onClick={() => cmd('toggle')}><HugeiconsIcon icon={s.playing ? PauseIcon : PlayIcon} /></GlassButtonGroupItem>
              <GlassButtonGroupItem aria-label="Next" className="flex-1" onClick={() => cmd('next')}><HugeiconsIcon icon={NextIcon} /></GlassButtonGroupItem>
              <GlassButtonGroupSeparator />
              <GlassButtonGroupItem aria-label={s.liked ? 'Unlike' : 'Like'} className={`flex-1 ${s.liked ? '[&_svg]:fill-current' : ''}`} onClick={() => cmd('like')}><HugeiconsIcon icon={FavouriteIcon} /></GlassButtonGroupItem>
            </GlassButtonGroup>
          </div>
          <div className="min-h-[4.25rem]">
            <p className="line-clamp-2 font-display text-2xl leading-tight">{on ? s.title : 'YouTube Music'}</p>
            <p className="mt-0.5 truncate text-[15px] text-muted-foreground">{on ? s.by : 'Nothing playing'}</p>
          </div>
          <div>
            <RangeSlider key={s.id} label="Position" showValue={false} size="sm" min={0} max={Math.max(dur, 1)} value={pos} onChange={seek} color={accent} />
            <div className="num mt-1 flex justify-between font-mono text-xs text-muted-foreground"><span>{clock(pos)}</span><span>{clock(dur)}</span></div>
          </div>
          <RangeSlider label="Volume" size="sm" startIcon="none" endIcon="volume" min={0} max={100} value={s.vol ?? 0} onChange={vol} color={accent} />
        </section>

        <section className="panel flex min-h-0 flex-col gap-3 p-4">
          {missing.length > 0 && (
            <div className="flex items-center gap-3 rounded-xl bg-muted p-3 text-[13px]">
              <span className="flex-1">aosmusic plays through mpv and yt-dlp. Install them with Homebrew: <code className="font-mono">brew install mpv yt-dlp</code></span>
              <GlassButton size="sm" material="tinted" className="bg-brand text-white" onClick={() => send({ copy: 1 })}>Copy</GlassButton>
            </div>
          )}
          <div className="min-h-0 flex-1 overflow-y-auto">
            {busy === view || (view === 'open' && busy === 'open') ? <Note>Loading…</Note> : (
              <>
                {view === 'home' && (home?.length ? home.map((sh, i) => (
                  <section key={i} className="mb-6">
                    <h2 className="mb-3 font-display text-xl">{sh.title}</h2>
                    <div className="flex gap-4 overflow-x-auto pb-1">{sh.items.map((t, k) => <Card key={k} t={t} onClick={() => open(t)} />)}</div>
                  </section>
                )) : <Note>YouTube Music sent no feed yet. Try again in a moment.</Note>)}
                {view === 'library' && (!s.account ? (
                  <div className="py-8">
                    <Note>Sign in to bring your own feed, library and likes. Google's sign-in page opens in your browser: sign in there, then close it.</Note>
                    <GlassButton material="tinted" className="bg-brand text-white" onClick={() => cmd('login')}>Sign In</GlassButton>
                  </div>
                ) : (
                  <>
                    <div className="grid grid-cols-[repeat(auto-fill,minmax(150px,1fr))] gap-4">{(lists.library ?? []).map((t, k) => <Card key={k} t={t} onClick={() => open(t)} />)}</div>
                    <GlassButton size="sm" material="tinted" className="mt-5 bg-muted" onClick={() => cmd('logout')}>Sign Out</GlassButton>
                  </>
                ))}
                {view === 'next' && (s.next?.length ? <Rows l={s.next} playing={s.id} play={(i) => cmd(`up ${i}`)} /> : <Note>Nothing queued yet. Play a song and YouTube Music fills this.</Note>)}
                {view === 'likes' && ((lists.likes ?? []).length ? <Rows l={lists.likes} playing={s.id} play={(_, t) => cmd(`play ${t.id} LM`)} /> : <Note>{s.account ? 'No liked songs yet.' : 'No likes yet. Press the heart while a song plays.'}</Note>)}
                {view === 'search' && ((lists.search ?? []).length ? <Rows l={lists.search} playing={s.id} play={(_, t) => cmd(`play ${t.id}`)} /> : <Note>No songs found.</Note>)}
                {view === 'open' && (
                  <>
                    <div className="mb-3 flex items-center gap-3">
                      <GlassButton size="sm" material="tinted" aria-label="Back" className="w-8 !px-0 bg-muted" icon={<HugeiconsIcon icon={ArrowLeft01Icon} />} onClick={() => setView(back)} />
                      <span className="truncate font-display text-xl">{openTitle}</span>
                    </div>
                    <Rows l={lists.open ?? []} playing={s.id} play={(_, t) => cmd(`play ${t.id} open`)} />
                  </>
                )}
              </>
            )}
          </div>
          {err && <p className="text-xs text-danger">{err}</p>}
        </section>
      </main>
    </>
  )
}

const Note = ({ children }: { children: string }) => <p className="py-6 text-[13px] text-muted-foreground">{children}</p>

/** A song plays (with its radio); an album or playlist opens. */
function Card({ t, onClick }: { t: Track; onClick: () => void }) {
  return (
    <button onClick={onClick} className="w-[150px] shrink-0 text-left">
      <img src={image(t)} alt="" loading="lazy" className="aspect-square w-full rounded-xl bg-stage object-cover" />
      <span className="mt-2 block truncate text-[13px] font-medium">{t.title}</span>
      <span className="block truncate text-xs text-muted-foreground">{t.by}</span>
    </button>
  )
}

function Rows({ l, playing, play }: { l: Track[]; playing?: string; play: (i: number, t: Track) => void }) {
  return l.map((t, i) => {
    const on = !!t.id && t.id === playing
    return (
      <button key={i} onClick={() => play(i, t)} className={`flex w-full items-center gap-3 rounded-lg p-1.5 pr-3 text-left ${on ? 'bg-brand/10' : 'hover:bg-muted'}`}>
        <img src={image(t)} alt="" loading="lazy" className="size-11 rounded-md bg-stage object-cover" />
        <span className="min-w-0 flex-1">
          <span className={`block truncate text-[13px] font-medium ${on ? 'text-brand' : ''}`}>{t.title}</span>
          <span className="block truncate text-xs text-muted-foreground">{t.by}</span>
        </span>
        <span className="num font-mono text-xs text-muted-foreground">{t.dur}</span>
      </button>
    )
  })
}
