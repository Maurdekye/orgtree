// Agent and project desk composers: base rows plus thirty rendered text lines.
// CSS metrics also cover font scaling; measure after React commits the value.
export const COMPOSER_EXTRA_LINES = 30

export function resizeComposer(el: HTMLTextAreaElement | null): void {
  if (!el) return
  // An untouched empty composer already sits at its CSS `rows` height: avoid
  // forcing style+layout on desk mount until text or an inline height exists.
  if (!el.value && !el.style.height) return
  const style = el.ownerDocument.defaultView!.getComputedStyle(el)
  const px = (value: string): number => Number.parseFloat(value) || 0
  const line = px(style.lineHeight) || (px(style.fontSize) || 14) * 1.4
  const padding = px(style.paddingTop) + px(style.paddingBottom)
  const border = px(style.borderTopWidth) + px(style.borderBottomWidth)
  const cap = (el.rows + COMPOSER_EXTRA_LINES) * line + padding
  // The box around the text keeps its height while the text's is measured. The reset below is laid out by the read
  // after it: without this the transcript above grew by every line past the base rows for that moment, the browser
  // took its view up with it, and the box was back to its height before the feed could see why. That read as the
  // reader scrolling up, so a desk stopped following at the fourth line of a draft (measured 2026-12-31).
  // Rounded up: a box a fraction taller moves nothing, a fraction shorter is a move too.
  const box = el.parentElement
  const held = box ? Math.ceil(px(el.ownerDocument.defaultView!.getComputedStyle(box).height)) : 0
  const min = box?.style.minHeight ?? ''
  if (box && held) box.style.minHeight = `${held}px`
  // Reset before reading: scrollHeight cannot shrink below the assigned size.
  // Measure without a scrollbar so its width cannot add an artificial wrap.
  el.style.height = 'auto'
  el.style.overflowY = 'hidden'
  const content = el.scrollHeight
  const height = Math.min(content, cap)
    + (style.boxSizing === 'border-box' ? border : -padding)
  el.style.height = `${height}px`
  el.style.overflowY = content > cap ? 'auto' : 'hidden'
  if (box) box.style.minHeight = min
}
