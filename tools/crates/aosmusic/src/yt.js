// What aosmusic reads from and does on music.youtube.com. Every selector of
// YouTube Music's page lives in this file: when YouTube changes its markup,
// this is the only place to fix. Runs in the page; results are JSON strings.
window.aos ||= {
  q: (s, r = document) => r.querySelector(s),
  id: h => (h || '').match(/[?&]v=([\w-]{11})/)?.[1],
  // Album art is square on Google's image host (any size by URL); videos
  // only have YouTube's 4:3 thumbnails.
  img: (e, px) => {
    const s = aos.q('img', e)?.src || ''
    return /googleusercontent/.test(s) ? s.replace(/=w\d+-h\d+.*$/, `=w${px}-h${px}-l90-rj`) : /ytimg/.test(s) ? s : ''
  },
  // "Song • Daft Punk • 1.9B plays" or playlist columns: the artist part.
  by: t => t.split(/\s*[•\n]\s*/).filter(s => s && !/^(Song|Video|Episode)$|plays$|views$|^\d+:\d\d$/.test(s))[0] || '',
  // Song and video rows of a search or playlist page; artists and albums skipped.
  rows() {
    return JSON.stringify([...document.querySelectorAll('ytmusic-responsive-list-item-renderer')].map(r => {
      const id = aos.id([...r.querySelectorAll('a')].map(a => a.href).find(h => h.includes('watch?v=')))
      if (!id) return null
      const sub = [...r.querySelectorAll('.secondary-flex-columns yt-formatted-string')].map(f => f.innerText).join(' • ')
      const dur = (r.querySelector('.fixed-columns')?.innerText || sub).match(/\d+:\d\d(:\d\d)?/)?.[0] || ''
      return { id, title: aos.q('.title', r)?.innerText || '', by: aos.by(sub), dur }
    }).filter(Boolean))
  },
  state() {
    const v = aos.q('video'), p = aos.q('#movie_player'), b = aos.q('ytmusic-player-bar')
    const id = p?.getVideoData?.().video_id || ''
    const items = [...document.querySelectorAll('ytmusic-player-queue-item')]
    const at = items.findIndex(i => i.hasAttribute('selected'))
    return JSON.stringify(id && {
      id, art: aos.img(b, 600) || `https://i.ytimg.com/vi/${id}/hqdefault.jpg`,
      title: aos.q('.title', b)?.innerText || '',
      by: aos.by(aos.q('.byline', b)?.innerText || ''),
      pos: v?.currentTime || 0, dur: v?.duration || 0,
      playing: !!v && !v.paused,
      vol: p?.getVolume?.() ?? 100,
      liked: aos.q('ytmusic-like-button-renderer', b)?.getAttribute('like-status') == 'LIKE',
      ad: !!p?.classList.contains('ad-showing'),
      next: items.slice(at + 1, at + 11).map(i => ({
        title: aos.q('.song-title', i)?.innerText || '', by: aos.by(aos.q('.byline', i)?.innerText || ''), art: aos.img(i, 120), id: i.data?.videoId || i.data?.playlistPanelVideoRenderer?.videoId || '',
      })),
    })
  },
  click: s => aos.q(s)?.click(),
  act(c, a) {
    const v = aos.q('video'), p = aos.q('#movie_player')
    ;({
      toggle: () => v && (v.paused ? v.play() : v.pause()),
      play: () => v?.play(),
      pause: () => v?.pause(),
      next: () => aos.click('ytmusic-player-bar .next-button'),
      prev: () => aos.click('ytmusic-player-bar .previous-button'),
      seek: () => v && (v.currentTime = +a),
      vol: () => p?.setVolume?.(+a),
      like: () => aos.click('ytmusic-player-bar ytmusic-like-button-renderer #button-shape-like button'),
      skip: () => aos.click('.ytp-skip-ad-button, .ytp-ad-skip-button-modern'),
      // Up next: jump to the n-th song after the current one.
      up: () => {
        const items = [...document.querySelectorAll('ytmusic-player-queue-item')]
        items[items.findIndex(i => i.hasAttribute('selected')) + 1 + +a]?.querySelector('ytmusic-play-button-renderer')?.click()
      },
    })[c]?.()
    return '1'
  },
}
