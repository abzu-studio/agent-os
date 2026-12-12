// The shell every Agent OS Mac app's page shares. The app (tools/macos/Kit.swift)
// hands the page messages through window.aos.feed; the page answers with send().
import { useEffect, useSyncExternalStore, type ReactNode } from 'react'

export type Msg = Record<string, any>
const subs = new Set<(m: Msg) => void>()
const w = window as any
w.aos = { feed: (m: Msg) => (m.accent ? paint(m.accent) : subs.forEach((f) => f(m))) }

// The accent: the Mac's, or the one picked in View > Accent (the app sends it).
// Its pale tone is mixed here, as plain colour the glass can read.
let accent = '#3291ff'
const tints = new Set<() => void>()
const mix = (h: string, t: string, k: number) =>
  '#' + [1, 3, 5].map((i) => Math.round(parseInt(h.slice(i, i + 2), 16) * k + parseInt(t.slice(i, i + 2), 16) * (1 - k)).toString(16).padStart(2, '0')).join('')
function paint(h: string) {
  const s = document.documentElement.style
  accent = h
  s.setProperty('--brand', h)
  s.setProperty('--soft-light', mix(h, '#ffffff', 0.4))
  s.setProperty('--soft-dark', mix(h, '#0d0e10', 0.38))
  tints.forEach((f) => f())
  // The glass keeps what it last read behind it: once the new colours are painted, have it read again.
  requestAnimationFrame(() => requestAnimationFrame(() => dispatchEvent(new Event('resize'))))
}

/** The accent as #rrggbb, for the controls that take a colour (sliders, switches). */
export const useAccent = () => useSyncExternalStore((f) => (tints.add(f), () => void tints.delete(f)), () => accent)

/** Sends the app a message: a command for the tool, or a native action. */
export const send = (m: Msg) => w.webkit?.messageHandlers?.aos?.postMessage(m)

/** Calls `f` (keep it stable: useCallback) with every message from the app. */
export function useFeed(f: (m: Msg) => void) {
  useEffect(() => {
    subs.add(f)
    return () => void subs.delete(f)
  }, [f])
}

const dark = matchMedia('(prefers-color-scheme: dark)')
const theme = () => (document.documentElement.dataset.theme = dark.matches ? 'dark' : 'light')
// Before the first render: the glass reads the theme when it first draws.
theme()
dark.addEventListener('change', theme)
const watch = (f: () => void) => (dark.addEventListener('change', f), () => dark.removeEventListener('change', f))

/** The page: the system's light or dark, and room for the traffic lights. */
export function Stage({ children, bar = true }: { children: ReactNode; bar?: boolean }) {
  useSyncExternalStore(watch, () => dark.matches)
  return (
    <div className="flex h-full flex-col">
      {bar && <div className="h-7 shrink-0" />}
      {children}
    </div>
  )
}

/** The bar under the traffic lights: the app's name at one end, its actions at the other, the main control between. */
export function Bar({ name, children }: { name: string; children?: ReactNode }) {
  return (
    <header className="flex h-12 shrink-0 items-center gap-2 px-4">
      <span className="font-display text-xl">{name}</span>
      {children}
    </header>
  )
}

/** A trace of values 0..1 over the last `n`, newest on the right, filled below. */
export function Trace({ data, color, n = 60 }: { data: number[]; color: string; n?: number }) {
  if (data.length < 2) return null
  const pts = data.map((v, i) => `${((i + n - data.length) / (n - 1)) * 100},${100 - Math.min(1, Math.max(0, v)) * 100}`)
  const line = pts.join(' ')
  return (
    <svg viewBox="0 0 100 100" preserveAspectRatio="none" className="absolute inset-0 size-full overflow-visible">
      <polygon points={`${pts[0].split(',')[0]},100 ${line} 100,100`} fill={color} opacity=".14" />
      <polyline points={line} fill="none" stroke={color} strokeWidth="2" vectorEffect="non-scaling-stroke" strokeLinejoin="round" />
    </svg>
  )
}

export const bytes = (b: number) =>
  b >= 2 ** 30 ? `${(b / 2 ** 30).toFixed(1)} GB` : b >= 2 ** 20 ? `${(b / 2 ** 20).toFixed(0)} MB` : `${Math.round(b / 1024)} KB`
