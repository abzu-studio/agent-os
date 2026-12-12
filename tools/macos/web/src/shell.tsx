// The shell every Agent OS Mac app's page shares. The app (tools/macos/Kit.swift)
// hands the page messages through window.aos.feed; the page answers with send().
import { useEffect, useSyncExternalStore, type ReactNode } from 'react'

export type Msg = Record<string, any>
const subs = new Set<(m: Msg) => void>()
const w = window as any
w.aos = { feed: (m: Msg) => subs.forEach((f) => f(m)) }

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
const watch = (f: () => void) => (dark.addEventListener('change', f), () => dark.removeEventListener('change', f))

/** The page: the system's light or dark, the coloured backdrop the glass bends, and room for the title bar. */
export function Stage({ children, bar = true }: { children: ReactNode; bar?: boolean }) {
  const t = useSyncExternalStore(watch, () => (dark.matches ? 'dark' : 'light'))
  useEffect(() => document.documentElement.setAttribute('data-theme', t), [t])
  return (
    <>
      <div className="stage" />
      <div className="relative flex h-full flex-col">
        {bar && <div className="h-7 shrink-0" />}
        {children}
      </div>
    </>
  )
}

/** A trace of values 0..1 over the last `n`, newest on the right, filled below. */
export function Trace({ data, color, n = 60 }: { data: number[]; color: string; n?: number }) {
  if (data.length < 2) return null
  const pts = data.map((v, i) => `${((i + n - data.length) / (n - 1)) * 100},${100 - Math.min(1, Math.max(0, v)) * 100}`)
  const line = pts.join(' ')
  return (
    <svg viewBox="0 0 100 100" preserveAspectRatio="none" className="absolute inset-0 size-full overflow-visible">
      <polygon points={`${pts[0].split(',')[0]},100 ${line} 100,100`} fill={color} opacity=".18" />
      <polyline points={line} fill="none" stroke={color} strokeWidth="2" vectorEffect="non-scaling-stroke" strokeLinejoin="round" />
    </svg>
  )
}

export const bytes = (b: number) =>
  b >= 2 ** 30 ? `${(b / 2 ** 30).toFixed(1)} GB` : b >= 2 ** 20 ? `${(b / 2 ** 20).toFixed(0)} MB` : `${Math.round(b / 1024)} KB`
