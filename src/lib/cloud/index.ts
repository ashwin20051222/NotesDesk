/**
 * The cloud this run uses:
 * - the Playwright test fake in dev when `__fakeCloud` is attached,
 * - Supabase + Clerk when explicitly configured at build time via VITE_* env vars,
 * - otherwise a zero-network local-only stub (`disabledCloud`).
 */

import type { Cloud } from './types';

let loading: Promise<Cloud> | null = null;

export function isCloudEnabled(): boolean {
  if (import.meta.env.DEV && typeof window !== 'undefined' && '__fakeCloud' in window) return true;
  const clerk = ((import.meta.env.VITE_CLERK_KEY as string | undefined) ?? '').trim();
  const supaUrl = ((import.meta.env.VITE_SUPABASE_URL as string | undefined) ?? '').trim();
  const supaKey = ((import.meta.env.VITE_SUPABASE_KEY as string | undefined) ?? '').trim();
  return Boolean(clerk && supaUrl && supaKey);
}

export function cloud(): Promise<Cloud> {
  if (import.meta.env.DEV && typeof window !== 'undefined' && '__fakeCloud' in window) {
    return (loading ??= import('./fake').then((m) => m.fakeCloud));
  }
  if (!isCloudEnabled()) {
    return (loading ??= import('./disabled').then((m) => m.disabledCloud));
  }
  return (loading ??= import('./supabase').then((m) => m.getSupabaseCloud()));
}

export * from './types';
