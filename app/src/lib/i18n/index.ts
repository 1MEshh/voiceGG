import { writable, derived } from 'svelte/store';
import { invoke } from '@tauri-apps/api/core';
import en from './en.json';
import ar from './ar.json';

export type Locale = 'en' | 'ar';
export type TextDirection = 'ltr' | 'rtl';
export type TranslateParams = Record<string, string | number | undefined> & {
  default?: string;
};

type TranslationNode = string | { [key: string]: TranslationNode };

export const locale = writable<Locale>('en');

export const dir = derived(locale, ($locale): TextDirection => ($locale === 'ar' ? 'rtl' : 'ltr'));

const dictionaries: Record<Locale, Record<string, TranslationNode>> = {
  en,
  ar,
};

function getNestedValue(
  obj: Record<string, TranslationNode>,
  path: string,
): string | undefined {
  const parts = path.split('.');
  let current: TranslationNode | Record<string, TranslationNode> = obj;
  for (const part of parts) {
    if (
      current &&
      typeof current === 'object' &&
      Object.prototype.hasOwnProperty.call(current, part)
    ) {
      current = current[part];
    } else {
      return undefined;
    }
  }
  return typeof current === 'string' ? current : undefined;
}

export function translate(
  currentLocale: Locale,
  key: string,
  params?: TranslateParams,
): string {
  let text = getNestedValue(dictionaries[currentLocale], key);
  if (text === undefined && currentLocale !== 'en') {
    text = getNestedValue(dictionaries.en, key);
  }
  if (text === undefined) {
    text = typeof params?.default === 'string' ? params.default : key;
  }
  if (params) {
    for (const [k, v] of Object.entries(params)) {
      if (k === 'default' || v === undefined) continue;
      text = text.replaceAll(`{${k}}`, () => String(v));
    }
  }
  return text;
}

export const t = derived(locale, ($locale) => {
  return (key: string, params?: TranslateParams): string => {
    return translate($locale, key, params);
  };
});

export async function setLocale(lang: Locale): Promise<void> {
  const next: Locale = lang === 'ar' ? 'ar' : 'en';
  locale.set(next);
  if (typeof document !== 'undefined') {
    document.documentElement.lang = next;
    document.documentElement.dir = next === 'ar' ? 'rtl' : 'ltr';
  }
  try {
    await invoke('set_language', { language: next });
  } catch (e) {
    console.warn('Could not persist language via IPC:', e);
  }
}

export const setLanguage = setLocale;
