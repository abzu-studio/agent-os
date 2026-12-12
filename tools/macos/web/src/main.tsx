import { createRoot } from 'react-dom/client'
import { GlassStyles } from '@kit'
import { Stage } from '@shell'
import App, * as app from '@app'
import './styles.css'

// An app without a title bar (a menu-bar panel) exports `bar = false`.
createRoot(document.getElementById('root')!).render(
  <Stage bar={(app as { bar?: boolean }).bar !== false}>
    <GlassStyles />
    <App />
  </Stage>,
)
