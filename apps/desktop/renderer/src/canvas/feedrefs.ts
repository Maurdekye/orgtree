// canvas/feedrefs.ts — feed mentions (Orgtree 4.14.0). STUB for the red test; the next commit fills it.
import type { TypedRef } from './workrefs'

export function feedHubPart(_hubId: string, _others: readonly (string | null | undefined)[]): string | null { return null }
export function feedMention(_hubId: string, _slug: string, _others: readonly (string | null | undefined)[]): string | null { return null }
export function resolveFeedHub(_part: string, _hubs: readonly unknown[]): unknown { return { none: true } }
export function setHubFeeds(_org: string, _v: unknown): void {}
export function resetHubFeeds(): void {}
export function feedRefAnswer(_org: string, _ref: TypedRef): { outcome: string; label?: string; title?: string; full?: string; hubId?: string } { return { outcome: 'pending' } }
export function hubchatFeedLink(_hubId: string, _slug: string): string { return '' }
export function openFeedRef(_org: string, _ref: TypedRef): boolean { return false }
export function resolveFeedMention(_ref: TypedRef, _hubs: readonly unknown[], _opts?: unknown): unknown { return { error: 'stub' } }
export function matchFeedHashQuery(_value: string, _caret: number): { query: string; start: number; end: number } | null { return null }
