// Mounted check of rich messages (canvas/rich.ts through md(), docs/rich-messages in the desk-chat
// glossary): the app's own stylesheet and md() on a synthetic agent report, read by rich-capture.cjs
// in dark and light. Synthetic text only; no network.
import React from 'react'
import { createRoot } from 'react-dom/client'
import { md } from '../src/canvas/shared'
import '../src/styles.css'

const sample = [
  '## Release 1.5.2 status',
  '> [!WARNING] Deploy freeze',
  '> No merges to `main` until the ==Windows signing fix== lands.',
  '',
  '**Builds:** [3 passed]{.green} · [1 failed]{.red .hl} · [2 queued]{.gray}',
  '',
  '> [!TIP]',
  '> Run the proof before you push.',
  '',
  '> [!NOTE]',
  '> I\'ll watch the next build. [details in the log]{.small .gray}',
  '',
  '> [!IMPORTANT]',
  '> Back up your recovery words.',
  '',
  '> [!CAUTION] Irreversible',
  '> Removing a hub forgets its sync state.',
  '',
  '[red]{.red} [orange]{.orange} [yellow]{.yellow} [green]{.green} [blue]{.blue} [purple]{.purple} [gray]{.gray} [Big]{.big .purple} [small]{.small}',
  '',
  'Plain stays plain: a == b, x==y==z, [x]{.pink}, `==code==`, <mark>typed</mark>, and $x^2$ still renders.',
].join('\n')

function Fixture() {
  React.useEffect(() => { document.body.dataset.ready = 'true' }, [])
  return <main><section className="sample md" dangerouslySetInnerHTML={md(sample)} /></main>
}
createRoot(document.getElementById('root')!).render(<Fixture />)
