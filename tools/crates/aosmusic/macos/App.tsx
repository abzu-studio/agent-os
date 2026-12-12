// aosmusic for macOS: YouTube Music without a browser. Every line of the
// daemon (state, lists, errors) arrives through the app; commands go back as
// {cmd} (the same text commands as the companion app's music tab).
import { useCallback, useEffect, useRef, useState, type FormEvent } from 'react'
import { HugeiconsIcon } from '@hugeicons/react'
import { Add01Icon, ArrowLeft01Icon, Cancel01Icon, Clock01Icon, FavouriteIcon, NextIcon, PauseIcon, PlayIcon, PreviousIcon, Search01Icon, ShuffleIcon, ThumbsDownIcon } from '@hugeicons/core-free-icons'
import { GlassButtonGroup, GlassButtonGroupItem, GlassButtonGroupSeparator, GlassButton, GlassTabs } from '@kit'
import { GlassInput } from '@kit/glass-input'
import { RangeSlider } from '@kit/controls/RangeSlider'
import { Bar, send, useAccent, useFeed } from '@shell'

type Track = { id?: string; open?: string; title: string; by: string; art?: string; dur?: string }
type Shelf = { title: string; items: Track[] }
type View = 'home' | 'explore' | 'library' | 'likes' | 'lyrics' | 'next' | 'search' | 'open' | 'history'
type Lyrics = { id?: string; lines?: [number, string][]; text?: string; wait?: boolean }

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
  const [explore, setExplore] = useState<Shelf[] | null>(null)
  const [lyr, setLyr] = useState<Lyrics>({})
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
    if (m.lyrics) setLyr((l) => (m.lyrics.id === l.id ? m.lyrics : l))
    if (m.list) {
      if (m.list === 'home') {
        setHome(m.shelves === null ? null : (m.shelves ?? []))
        // Signed in or out: every list is someone else's now.
        if (m.shelves === null) (setExplore(null), setLists({}))
      } else if (m.list === 'explore') setExplore(m.shelves ?? [])
      else setLists((l) => ({ ...l, [m.list]: m.items ?? [] }))
      if (m.list === 'open') setOpenTitle(m.title ?? '')
      setBusy((b) => (b === m.list ? '' : b))
    }
  }, []))

  // The feed once connected, and again after signing in or out (it comes back null).
  useEffect(() => void (s.account !== undefined && home === null && get('home')), [s.account !== undefined, home])
  useEffect(() => void ((view === 'library' || view === 'likes') && !lists[view] && get(view)), [view, lists])
  useEffect(() => void (view === 'explore' && explore === null && get('explore')), [view, explore])
  // The playing song's lyrics, asked for once per song while they show.
  useEffect(() => void (view === 'lyrics' && s.id && lyr.id !== s.id && (setLyr({ id: s.id, wait: true }), cmd('lyrics'))), [view, s.id])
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
          value={view === 'open' ? back : view === 'history' ? 'library' : view === 'search' ? null : view} onValueChange={setView}
          options={[{ value: 'home', label: 'Home' }, { value: 'explore', label: 'Explore' }, { value: 'library', label: 'Library' }, { value: 'likes', label: 'Likes' }, { value: 'lyrics', label: 'Lyrics' }, { value: 'next', label: 'Up Next' }]} />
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
              <GlassButtonGroupItem aria-label="Dislike: skip it, never again" className="flex-1" onClick={() => cmd('dislike')}><HugeiconsIcon icon={ThumbsDownIcon} /></GlassButtonGroupItem>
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
                {(view === 'home' || view === 'explore') && ((view === 'home' ? home : explore)?.length ? (view === 'home' ? home! : explore!).map((sh, i) => (
                  <section key={i} className="mb-6">
                    <h2 className="mb-3 font-display text-xl">{sh.title}</h2>
                    <div className="flex gap-4 overflow-x-auto pb-1">{sh.items.map((t, k) => <Card key={k} t={t} onClick={() => open(t)} />)}</div>
                  </section>
                )) : <Note>YouTube Music sent nothing yet. Try again in a moment.</Note>)}
                {view === 'lyrics' && <LyricsView l={lyr} on={on} pos={pos} />}
                {view === 'library' && (!s.account ? (
                  <div className="py-8">
                    <Note>Sign in to bring your own feed, library and likes. Google's sign-in page opens in your browser: sign in there, then close it.</Note>
                    <GlassButton material="tinted" className="bg-brand text-white" onClick={() => cmd('login')}>Sign In</GlassButton>
                  </div>
                ) : (
                  <>
                    <div className="mb-3 flex items-center gap-3">
                      <span className="flex-1 font-display text-xl">Playlists</span>
                      <GlassButton size="sm" material="tinted" className="bg-muted" icon={<HugeiconsIcon icon={Clock01Icon} />} onClick={() => (setBack('library'), setView('history'), get('history'))}>History</GlassButton>
                    </div>
                    <div className="grid grid-cols-[repeat(auto-fill,minmax(150px,1fr))] gap-4">{(lists.library ?? []).map((t, k) => <Card key={k} t={t} onClick={() => open(t)} />)}</div>
                    <GlassButton size="sm" material="tinted" className="mt-5 bg-muted" onClick={() => cmd('logout')}>Sign Out</GlassButton>
                  </>
                ))}
                {view === 'next' && (s.next?.length ? (
                  <>
                    <div className="mb-3 flex items-center gap-2">
                      <span className="flex-1 font-display text-xl">Up Next</span>
                      <GlassButton size="sm" material="tinted" className="bg-muted" icon={<HugeiconsIcon icon={ShuffleIcon} />} onClick={() => cmd('shuffle')}>Shuffle</GlassButton>
                      <GlassButton size="sm" material="tinted" className="bg-muted" onClick={() => cmd('clear')}>Clear</GlassButton>
                    </div>
                    <Rows l={s.next} playing={s.id} play={(i) => cmd(`up ${i}`)} act={[Cancel01Icon, 'Remove', (i) => cmd(`drop ${i}`)]} />
                  </>
                ) : <Note>Nothing queued yet. Play a song and YouTube Music fills this.</Note>)}
                {view === 'likes' && ((lists.likes ?? []).length ? <Rows l={lists.likes} playing={s.id} play={(_, t) => cmd(`play ${t.id} LM`)} open={open} /> : <Note>{s.account ? 'No liked songs yet.' : 'No likes yet. Press the heart while a song plays.'}</Note>)}
                {view === 'search' && ((lists.search ?? []).length ? <Rows l={lists.search} playing={s.id} play={(_, t) => cmd(`play ${t.id}`)} open={open} /> : <Note>Nothing found.</Note>)}
                {(view === 'open' || view === 'history') && (
                  <>
                    <div className="mb-3 flex items-center gap-3">
                      <GlassButton size="sm" material="tinted" aria-label="Back" className="w-8 !px-0 bg-muted" icon={<HugeiconsIcon icon={ArrowLeft01Icon} />} onClick={() => setView(back)} />
                      <span className="truncate font-display text-xl">{view === 'open' ? openTitle : 'Recently Played'}</span>
                    </div>
                    <Rows l={lists[view] ?? []} playing={s.id} play={(_, t) => cmd(view === 'open' ? `play ${t.id} open` : `play ${t.id}`)} open={open} />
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

/** Plays its lines along with the song: the one sung now stands out and stays in the middle. */
function LyricsView({ l, on, pos }: { l: Lyrics; on: boolean; pos: number }) {
  const box = useRef<HTMLDivElement>(null)
  const n = l.lines ? l.lines.findLastIndex(([at]) => at <= pos + 0.3) : -1
  useEffect(() => void box.current?.children[n]?.scrollIntoView({ block: 'center', behavior: 'smooth' }), [n])
  if (!on) return <Note>Play a song to see its lyrics.</Note>
  if (l.wait) return <Note>Finding the lyrics…</Note>
  if (l.lines) return (
    <div ref={box} className="pb-[40vh] pt-2">
      {l.lines.map(([at, words], i) => (
        <button key={i} onClick={() => cmd(`seek ${Math.floor(at)}`)}
          className={`block py-1.5 text-left font-display text-2xl leading-snug transition-colors ${i === n ? '' : 'text-muted-foreground/60 hover:text-muted-foreground'}`}>{words || '♪'}</button>
      ))}
    </div>
  )
  if (l.text) return <p className="whitespace-pre-wrap py-2 text-[15px] leading-7">{l.text}</p>
  return <Note>No lyrics found for this song.</Note>
}

/** A song plays (`play`), anything else opens; the side button plays a song next (or `act`). */
function Rows({ l, playing, play, open, act = [Add01Icon, 'Play Next', (_, t) => cmd(`add ${t.id}`)] }: {
  l: Track[]; playing?: string; play: (i: number, t: Track) => void; open?: (t: Track) => void
  act?: [typeof Add01Icon, string, (i: number, t: Track) => void]
}) {
  return l.map((t, i) => {
    const on = !!t.id && t.id === playing
    return (
      <div key={i} role="button" tabIndex={0} onClick={() => (t.open ? open?.(t) : play(i, t))} className={`group flex w-full items-center gap-3 rounded-lg p-1.5 pr-1.5 text-left ${on ? 'bg-brand/10' : 'hover:bg-muted'}`}>
        <img src={image(t)} alt="" loading="lazy" className="size-11 rounded-md bg-stage object-cover" />
        <span className="min-w-0 flex-1">
          <span className={`block truncate text-[13px] font-medium ${on ? 'text-brand' : ''}`}>{t.title}</span>
          <span className="block truncate text-xs text-muted-foreground">{t.by}</span>
        </span>
        <span className="num font-mono text-xs text-muted-foreground">{t.dur}</span>
        {t.id ? (
          <button aria-label={act[1]} title={act[1]} onClick={(e) => (e.stopPropagation(), act[2](i, t))}
            className="flex size-8 items-center justify-center rounded-full text-muted-foreground opacity-0 hover:bg-background group-hover:opacity-100 focus:opacity-100"><HugeiconsIcon icon={act[0]} size={16} /></button>
        ) : <span className="size-8" />}
      </div>
    )
  })
}
